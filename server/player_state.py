"""Single local player's persisted transform, character record and health.

DCUO_PLAYER_DB enables transform persistence. DCUO_OWNED_CHARACTER=1 also
uses authored selection/avatar state; the generated bootstrap is experimental.
"""
from dataclasses import dataclass, field, replace
import math
import os
from pathlib import Path
import sqlite3
import struct
import time

import as_stream
import components
import facing
import character
import fire_state
import ice_state
import rage_state
import hope_power
import hope_combo


@dataclass(frozen=True)
class Location:
    path: bytes = field(repr=False)
    bits: tuple[int, int, int] = field(repr=False)
    direction: tuple[int, int, int] = field(default=facing.DEFAULT, repr=False)

    def validate(self):
        try:
            xyz = struct.unpack('>fff', struct.pack('>III', *self.bits))
        except (struct.error, TypeError):
            raise ValueError('invalid player position') from None
        if not all(math.isfinite(v) for v in xyz):
            raise ValueError('non-finite player position')
        if not isinstance(self.path, bytes) or not self.path or len(self.path) > 0x1000:
            raise ValueError('invalid player map path')
        facing.validate(self.direction)
        return self


@dataclass(frozen=True)
class Vitals:
    current: int = field(default=100, repr=False)
    maximum: int = field(default=100, repr=False)

    def validate(self):
        if (type(self.current) is not int or type(self.maximum) is not int
                or not 0 <= self.current <= self.maximum < 0x8000000000000000
                or self.maximum == 0):
            raise ValueError('invalid local character health')
        return self


@dataclass(frozen=True)
class ResourcePool:
    current: int = field(default=698, repr=False)
    maximum: int = field(default=698, repr=False)

    def validate(self):
        if (type(self.current) is not int or type(self.maximum) is not int
                or not 0 <= self.current <= self.maximum <= 1000000 or self.maximum == 0):
            raise ValueError('invalid local power resource')
        return self


class InsufficientPower(ValueError):
    pass


class AbilityOnCooldown(ValueError):
    pass


class CasterDefeated(ValueError):
    pass


DEFAULT_POWER = 698


@dataclass(frozen=True)
class TutorialRewards:
    xp: int = 0
    combat_complete: bool = False

    def validate(self):
        if type(self.xp) is not int or not 0 <= self.xp < 0x8000000000000000:
            raise ValueError('invalid tutorial XP')
        if type(self.combat_complete) is not bool:
            raise ValueError('invalid tutorial combat completion')
        return self


@dataclass(frozen=True)
class TutorialCast:
    ability: int = field(repr=False)
    actor: int = field(repr=False)
    vector: tuple[int, int, int] = field(default=(0, 0, 0), repr=False)
    primary_asset: bytes = field(default=b'', repr=False)
    secondary_asset: bytes = field(default=b'', repr=False)


# No limit on local characters. The client shows this as the slot total and
# stops offering creation when the list reaches it, so it is simply large.
ADVERTISED_SLOTS = 999
FIRST_CHARACTER_ID = 101
_TABLES = {
    **fire_state.TABLES,
    **ice_state.TABLES,
    'health_regen': '(slot INTEGER PRIMARY KEY, updated REAL NOT NULL, hurt REAL NOT NULL)',
    **rage_state.TABLES,
    **hope_power.TABLES,
    **hope_combo.TABLES,
    'level_progression': '(slot INTEGER PRIMARY KEY, credited INTEGER NOT NULL, unspent INTEGER NOT NULL, '
                         'policy_version INTEGER NOT NULL DEFAULT 2)',
    'location': '(slot INTEGER PRIMARY KEY, map BLOB NOT NULL, x INTEGER NOT NULL, y INTEGER NOT NULL, '
                'z INTEGER NOT NULL, fx INTEGER NOT NULL DEFAULT {0}, fy INTEGER NOT NULL DEFAULT {1}, '
                'fz INTEGER NOT NULL DEFAULT {2})'.format(*facing.DEFAULT),
    'character': '(slot INTEGER PRIMARY KEY, selection BLOB NOT NULL)',
    'vitals': '(slot INTEGER PRIMARY KEY, current INTEGER NOT NULL, maximum INTEGER NOT NULL)',
    'power': '(slot INTEGER PRIMARY KEY, current INTEGER NOT NULL, maximum INTEGER NOT NULL)',
    'power_regen': '(slot INTEGER PRIMARY KEY, updated REAL NOT NULL)',
    'ability_cooldown': '(slot INTEGER NOT NULL, ability INTEGER NOT NULL, ready_at REAL NOT NULL, '
                        'PRIMARY KEY (slot, ability))',
    # what the character was created with: resolved ids, and the client's raw
    # create request so the record can be rebuilt when more of it is understood
    'choices': '(slot INTEGER PRIMARY KEY, request BLOB, faction INTEGER, body INTEGER, mentor INTEGER, '
               'origin INTEGER, power INTEGER, weapon INTEGER, weapon_style INTEGER, movement INTEGER, '
               'personality INTEGER, height_bits INTEGER)',
    # 1 = the player chose the tutorial at first Play, 0 = "Skip Tutorial?"
    'start': '(slot INTEGER PRIMARY KEY, tutorial INTEGER NOT NULL)',
    # authored Brainiac-ship progression shared by main and interest servers
    'tutorial_progress': '(slot INTEGER PRIMARY KEY, debris INTEGER NOT NULL)',
    'tutorial_stage': '(slot INTEGER PRIMARY KEY, stage INTEGER NOT NULL)',
    'tutorial_actor': '(slot INTEGER NOT NULL, actor INTEGER NOT NULL, current INTEGER NOT NULL, '
                      'maximum INTEGER NOT NULL, PRIMARY KEY (slot, actor))',
    'tutorial_reward': '(slot INTEGER PRIMARY KEY, xp INTEGER NOT NULL, combat_complete INTEGER NOT NULL)',
    'tutorial_burning': '(slot INTEGER NOT NULL, actor INTEGER NOT NULL, expires REAL NOT NULL, '
                        'next_tick REAL NOT NULL, PRIMARY KEY (slot, actor))',
    # One row per applied player hit; the zone process turns them into CombatReports.
    'combat_event': '(id INTEGER PRIMARY KEY AUTOINCREMENT, slot INTEGER NOT NULL, created REAL NOT NULL, '
                    'actor INTEGER NOT NULL, damage INTEGER NOT NULL, result INTEGER NOT NULL, ability INTEGER NOT NULL)',
    'tutorial_cast': '(id INTEGER PRIMARY KEY AUTOINCREMENT, slot INTEGER NOT NULL, created REAL NOT NULL, '
                     'ability INTEGER NOT NULL, actor INTEGER NOT NULL, x INTEGER NOT NULL DEFAULT 0, '
                     'y INTEGER NOT NULL DEFAULT 0, z INTEGER NOT NULL DEFAULT 0, '
                     'primary_asset BLOB NOT NULL, secondary_asset BLOB NOT NULL)',
    'known_ability': '(slot INTEGER NOT NULL, ability INTEGER NOT NULL, PRIMARY KEY (slot, ability))',
    # ability tray: position 0..27 -> ability id
    'tray': '(slot INTEGER NOT NULL, position INTEGER NOT NULL, ability INTEGER NOT NULL, '
            'PRIMARY KEY (slot, position))',
}


def valid_name(name):
    """A design rule of this server, not a recovered client rule."""
    return (isinstance(name, bytes) and 3 <= len(name) <= 24 and name == name.strip()
            and all(0x20 <= c < 0x7f for c in name) and b'  ' not in name)


# Hit results as CombatReport data +a0 carries them (retail, 2026-10-14): 5 normal, 6 critical.
HIT, CRITICAL = 5, 6


def combat_roll(damage):
    """(damage, result) for one hit. Fixed unless DCUO_COMBAT_ROLLS=1 (tests stay deterministic)."""
    if os.environ.get('DCUO_COMBAT_ROLLS') != '1' or damage <= 0:
        return damage, HIT
    import random
    import combat_numbers
    spread = combat_numbers.get('spread')
    rolled = damage * random.uniform(1 - spread, 1 + spread)
    if random.random() < combat_numbers.get('crit_chance'):
        return max(1, round(rolled * combat_numbers.get('crit_multiplier'))), CRITICAL
    return max(1, round(rolled)), HIT


class Store:
    """Local characters keyed by slot (1, 2, ...), each with its own location
    and health, plus the slot last chosen at selection. The login and game
    servers are separate processes sharing this file, so nothing is cached."""

    def __init__(self, path):
        path = Path(path)
        path.parent.mkdir(parents=True, exist_ok=True)
        # Private local state, not a content asset to commit/share.
        fd = os.open(path, os.O_CREAT | os.O_RDWR, 0o600)
        os.close(fd)
        self.db = sqlite3.connect(path, timeout=10)
        self.db.execute('BEGIN IMMEDIATE')
        for name, columns in _TABLES.items():
            row = self.db.execute("SELECT sql FROM sqlite_master WHERE name=?", (name,)).fetchone()
            if row is None:
                self.db.execute(f'CREATE TABLE {name} {columns}')
            elif 'CHECK' in row[0] or (name == 'location' and 'fx' not in row[0]):
                # single-slot databases from before 2026-10-09: keep their row as slot 1
                kept = [c[1] for c in self.db.execute(f'PRAGMA table_info({name})')]
                self.db.execute(f'ALTER TABLE {name} RENAME TO {name}_old')
                self.db.execute(f'CREATE TABLE {name} {columns}')
                self.db.execute(f'INSERT INTO {name} ({",".join(kept)}) SELECT {",".join(kept)} FROM {name}_old')
                self.db.execute(f'DROP TABLE {name}_old')
        cast_columns = {row[1] for row in self.db.execute('PRAGMA table_info(tutorial_cast)')}
        if 'policy_version' not in {row[1] for row in self.db.execute('PRAGMA table_info(level_progression)')}:
            self.db.execute('ALTER TABLE level_progression ADD COLUMN policy_version INTEGER NOT NULL DEFAULT 1')
        for name in ('x', 'y', 'z'):
            if name not in cast_columns:
                self.db.execute(f'ALTER TABLE tutorial_cast ADD COLUMN {name} INTEGER NOT NULL DEFAULT 0')
        self.db.execute('CREATE TABLE IF NOT EXISTS selected '
                        '(k INTEGER PRIMARY KEY CHECK(k=1), slot INTEGER NOT NULL)')
        self.db.commit()

    def close(self):
        self.db.close()

    # --- characters -------------------------------------------------------
    def characters(self):
        """[(slot, record)] in slot order."""
        return [(slot, character.read_character_list(bytes(blob)).characters[0])
                for slot, blob in self.db.execute('SELECT slot,selection FROM character ORDER BY slot')]

    def selected(self):
        row = self.db.execute('SELECT s.slot FROM selected s JOIN character c ON c.slot=s.slot').fetchone()
        if row:
            return row[0]
        row = self.db.execute('SELECT MIN(slot) FROM character').fetchone()
        return row[0]

    def select(self, slot):
        with self.db:
            if not self.db.execute('SELECT 1 FROM character WHERE slot=?', (slot,)).fetchone():
                raise ValueError('no such local character')
            self.db.execute('INSERT OR REPLACE INTO selected VALUES (1,?)', (slot,))

    def create_from_request(self, request_bytes, name, choices, fields, world_entry=2):
        """A character made in the client's creation wizard."""
        if not valid_name(name):
            raise ValueError('invalid new character')
        with self.db:
            self.db.execute('BEGIN IMMEDIATE')
            existing = self.characters()
            if any(record.name.lower() == name.lower() for _, record in existing):
                raise ValueError('character name is taken')
            slot = max((s for s, _ in existing), default=0) + 1
            record = character.CharacterRecord(
                u32_00=world_entry, u32_04=FIRST_CHARACTER_ID + slot - 1, name=name, level=1, **fields)
            self.db.execute('INSERT INTO character VALUES (?,?)',
                            (slot, character.CharacterList(characters=(record,)).encode()))
            self._fill_pools(slot, record.level)
            self.db.execute('DELETE FROM location WHERE slot=?', (slot,))
            self.db.execute('INSERT OR REPLACE INTO choices VALUES (?,?,?,?,?,?,?,?,?,?,?,?)',
                            (slot, request_bytes, *(getattr(choices, f) for f in choices.FIELDS)))
        return slot, record

    def _fill_pools(self, slot, level):
        """Full health and power for a character of this level (inside the caller's transaction)."""
        import progression
        numbers = progression.profile(level)
        for table, maximum in (('vitals', numbers.base_health), ('power', numbers.base_power)):
            self.db.execute(f'INSERT OR REPLACE INTO {table} VALUES (?,?,?)', (slot, maximum, maximum))

    def mark_played(self, slot, tutorial):
        """First Play of a wizard-made character: remember the tutorial choice
        and set the two record flags established characters carry."""
        from dataclasses import replace as _replace
        with self.db:
            blob = self.db.execute('SELECT selection FROM character WHERE slot=?', (slot,)).fetchone()[0]
            record = character.read_character_list(bytes(blob)).characters[0]
            if record.u8_344 and record.u8_345:
                return False
            record = _replace(record, u8_344=1, u8_345=1)
            self.db.execute('UPDATE character SET selection=? WHERE slot=?',
                            (character.CharacterList(characters=(record,)).encode(), slot))
            self.db.execute('INSERT OR REPLACE INTO start VALUES (?,?)', (slot, int(tutorial)))
        return True

    def tutorial_debris(self):
        row = self.db.execute('SELECT debris FROM tutorial_progress WHERE slot=?', (self._slot(),)).fetchone()
        return int(row[0]) if row else 0

    def set_tutorial_debris(self, mask):
        if type(mask) is not int or not 0 <= mask < 8:
            raise ValueError('invalid tutorial debris state')
        with self.db:
            self.db.execute('INSERT OR REPLACE INTO tutorial_progress VALUES (?,?)',
                            (self._slot(), mask))

    def apply_tutorial_debris_hits(self, hits):
        """Atomically merge authored first-door hits and its stage transition.

        Concurrent game requests cannot lose a debris bit or persist all three
        cleared while leaving the first-door objective at stage 2.
        """
        if type(hits) is not int or not 0 <= hits < 8:
            raise ValueError('invalid tutorial debris hits')
        slot = self._slot()
        with self.db:
            self.db.execute('BEGIN IMMEDIATE')
            row = self.db.execute(
                'SELECT stage FROM tutorial_stage WHERE slot=?', (slot,)).fetchone()
            stage = int(row[0]) if row else 0
            row = self.db.execute(
                'SELECT debris FROM tutorial_progress WHERE slot=?', (slot,)).fetchone()
            before = int(row[0]) if row else 0
            if stage != 2:
                return before, before, stage
            # Also reconcile a legacy mask=7/stage=2 state from older
            # non-atomic writers, even when the current hit mask is empty.
            after = before | hits
            if after != before:
                self.db.execute('INSERT OR REPLACE INTO tutorial_progress VALUES (?,?)',
                                (slot, after))
            if after == 7:
                self.db.execute('INSERT OR REPLACE INTO tutorial_stage VALUES (?,3)', (slot,))
                stage = 3
        return before, after, stage

    def tutorial_stage(self):
        row = self.db.execute('SELECT stage FROM tutorial_stage WHERE slot=?', (self._slot(),)).fetchone()
        return int(row[0]) if row else 0

    def set_tutorial_stage(self, stage):
        # Stage 3 is authored first-door clearance, not retail ship completion.
        if type(stage) is not int or not 0 <= stage <= 3:
            raise ValueError('invalid tutorial objective stage')
        with self.db:
            self.db.execute('INSERT OR REPLACE INTO tutorial_stage VALUES (?,?)',
                            (self._slot(), stage))

    def tutorial_actor_health(self, actor, maximum):
        if (type(actor) is not int or actor < 0 or type(maximum) is not int
                or not 0 < maximum <= 0x7fffffffffffffff):
            raise ValueError('invalid tutorial actor health key')
        row = self.db.execute('SELECT current,maximum FROM tutorial_actor WHERE slot=? AND actor=?',
                              (self._slot(), actor)).fetchone()
        if row is None:
            return Vitals(maximum, maximum)
        return Vitals(int(row[0]), int(row[1])).validate()

    def set_tutorial_actor_health(self, actor, current, maximum):
        if (type(actor) is not int or actor < 0 or type(current) is not int
                or type(maximum) is not int or not 0 <= current <= maximum
                or not 0 < maximum <= 0x7fffffffffffffff):
            raise ValueError('invalid tutorial actor health')
        with self.db:
            self.db.execute('INSERT OR REPLACE INTO tutorial_actor VALUES (?,?,?,?)',
                            (self._slot(), actor, current, maximum))

    def _require_cast_ready(self, slot, cooldown, cast_at):
        """Enforce the cooldown while the caller holds the SQLite write lock."""
        if cooldown is None or cast_at is None:
            return
        row = self.db.execute(
            'SELECT ready_at FROM ability_cooldown WHERE slot=? AND ability=?',
            (slot, cooldown[0])).fetchone()
        if row is not None and cast_at < float(row[0]):
            raise AbilityOnCooldown('authored ability still on cooldown')

    def _sync_tutorial_level(self, slot):
        """Call under the reward transaction so XP and earned level commit together."""
        import avatar_experience
        from dataclasses import replace
        xp = self.db.execute('SELECT xp FROM tutorial_reward WHERE slot=?', (slot,)).fetchone()[0]
        blob = self.db.execute('SELECT selection FROM character WHERE slot=?', (slot,)).fetchone()[0]
        record = character.read_character_list(bytes(blob)).characters[0]
        level = avatar_experience.level_for_xp(xp)
        gained = level > record.level
        if gained:
            record = replace(record, level=level)
            self.db.execute('UPDATE character SET selection=? WHERE slot=?',
                            (character.CharacterList(characters=(record,)).encode(), slot))
        import fire_content
        import progression
        import rage_content
        import hope_power
        power_name = record.references[1].raw_08 if len(record.references)>1 else b''
        points = self.db.execute('SELECT credited,unspent,policy_version FROM level_progression WHERE slot=?',(slot,)).fetchone() or (0,0,progression.POLICY_VERSION)
        credited,unspent,version=points
        if version==1:
            # Version1 granted a provisional point per level. No point-spending
            # integration shipped. Remove only its excess unspent credit.
            excess=max(0,credited-progression.profile(level).level_skill_points)
            if unspent<excess:
                raise ValueError('spent provisional point credits require explicit migration')
            credited-=excess;unspent-=excess
        elif version!=progression.POLICY_VERSION:
            raise ValueError('unsupported progression policy')
        # Starter abilities are only on the tray, so those count as known too.
        tray = dict(self.db.execute('SELECT position,ability FROM tray WHERE slot=?',(slot,)))
        known = {row[0] for row in self.db.execute('SELECT ability FROM known_ability WHERE slot=?',(slot,))}
        if power_name==b'Fire':
            known |= set(tray.values())
        plan = progression.plan_level(xp, record.level, credited,unspent, known,
            unlocked=rage_content.unlocked if power_name==b'Rage' else
                     fire_content.unlocked if power_name==b'Fire' else
                     hope_power.unlocked if power_name==b'Hope' else None)
        # A new level restores both pools. Without one, growth preserves the absolute
        # deficit and cannot repeatedly heal/refill on reconciliation.
        for table, maximum in (('vitals',plan.profile.base_health),('power',plan.profile.base_power)):
            row = self.db.execute(f'SELECT current,maximum FROM {table} WHERE slot=?',(slot,)).fetchone()
            if row:
                current=maximum if gained else progression.resize_pool(row[0],row[1],maximum)
                self.db.execute(f'UPDATE {table} SET current=?,maximum=? WHERE slot=?',(current,maximum,slot))
        self.db.execute('INSERT OR REPLACE INTO level_progression VALUES (?,?,?,?)',
                        (slot,plan.credited_level_points,plan.unspent_skill_points,progression.POLICY_VERSION))
        self.db.executemany('INSERT OR IGNORE INTO known_ability VALUES (?,?)',[(slot,i) for i in plan.new_abilities])
        if power_name==b'Hope':
            for position,identifier in enumerate(hope_power.unlocked(level)):
                self.db.execute('INSERT OR IGNORE INTO tray VALUES (?,?,?)',(slot,position,identifier))
        if power_name==b'Rage':
            eligible=set(rage_content.unlocked(level))
            for position,identifier in enumerate(rage_content.DEFAULT_BAR):
                if identifier in eligible:
                    self.db.execute('INSERT OR IGNORE INTO tray VALUES (?,?,?)',(slot,position,identifier))
        if power_name==b'Fire':
            # A new ability goes on the first free button of the six; nothing the player placed moves.
            new=sorted(plan.new_abilities,key=lambda i:fire_content.numbers()[i]['level'])
            self.db.executemany('INSERT OR IGNORE INTO tray VALUES (?,?,?)',
                                [(slot,position,i) for position,i in zip((p for p in range(6) if p not in tray),new)])

    def sync_progression(self):
        """Reconcile an existing XP-consistent character once; preserve its tray."""
        slot=self._slot()
        with self.db:
            self.db.execute('BEGIN IMMEDIATE')
            self.db.execute('INSERT OR IGNORE INTO tutorial_reward VALUES (?,0,0)',(slot,))
            self._sync_tutorial_level(slot)

    def set_level(self, level):
        """Make the selected character this level (1-30): XP, pools, skill points and its power's abilities."""
        import avatar_experience
        from dataclasses import replace
        import fire_content
        import hope_power
        import rage_content
        if type(level) is not int or not 1 <= level <= avatar_experience.MAX_LEVEL:
            raise ValueError('invalid level')
        slot = self._slot()
        with self.db:
            self.db.execute('BEGIN IMMEDIATE')
            blob = self.db.execute('SELECT selection FROM character WHERE slot=?', (slot,)).fetchone()[0]
            record = replace(character.read_character_list(bytes(blob)).characters[0], level=level)
            self.db.execute('UPDATE character SET selection=? WHERE slot=?',
                            (character.CharacterList(characters=(record,)).encode(), slot))
            self.db.execute('INSERT INTO tutorial_reward(slot,xp,combat_complete) VALUES (?,?,0) '
                            'ON CONFLICT(slot) DO UPDATE SET xp=excluded.xp', (slot, avatar_experience.threshold(level)))
            self.db.execute('DELETE FROM level_progression WHERE slot=?', (slot,))
            power = record.references[1].raw_08 if len(record.references) > 1 else b''
            content = {b'Fire': fire_content, b'Rage': rage_content, b'Hope': hope_power}.get(power)
            if content:
                keep = {*content.unlocked(level), *content.STARTER_IDS}
                late = [(slot, i) for i in content.unlocked(avatar_experience.MAX_LEVEL) if i not in keep]
                self.db.executemany('DELETE FROM known_ability WHERE slot=? AND ability=?', late)
                self.db.executemany('DELETE FROM tray WHERE slot=? AND ability=?', late)
            self._sync_tutorial_level(slot)
            self._fill_pools(slot, level)

    def skill_points(self):
        return self.db.execute('SELECT credited,unspent FROM level_progression WHERE slot=?',
                               (self._slot(),)).fetchone() or (0,0)

    def supercharge(self):
        row=self.db.execute('SELECT current FROM supercharge WHERE slot=?',(self._slot(),)).fetchone()
        current=row[0] if row else 0
        if type(current) is not int or not 0<=current<=10000:
            raise ValueError('invalid supercharge pool')
        return current,10000

    def apply_tutorial_actor_hit(self, actor, maximum, damage, all_actors, xp_per_defeat, unlock=None, power_cost=0, cooldown=None, cast=None, cast_at=None,
                                 supercharge_gain=0):
        """Atomically damage one authored actor and award its one-time defeat XP.

        Main and interest processes share SQLite. A crash or simultaneous attack
        must never leave zero health without its earned reward, nor pay twice.
        all_actors maps stable local ordinals to verified maximum health.
        """
        if (type(actor) is not int or type(maximum) is not int
                or type(damage) is not int or not 0 < damage <= maximum
                or type(xp_per_defeat) is not int or not 0 < xp_per_defeat <= 1000000
                or type(power_cost) is not int or not 0 <= power_cost <= 1000000
                or (unlock is not None and (not isinstance(unlock, tuple) or len(unlock) != 2
                    or type(unlock[0]) is not int or not 0 <= unlock[0] < 28
                    or type(unlock[1]) is not int or not 0 <= unlock[1] < 0xffffffff))
                or (cooldown is not None and (not isinstance(cooldown, tuple) or len(cooldown) != 2
                    or type(cooldown[0]) is not int or not 0 <= cooldown[0] < 0xffffffff
                    or isinstance(cooldown[1], bool) or not isinstance(cooldown[1], (int, float)) or not math.isfinite(cooldown[1])
                    or cooldown[1] < 0))
                or (cast_at is not None and (cooldown is None or isinstance(cast_at, bool)
                    or not isinstance(cast_at, (int, float)) or not math.isfinite(cast_at)
                    or cast_at < 0))
                or (cooldown is not None and (cast_at is None or cast_at > cooldown[1]))
                or (cast is not None and (not isinstance(cast, tuple) or len(cast) != 5
                    or type(cast[0]) is not int or not 0 <= cast[0] < 0xffffffff
                    or type(cast[1]) is not int or cast[1] < 0
                    or not isinstance(cast[2], tuple) or len(cast[2]) != 3
                    or any(type(v) is not int or not 0 <= v <= 0xffffffff for v in cast[2])
                    or not isinstance(cast[3], bytes) or not cast[3] or len(cast[3]) > 0x1000
                    or not isinstance(cast[4], bytes) or len(cast[4]) > 0x1000))
                or not isinstance(all_actors, dict) or actor not in all_actors
                or all_actors[actor] != maximum or not all_actors
                or any(type(k) is not int or k < 0 or type(v) is not int
                       or not 0 < v <= 0x7fffffffffffffff
                       for k, v in all_actors.items())):
            raise ValueError('invalid tutorial combat hit')
        slot = self._slot()
        with self.db:
            self.db.execute('BEGIN IMMEDIATE')
            self._require_cast_ready(slot, cooldown, cast_at)
            if self.vitals().current==0:
                raise CasterDefeated('caster is defeated')
            row = self.db.execute(
                'SELECT current,maximum FROM tutorial_actor WHERE slot=? AND actor=?',
                (slot, actor)).fetchone()
            if row is not None and row[1] != maximum:
                raise ValueError('tutorial actor maximum changed')
            before = Vitals(int(row[0]), int(row[1])).validate().current if row else maximum
            after = max(0, before - damage)
            if after != before:
                if power_cost:
                    power_row = self.db.execute(
                        'SELECT current,maximum FROM power WHERE slot=?', (slot,)).fetchone()
                    pool = ResourcePool(*(power_row or (DEFAULT_POWER, DEFAULT_POWER))).validate()
                    if pool.current < power_cost:
                        raise InsufficientPower('insufficient power resource')
                    self.db.execute('INSERT OR REPLACE INTO power VALUES (?,?,?)',
                                    (slot, pool.current - power_cost, pool.maximum))
                self.db.execute('INSERT OR REPLACE INTO tutorial_actor VALUES (?,?,?,?)',
                                (slot, actor, after, maximum))
                self._gain_supercharge(slot, supercharge_gain)
            defeated = before > 0 and after == 0
            if defeated:
                self.db.execute(
                    'INSERT INTO tutorial_reward(slot,xp,combat_complete) VALUES (?,?,0) '
                    'ON CONFLICT(slot) DO UPDATE SET xp=xp+excluded.xp',
                    (slot, xp_per_defeat))
                self._sync_tutorial_level(slot)
                states = dict(self.db.execute(
                    'SELECT actor,current FROM tutorial_actor WHERE slot=?', (slot,)))
                if all(states.get(k, v) == 0 for k, v in all_actors.items()):
                    self.db.execute(
                        'UPDATE tutorial_reward SET combat_complete=1 WHERE slot=?', (slot,))
                    if unlock is not None:
                        position, ability = unlock
                        occupied = self.db.execute(
                            'SELECT ability FROM tray WHERE slot=? AND position=?', (slot, position)).fetchone()
                        if occupied is not None and occupied[0] != ability:
                            raise ValueError('tutorial unlock tray slot occupied')
                        self.db.execute('INSERT OR IGNORE INTO known_ability VALUES (?,?)', (slot, ability))
                        self.db.execute('INSERT OR IGNORE INTO tray VALUES (?,?,?)', (slot, position, ability))
            if after != before and cooldown is not None:
                self.db.execute('INSERT OR REPLACE INTO ability_cooldown VALUES (?,?,?)',
                                (slot, cooldown[0], float(cooldown[1])))
            if after != before and cast is not None:
                self.db.execute('INSERT INTO tutorial_cast(slot,created,ability,actor,x,y,z,primary_asset,secondary_asset) '
                                'VALUES (?,?,?,?,?,?,?,?,?)',
                                (slot, time.time(), cast[0], cast[1], *cast[2], cast[3], cast[4]))
        return before, after, defeated, self.tutorial_rewards()

    def _gain_supercharge(self, slot, amount):
        if amount:
            self.db.execute('INSERT OR REPLACE INTO supercharge VALUES (?,?)',
                            (slot, min(10000, self.supercharge()[0] + amount)))

    def apply_tutorial_actor_hits(self, hits, all_actors, xp_per_defeat, power_cost=0, cooldown=None, cast=None, cast_at=None,
                                  rage_cast=None, rage_tick=None, hope_cast=None, hope_combo_step=None, fire_cast=None):
        """Atomically apply one authored AoE activation to multiple tutorial actors."""
        self_cast = isinstance(cast, tuple) and len(cast) == 5 and cast[1] == -1
        # A choreographed Hope move starts without damage; its hits land later, on the impact beat.
        self_cast = self_cast or ((hope_cast is not None or fire_cast is not None) and hits == {})
        if rage_cast is not None:
            rage_state.validate(rage_cast,cast_at)
            if cooldown is None or cast is None or cast[0]!=rage_cast or cooldown[0]!=rage_cast:
                raise ValueError('inconsistent Rage cast')
        if hope_cast is not None:
            hope_power.validate_cast(hope_cast,cast_at)
            if (rage_cast is not None or rage_tick is not None
                    or cast is None or cast[0]!=hope_cast
                    or (cooldown is None and (not isinstance(hope_combo_step,hope_combo.Transition)
                                              or hope_combo_step.expected is None))
                    or (cooldown is not None and cooldown[0]!=hope_cast)):
                raise ValueError('inconsistent Hope cast')
        if hope_combo_step is not None:
            if hope_cast is None:
                raise ValueError('Hope combo requires Hope cast')
            hope_combo.validate(hope_combo_step,hope_cast,cast_at)
            if hope_combo_step.expected is not None and (power_cost or cooldown is not None):
                raise ValueError('Hope followup cannot consume power or set cooldown')
        if rage_tick is not None and (cast is not None or cooldown is not None or rage_cast is not None
                or not isinstance(rage_tick,tuple) or len(rage_tick)!=2
                or not isinstance(rage_tick[0],tuple) or len(rage_tick[0])!=5
                or len(hits)!=1 or rage_tick[0][1] not in hits):
            raise ValueError('invalid Rage tick')
        if fire_cast is not None and (cast is None or cooldown is None or cast[0] != fire_cast[0] or cooldown[0] != fire_cast[0]
                or any(actor not in all_actors for actor in fire_cast[1])):
            raise ValueError('inconsistent Fire cast')
        if (not isinstance(hits, dict) or (not hits and not self_cast) or not isinstance(all_actors, dict)
                or (not all_actors and not self_cast)
                or type(xp_per_defeat) is not int or not 0 < xp_per_defeat <= 1000000
                or type(power_cost) is not int or not 0 <= power_cost <= 1000000
                or (cooldown is not None and (not isinstance(cooldown, tuple) or len(cooldown) != 2
                    or type(cooldown[0]) is not int or not 0 <= cooldown[0] < 0xffffffff
                    or isinstance(cooldown[1], bool) or not isinstance(cooldown[1], (int, float)) or not math.isfinite(cooldown[1])
                    or cooldown[1] < 0))
                or (cast_at is not None and ((cooldown is None and hope_combo_step is None) or isinstance(cast_at, bool)
                    or not isinstance(cast_at, (int, float)) or not math.isfinite(cast_at)
                    or cast_at < 0))
                or (cooldown is not None and (cast_at is None or cast_at > cooldown[1]))
                or (cast is not None and (not isinstance(cast, tuple) or len(cast) != 5
                    or type(cast[0]) is not int or not 0 <= cast[0] < 0xffffffff
                    or type(cast[1]) is not int or cast[1] < -1
                    or not isinstance(cast[2], tuple) or len(cast[2]) != 3
                    or any(type(v) is not int or not 0 <= v <= 0xffffffff for v in cast[2])
                    or not isinstance(cast[3], bytes) or not cast[3] or len(cast[3]) > 0x1000
                    or not isinstance(cast[4], bytes) or len(cast[4]) > 0x1000))
                or any(type(k) is not int or k not in all_actors or type(v) is not int or v <= 0
                       for k, v in hits.items())
                or any(type(k) is not int or k < 0 or type(v) is not int or not 0 < v <= 0x7fffffffffffffff
                       for k, v in all_actors.items())):
            raise ValueError('invalid tutorial combat hits')
        slot = self._slot(); changes = {}; defeats = 0
        with self.db:
            self.db.execute('BEGIN IMMEDIATE')
            self._require_cast_ready(slot, cooldown, cast_at)
            if rage_cast is not None:
                rage_state.before_cast(self,slot,rage_cast,cast_at)
            if cast is not None and self.vitals().current==0:
                raise CasterDefeated('caster is defeated')
            if hope_combo_step is not None:
                hope_combo.before_cast(self,slot,hope_combo_step)
            if rage_tick is not None and not rage_state.claim_tick(self,slot,*rage_tick):
                return (),self.tutorial_rewards()
            if fire_cast is not None:
                fire_state.before_cast(self, slot, fire_cast[0])
            hit_results = {}
            for actor, damage in hits.items():
                maximum = all_actors[actor]
                row = self.db.execute('SELECT current,maximum FROM tutorial_actor WHERE slot=? AND actor=?',
                                      (slot, actor)).fetchone()
                if row is not None and row[1] != maximum:
                    raise ValueError('tutorial actor maximum changed')
                before = Vitals(int(row[0]), int(row[1])).validate().current if row else maximum
                if rage_cast is not None:
                    damage=rage_state.damage_for(self,slot,rage_cast,actor,damage,before,maximum,cast_at)
                if fire_cast is not None:
                    damage=fire_state.damage_for(self,slot,fire_cast[0],actor,damage,before,maximum,cast_at)
                damage, result = combat_roll(damage)
                after = max(0, before - damage)
                if after != before:
                    changes[actor] = (before, after, maximum)
                    hit_results[actor] = result
                    defeats += int(before > 0 and after == 0)
            if not changes and not self_cast:
                return (), self.tutorial_rewards()
            if power_cost:
                row = self.db.execute('SELECT current,maximum FROM power WHERE slot=?', (slot,)).fetchone()
                pool = ResourcePool(*(row or (DEFAULT_POWER, DEFAULT_POWER))).validate()
                if pool.current < power_cost:
                    raise InsufficientPower('insufficient power resource')
                self.db.execute('INSERT OR REPLACE INTO power VALUES (?,?,?)',
                                (slot, pool.current - power_cost, pool.maximum))
            ability = (cooldown[0] if cooldown else cast[0] if cast else rage_tick[0][0] if rage_tick else 0)
            if isinstance(ability, str):      # Rage damage-over-time ticks are labelled 'dot:<ability>'
                ability = int(ability.rsplit(':', 1)[-1]) if ability.rsplit(':', 1)[-1].isdigit() else 0
            for actor, (before, after, maximum) in changes.items():
                self.db.execute('INSERT INTO combat_event(slot,created,actor,damage,result,ability) VALUES (?,?,?,?,?,?)',
                                (slot, time.time(), actor, before - after, hit_results.get(actor, HIT), ability))
            for actor, (_, after, maximum) in changes.items():
                self.db.execute('INSERT OR REPLACE INTO tutorial_actor VALUES (?,?,?,?)',
                                (slot, actor, after, maximum))
            if defeats:
                self.db.execute(
                    'INSERT INTO tutorial_reward(slot,xp,combat_complete) VALUES (?,?,0) '
                    'ON CONFLICT(slot) DO UPDATE SET xp=xp+excluded.xp',
                    (slot, defeats * xp_per_defeat))
                self._sync_tutorial_level(slot)
            states = dict(self.db.execute('SELECT actor,current FROM tutorial_actor WHERE slot=?', (slot,)))
            if all_actors and changes and all(states.get(k, v) == 0 for k, v in all_actors.items()):
                self.db.execute(
                    'INSERT INTO tutorial_reward(slot,xp,combat_complete) VALUES (?,0,1) '
                    'ON CONFLICT(slot) DO UPDATE SET combat_complete=1', (slot,))
            if cooldown is not None:
                self.db.execute('INSERT OR REPLACE INTO ability_cooldown VALUES (?,?,?)',
                                (slot, cooldown[0], float(cooldown[1])))
            if cast is not None:
                self.db.execute('INSERT INTO tutorial_cast(slot,created,ability,actor,x,y,z,primary_asset,secondary_asset) '
                                'VALUES (?,?,?,?,?,?,?,?,?)',
                                (slot, time.time(), cast[0], cast[1], *cast[2], cast[3], cast[4]))
            if changes and cast is not None:
                import combat_numbers
                import fire_content
                self._gain_supercharge(slot, fire_content.numbers().get(cast[0], {}).get('supercharge_gain')
                                       or combat_numbers.power_gain(power_cost))
            if fire_cast is not None:
                identifier, reached, might, share = fire_cast
                alive = [actor for actor in reached if actor not in changes or changes[actor][1] > 0]
                fire_state.after_cast(self, slot, identifier, cast_at, alive, might, share)
            if rage_cast is not None:
                rage_state.after_cast(self,slot,rage_cast,cast_at,changes)
            if hope_cast is not None:
                hope_power.commit_cast(self,slot,hope_cast,cast_at,changes)
            if hope_combo_step is not None:
                hope_combo.commit_cast(self,slot,hope_combo_step)
        ordered = tuple((actor, *changes[actor][:2]) for actor in sorted(changes))
        return ordered, self.tutorial_rewards()

    def tutorial_rewards(self):
        row = self.db.execute('SELECT xp,combat_complete FROM tutorial_reward WHERE slot=?',
                              (self._slot(),)).fetchone()
        if row is None:
            return TutorialRewards()
        return TutorialRewards(int(row[0]), bool(row[1])).validate()

    def add_tutorial_xp(self, amount):
        if type(amount) is not int or not 0 < amount <= 1000000:
            raise ValueError('invalid tutorial XP award')
        slot = self._slot()
        with self.db:
            self.db.execute('BEGIN IMMEDIATE')
            self._credit_tutorial_xp(slot, amount)
        return self.tutorial_rewards()

    def _credit_tutorial_xp(self, slot, amount):
        """Credit inside the caller's transaction, including progression writes."""
        if not self.db.in_transaction:
            raise RuntimeError('tutorial XP credit requires a transaction')
        if type(amount) is not int or not 0 < amount <= 1000000:
            raise ValueError('invalid tutorial XP award')
        self.db.execute(
            'INSERT INTO tutorial_reward(slot,xp,combat_complete) VALUES (?,?,0) '
            'ON CONFLICT(slot) DO UPDATE SET xp=xp+excluded.xp',
            (slot, amount))
        self._sync_tutorial_level(slot)

    def set_tutorial_combat_complete(self, complete=True):
        if type(complete) is not bool:
            raise ValueError('invalid tutorial combat completion')
        slot = self._slot()
        with self.db:
            self.db.execute(
                'INSERT INTO tutorial_reward(slot,xp,combat_complete) VALUES (?,0,?) '
                'ON CONFLICT(slot) DO UPDATE SET combat_complete=excluded.combat_complete',
                (slot, int(complete)))
        return self.tutorial_rewards()

    def ability_ready_at(self, ability):
        if type(ability) is not int or not 0 <= ability < 0xffffffff:
            raise ValueError('invalid cooldown ability')
        row = self.db.execute('SELECT ready_at FROM ability_cooldown WHERE slot=? AND ability=?',
                              (self._slot(), ability)).fetchone()
        return float(row[0]) if row else 0.0

    def set_ability_ready_at(self, ability, ready_at):
        if (type(ability) is not int or not 0 <= ability < 0xffffffff
                or not isinstance(ready_at, (int, float)) or ready_at < 0):
            raise ValueError('invalid cooldown state')
        with self.db:
            self.db.execute('INSERT OR REPLACE INTO ability_cooldown VALUES (?,?,?)',
                            (self._slot(), ability, float(ready_at)))

    def queue_tutorial_cast(self, ability, actor, primary_asset, secondary_asset=b'', vector=(0, 0, 0), now=None):
        if (type(ability) is not int or not 0 <= ability < 0xffffffff
                or type(actor) is not int or actor < 0
                or not isinstance(vector, tuple) or len(vector) != 3
                or any(type(v) is not int or not 0 <= v <= 0xffffffff for v in vector)
                or not isinstance(primary_asset, bytes) or not isinstance(secondary_asset, bytes)
                or not primary_asset or len(primary_asset) > 0x1000 or len(secondary_asset) > 0x1000):
            raise ValueError('invalid tutorial cast event')
        created = time.time() if now is None else now
        if not isinstance(created, (int, float)):
            raise ValueError('invalid tutorial cast time')
        with self.db:
            self.db.execute('INSERT INTO tutorial_cast(slot,created,ability,actor,x,y,z,primary_asset,secondary_asset) '
                            'VALUES (?,?,?,?,?,?,?,?,?)',
                            (self._slot(), float(created), ability, actor, *vector, primary_asset, secondary_asset))

    def pop_tutorial_casts(self, now=None, max_age=5.0, limit=16):
        current = time.time() if now is None else now
        if (not isinstance(current, (int, float)) or not isinstance(max_age, (int, float))
                or not 0 < max_age <= 60 or type(limit) is not int or not 1 <= limit <= 64):
            raise ValueError('invalid tutorial cast queue bounds')
        slot = self._slot()
        with self.db:
            self.db.execute('BEGIN IMMEDIATE')
            self.db.execute('DELETE FROM tutorial_cast WHERE slot=? AND created<?',
                            (slot, float(current) - float(max_age)))
            rows = self.db.execute('SELECT id,ability,actor,x,y,z,primary_asset,secondary_asset FROM tutorial_cast '
                                   'WHERE slot=? ORDER BY id LIMIT ?', (slot, limit)).fetchall()
            if rows:
                self.db.executemany('DELETE FROM tutorial_cast WHERE id=?', [(row[0],) for row in rows])
        return tuple(TutorialCast(int(row[1]), int(row[2]), (int(row[3]), int(row[4]), int(row[5])),
                                  bytes(row[6]), bytes(row[7])) for row in rows)

    def learned_abilities(self):
        return tuple(row[0] for row in self.db.execute(
            'SELECT ability FROM known_ability WHERE slot=? ORDER BY ability', (self._slot(),)))

    def unlock_ability(self, ability):
        if type(ability) is not int or not 0 <= ability < 0xffffffff:
            raise ValueError('invalid learned ability')
        with self.db:
            self.db.execute('INSERT OR IGNORE INTO known_ability VALUES (?,?)', (self._slot(), ability))
        return self.learned_abilities()

    def tray(self):
        return dict(self.db.execute('SELECT position,ability FROM tray WHERE slot=?', (self._slot(),)))

    def set_tray(self, slot, tray):
        with self.db:
            self.db.execute('DELETE FROM tray WHERE slot=?', (slot,))
            self.db.executemany('INSERT INTO tray VALUES (?,?,?)', [(slot, p, a) for p, a in dict(tray).items()])

    def choices(self):
        """Creation choices of the selected character as a dict, or None."""
        cursor = self.db.execute('SELECT faction,body,mentor,origin,power,weapon,weapon_style,movement,'
                                 'personality,height_bits FROM choices WHERE slot=?', (self._slot(),))
        row = cursor.fetchone()
        return dict(zip((d[0] for d in cursor.description), row)) if row else None

    def create(self, name, body='medium', level=1, world_entry=2):
        """Author a new character; never imports a player record."""
        from owned_character import BODIES, starter_appearance
        if not valid_name(name) or body not in BODIES or type(level) is not int or not 1 <= level <= 30:
            raise ValueError('invalid new character')
        with self.db:
            self.db.execute('BEGIN IMMEDIATE')
            existing = self.characters()
            if any(record.name.lower() == name.lower() for _, record in existing):
                raise ValueError('character name is taken')
            slot = max((s for s, _ in existing), default=0) + 1
            labels = (b'Hero', b'Fire', b'Dual Wield', b'Flight', b'Batman (Tech Origin)')
            record = character.CharacterRecord(
                u32_00=world_entry, u32_04=FIRST_CHARACTER_ID + slot - 1, name=name, level=level,
                references=tuple(character.AssetReference(raw_08=label) for label in labels),
                raw_1e4=BODIES[body]['tree'], i32_308=1,
                u8_1cd=1, u8_344=1, u8_345=1, appearance=starter_appearance(body))
            self.db.execute('INSERT INTO character VALUES (?,?)',
                            (slot, character.CharacterList(characters=(record,)).encode()))
            self._fill_pools(slot, record.level)
            self.db.execute('DELETE FROM location WHERE slot=?', (slot,))
        return slot, record

    def delete(self, slot):
        import ship_world
        with self.db:
            if not self.db.execute('SELECT 1 FROM character WHERE slot=?', (slot,)).fetchone():
                raise ValueError('no such local character')
            for table in _TABLES:
                self.db.execute(f'DELETE FROM {table} WHERE slot=?', (slot,))
            for table in ship_world.TABLES:
                if self.db.execute('SELECT 1 FROM sqlite_master WHERE type=? AND name=?',
                                   ('table', table)).fetchone():
                    self.db.execute(f'DELETE FROM {table} WHERE slot=?', (slot,))
            self.db.execute('DELETE FROM selected WHERE slot=?', (slot,))

    def character(self, world_entry=2):
        """The selected character, authoring a first one for an empty database."""
        slot = self.selected()
        if slot is None:
            slot, _ = self.create(b'Local Hero', world_entry=world_entry)
            self.select(slot)
        blob = self.db.execute('SELECT selection FROM character WHERE slot=?', (slot,)).fetchone()[0]
        return character.read_character_list(bytes(blob)).characters[0]

    def save_character(self, record):
        if not isinstance(record, character.CharacterRecord):
            raise ValueError('invalid local character record')
        selection = character.CharacterList(characters=(record,)).encode()
        with self.db:
            self.db.execute('INSERT OR REPLACE INTO character VALUES (?,?)', (self._slot(), selection))

    def _slot(self):
        # Location-only use (no owned character) keeps working in slot 1.
        return self.selected() or 1

    # --- the selected character's location and health -----------------------
    def load(self):
        row = self.db.execute('SELECT map,x,y,z,fx,fy,fz FROM location WHERE slot=?', (self._slot(),)).fetchone()
        return Location(bytes(row[0]), tuple(row[1:4]), tuple(row[4:])).validate() if row else None

    def save(self, location):
        location.validate()
        with self.db:
            self.db.execute('INSERT OR REPLACE INTO location (slot,map,x,y,z,fx,fy,fz) VALUES (?,?,?,?,?,?,?,?)',
                            (self._slot(), location.path, *location.bits, *location.direction))

    def power(self):
        row = self.db.execute('SELECT current,maximum FROM power WHERE slot=?', (self._slot(),)).fetchone()
        return ResourcePool(*(row or (DEFAULT_POWER, DEFAULT_POWER))).validate()

    def save_power(self, pool):
        pool.validate()
        with self.db:
            self.db.execute('INSERT OR REPLACE INTO power VALUES (?,?,?)',
                            (self._slot(), pool.current, pool.maximum))

    def restore_power(self, amount):
        if type(amount) is not int or not 0 < amount <= 1000000:
            raise ValueError('invalid power restoration')
        slot = self._slot()
        with self.db:
            self.db.execute('BEGIN IMMEDIATE')
            row = self.db.execute('SELECT current,maximum FROM power WHERE slot=?', (slot,)).fetchone()
            pool = ResourcePool(*(row or (DEFAULT_POWER, DEFAULT_POWER))).validate()
            current = min(pool.maximum, pool.current + amount)
            self.db.execute('INSERT OR REPLACE INTO power VALUES (?,?,?)', (slot, current, pool.maximum))
        return self.power()

    def regenerate_power(self, now):
        """Recovery at the live game's rate with a durable clock, serialized with cast spending."""
        if (isinstance(now, bool) or not isinstance(now, (int, float)) or not math.isfinite(now)
                or now < 0):
            raise ValueError('invalid power recovery clock')
        slot = self._slot()
        with self.db:
            self.db.execute('BEGIN IMMEDIATE')
            row = self.db.execute('SELECT updated FROM power_regen WHERE slot=?', (slot,)).fetchone()
            pool_row = self.db.execute('SELECT current,maximum FROM power WHERE slot=?', (slot,)).fetchone()
            pool = ResourcePool(*(pool_row or (DEFAULT_POWER, DEFAULT_POWER))).validate()
            if row is None or now < row[0]:
                self.db.execute('INSERT OR REPLACE INTO power_regen VALUES (?,?)', (slot, now))
                return pool
            steps = int(now - row[0])
            if not steps:
                return pool
            import combat_numbers
            rate = max(1, int(pool.maximum * combat_numbers.get('power_per_second')))
            current = min(pool.maximum, pool.current + min(steps, 30) * rate)
            self.db.execute('INSERT OR REPLACE INTO power VALUES (?,?,?)', (slot, current, pool.maximum))
            self.db.execute('UPDATE power_regen SET updated=? WHERE slot=?', (row[0] + steps, slot))
        return ResourcePool(current, pool.maximum)

    def note_hurt(self, slot, now):
        """The player was hit: health recovers slowly for a while (inside the caller's transaction)."""
        self.db.execute('INSERT OR REPLACE INTO health_regen VALUES (?,?,?)', (slot, now, now))

    def regenerate_health(self, now):
        """Recover health for the whole seconds since the last call; a defeated player stays down."""
        import combat_numbers
        slot = self._slot()
        row = self.db.execute('SELECT updated,hurt FROM health_regen WHERE slot=?', (slot,)).fetchone()
        if row is not None and row[0] <= now < row[0] + 1:
            return
        with self.db:
            self.db.execute('BEGIN IMMEDIATE')
            row = self.db.execute('SELECT updated,hurt FROM health_regen WHERE slot=?', (slot,)).fetchone()
            if row is None or now < row[0]:
                self.db.execute('INSERT OR REPLACE INTO health_regen VALUES (?,?,?)', (slot, now, row[1] if row else 0))
                return
            steps = int(now - row[0])
            fighting = now - row[1] < combat_numbers.get('combat_seconds')
            share = combat_numbers.get('health_per_second_in_combat' if fighting else 'health_per_second')
            self.db.execute('UPDATE vitals SET current=min(maximum,current+?) WHERE slot=? AND current>0',
                            (min(steps, 30) * max(1, int(self.vitals().maximum * share)), slot))
            self.db.execute('UPDATE health_regen SET updated=? WHERE slot=?', (row[0] + steps, slot))

    def vitals(self):
        row = self.db.execute('SELECT current,maximum FROM vitals WHERE slot=?', (self._slot(),)).fetchone()
        return Vitals(*(row or (100, 100))).validate()

    def save_vitals(self, vitals):
        vitals.validate()
        with self.db:
            self.db.execute('INSERT OR REPLACE INTO vitals VALUES (?,?,?)',
                            (self._slot(), vitals.current, vitals.maximum))
            if vitals.current == 0:
                self.db.execute('DELETE FROM hope_combo WHERE slot=?', (self._slot(),))


def avatar_at(message, location):
    """Replace owned position and direction in the replicated physics schema."""
    location.validate()
    avatar = as_stream.decode(message)
    if not isinstance(avatar, as_stream.ASEntityRelevant):
        raise ValueError('expected avatar relevance')
    result = []
    found = False
    for interface, payload in avatar.components:
        if interface == 2:
            component = components.read_component(2, payload)
            properties = []
            has_direction = False
            for prop in component.properties:
                if prop.index == 13:
                    has_direction = True
                    prop = replace(prop, value=components.ThreeU16(facing.to_half(location.direction)))
                if prop.index == 22:
                    found = True
                    prop = replace(prop, value=components.ThreeU32(location.bits))
                properties.append(prop)
            if not has_direction:
                properties.append(components.Property(13, components.ThreeU16(facing.to_half(location.direction))))
                properties.sort(key=lambda prop: prop.index)
            payload = replace(component, properties=tuple(properties)).encode()
        result.append((interface, payload))
    if not found:
        raise ValueError('avatar bootstrap lacks position property')
    return replace(avatar, components=tuple(result)).encode()
