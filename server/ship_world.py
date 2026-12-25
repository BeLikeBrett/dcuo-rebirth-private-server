"""Scripted Brainiac ship: recorded objectives, real NPCs, waves, simple AI.

Source data is `captures/data/ship-script.json` built by tools/ship_script.py from
the full live run live-shipexit-20261013b (guidance, NPC bootstraps). The default
ship's objectives/waypoints are readable content in data/ship-objectives.json;
quest_state builds their updates and reconnect snapshots locally.

Processes share state through the save database:
  * the zone (interest) process spawns NPCs, moves hostile ones toward the
    player, lets them hit the player, and removes them after death;
  * the main process advances the step script, sends the recorded objective
    updates and guidance and grants the one-time objective XP;
  * combat handlers in the main process see living NPCs through `Roster`.
NPC health uses the existing tutorial_actor table, ordinals from NPC_BASE.

Enabled with DCUO_SHIP_SCRIPT=1 (or a path). Behaviour that is authored
here rather than observed is marked as such.
"""
import json
import math
import os
import struct
import time
from dataclasses import dataclass

import as_stream
import combat_reports
import paths
import components
import interest
import quest_state

HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_PATH = paths.data('captures/data/ship-script.json')
QUEST_PATH = paths.data('data/ship-objectives.json')
PROP_BASE = 5000            # ordinals of destructible props
DROP_SPEED = 14.0            # units/s a hovering sentry falls to the player's floor
COUPLING_HEALTH, EMITTER_HEALTH = 120, 499   # power couplings and their force-field emitters
NPC_BASE = 1000
IRRELEVANT = bytes.fromhex('10030003')

# Allies and props are never hostile: Superman/Wonder Woman-class health,
# destructible debris and swarm objects, and very large health pools.
NON_HOSTILE = {48290, 1000000, 38308, 21803, 26, 2}

# --- authored behaviour (not observed; tune against recordings) -------------
AGGRO_RADIUS = 28.0         # metres within which a hostile chases the player
WAVE_AGGRO_RADIUS = 120.0   # scripted waves come for the player from further away
STOP_DISTANCE = 2.2         # melee standoff
NPC_SPEED = 5.5             # m/s while chasing
NPC_HIT_EVERY = 2.0         # seconds between an NPC's hits on the player
# Retail Brainiac sentry hits on a level 1-3 player: 2 to 4, mostly 4
# (live-shipexit-20261013b, ability 1582618, 157 hits).
NPC_HIT_DAMAGE = (2, 3, 4, 4, 4)
REMOVE_AFTER = 2.5          # seconds from death to removal
FLING_SPEED, FLING_TIME = 11.0, 0.45      # how a Hope finisher throws what it kills
XP_PER_KILL = 2             # retail kills gave 1-2 XP
# --- observed --------------------------------------------------------------
# One-time objective XP (live-fulltutorial-20261013a, live-shipexit-20261013b)
STEP_XP = {3: 500, 4: 1333}
# Leaving the ship (retail): interact at the exit after Brainiac (live-shipexit-20261013b,
# player at 376.7,109.5; 100e00e2 -> 100e00e6 -> BeginZone PLAYROOMS/MPYR0107/MPYR0107),
# with the remaining tutorial XP.
EXIT_STEP, EXIT_AT, EXIT_RADIUS, EXIT_XP = 22, (375.5, 108.5, 9.16), 6.0, 2167
FINAL_XP = 2167

# Step -> trigger. Steps 1-3 keep the existing stage logic (first movement,
# speaking with Superman, debris cleared). Positions are where the real
# player stood when the real server advanced.
TRIGGERS = {
    4: ('wave_dead', 3, (-40.0, -90.0), 70.0),     # the corridor group; the far ones wait in the big room
    5: ('area_clear', (68.7, -55.1, 48.9), 26.0),
    6: ('reach', (79.3, -83.4, 54.9), 3.5),
    7: ('reach', (234.2, -101.5, 22.0), 10.0),
    8: ('area_clear', (242.0, -104.0, 22.0), 30.0),
    # tight: 2.1 s after this step a door (007efbd7) closes behind the player; a wide
    # radius closed it in front of them (retail fired at 306.8,-19.3)
    9: ('reach', (307.0, -19.0, 22.0), 4.0),
    10: ('area_clear', (328.0, -21.1, 21.9), 40.0),
    11: ('reach', (469.5, 38.8, 22.0), 12.0),
    12: ('immediate',),
    13: ('wave_dead', 12, None, None),
    14: ('reach', (644.0, 31.0, 14.0), 25.0),
    15: ('area_clear', (671.3, 29.0, 6.3), 30.0),
    16: ('interact', (691.2, 42.7, 6.3), 6.0),     # retail interacted from 4.3 away
    # the three power couplings (recorded keys), counted as the objective counts them
    17: ('props_dead', (0x039a4b, 0x039a73, 0x039a36), 1),
    18: ('props_dead', (0x039a4b, 0x039a73, 0x039a36), 2),
    19: ('props_dead', (0x039a4b, 0x039a73, 0x039a36), 3),
    20: ('reach', (691.3, 82.6, 8.0), 10.0),          # the AI core
    21: ('reach', (459.7, 98.6, 6.7), 15.0),          # out of the exploding section, to Brainiac
    22: ('wave_dead', 21, None, None),                # Brainiac (spawned at step 21)
}


HINT = bytes.fromhex('100e0212')
# The recording was made with a Fire character; these cards name its powers.
FIRE_WORDS = (b'Detonate', b'Flashpoint', b'Fire Abilit', b'Fire Powers')


def _fire_specific(wire):
    return wire[:4] == HINT and any(word in wire for word in FIRE_WORDS)


def load(path=None, zone_keys=()):
    """zone_keys: entity keys of the zone the client actually loaded.

    Entity keys carry the zone instance in their top 32 bits. Script NPCs come
    from another recorded session, so they are re-homed into the local
    instance; the client ignored them otherwise.
    """
    path = path or os.environ.get('DCUO_SHIP_SCRIPT_FILE', DEFAULT_PATH)
    with open(path) as handle:
        data = json.load(handle)
    if os.path.realpath(path) == os.path.realpath(DEFAULT_PATH):
        with open(QUEST_PATH) as handle:
            quests = json.load(handle)
        payloads = [bytes.fromhex(step['objective']) for step in data['steps']]
        if (quests['schema'] != 1 or len(quests['steps']) != len(data['steps']) or
                quests['source_objectives_sha256'] != quest_state.fingerprint(payloads)):
            raise ValueError('ship objective content does not match the script source')
        data['quest_steps'] = quests['steps']
    return Script(data, zone_keys)


def enabled():
    return os.environ.get('DCUO_SHIP_SCRIPT') == '1'


@dataclass
class Npc:
    ordinal: int
    entity_key: int
    maximum: int
    spawn: tuple
    boot: bytes
    step: int            # -1: placed in the world from the start; else wave of that step
    prop: bool = False   # a destructible prop (no physics): crate, coupling, emitter, terminal
    friendly: bool = False   # set by instance scripts from recorded evidence (never attacked)
    path: tuple = ()         # instance scripts: recorded walk of a friendly NPC ({'step','at'})

    @property
    def hostile(self):
        return (not self.prop and not self.friendly and self.maximum not in NON_HOSTILE
                and self.maximum is not None)


class Script:
    def __init__(self, data, zone_keys=()):
        import collections
        # Table prefix and ordinal ranges: the tutorial ship keeps 'ship' and
        # 1000/5000; other recorded instances (instance_world) bring their own
        # so their progress and NPC health never mix with the ship's.
        self.prefix = data.get('prefix', 'ship')
        npc_base, prop_base = data.get('npc_base', NPC_BASE), data.get('prop_base', PROP_BASE)
        zone_keys = set(zone_keys)
        instance = collections.Counter(k >> 32 for k in zone_keys).most_common(1)
        self.instance = instance[0][0] if instance else None
        self.steps = data['steps']
        if 'quest_steps' in data:
            if len(data['quest_steps']) != len(self.steps):
                raise ValueError('ship objective step count mismatch')
            self.quests = quest_state.Timeline(data['quest_steps'])
        else:
            # Custom legacy scripts are decoded/validated once, never replayed
            # as opaque objective bodies. Unknown types fail closed on load.
            self.quests = quest_state.Timeline.from_payloads(
                bytes.fromhex(step['objective']) for step in self.steps)
        npcs = []
        for record in data['ambient']:
            npcs.append((record, -1))
        for index, step in enumerate(self.steps):
            for record in step['spawn']:
                npcs.append((record, index))
        self.npcs = []
        for ordinal, (record, step) in enumerate(npcs):
            boot = bytes.fromhex(record['boot'])
            command, _ = interest.read_command(boot, 0)
            if record['pos'] is None or record['max'] is None:
                continue
            key = command.entity_key
            if self.instance is not None:
                key = (self.instance << 32) | (key & 0xffffffff)
                while key in zone_keys:            # never collide with the loaded zone
                    key += 0x10000000
            self.npcs.append(Npc(npc_base + ordinal, key, record['max'],
                                 tuple(record['pos']), boot, step))
        # destructible props (tools/ship_props.py), their own ordinal range
        self.props = []
        for index, record in enumerate(data.get('props', ())):
            boot = bytes.fromhex(record['boot'])
            command, _ = interest.read_command(boot, 0)
            key = command.entity_key
            if self.instance is not None:
                key = (self.instance << 32) | (key & 0xffffffff)
                while key in zone_keys:
                    key += 0x10000000
            self.props.append(Npc(prop_base + index, key, record['max'], tuple(record['pos']), boot, -1, True))
        self.npcs.extend(self.props)
        # recorded key (low 32 bits) -> ordinal, for triggers naming recorded props
        self.recorded = {}
        for ordinal, (record, _) in enumerate(npcs):
            self.recorded[interest.read_command(bytes.fromhex(record['boot']), 0)[0].entity_key & 0xffffffff] = npc_base + ordinal
        for index, record in enumerate(data.get('props', ())):
            self.recorded[interest.read_command(bytes.fromhex(record['boot']), 0)[0].entity_key & 0xffffffff] = prop_base + index
        self.by_ordinal = {n.ordinal: n for n in self.npcs}
        # retail state changes to placed objects at objective changes (tools/ship_props.py --updates)
        self.step_updates = [(u['step'], self.recorded.get(u['key']), u['iface'], bytes.fromhex(u['payload']))
                             for u in data.get('step_updates', ()) if u['key'] in self.recorded]

    def objective(self, step):
        return self.quests.update(step)

    def objective_snapshot(self, step):
        return self.quests.snapshot(step)

    def doors(self, step):
        return [(row['delay'], bytes.fromhex(row['wire'])) for row in self.steps[step].get('doors', ())]

    def guidance(self, step):
        """[(delay seconds, wire)] for a step, in recorded order."""
        out = []
        for row in self.steps[step]['guidance']:
            if isinstance(row, str):
                out.append((0.0, bytes.fromhex(row)))
            else:
                out.append((row['delay'], bytes.fromhex(row['wire'])))
        return out


# --- shared state ------------------------------------------------------------
TABLES = {
    'ship_step': '(slot INTEGER PRIMARY KEY, step INTEGER NOT NULL, entered REAL NOT NULL)',
    'ship_npc': '(slot INTEGER NOT NULL, npc INTEGER NOT NULL, x REAL NOT NULL, y REAL NOT NULL, '
                'z REAL NOT NULL, state INTEGER NOT NULL, died REAL NOT NULL DEFAULT 0, '
                'PRIMARY KEY (slot, npc))',
    'ship_reward': '(slot INTEGER NOT NULL, step INTEGER NOT NULL, PRIMARY KEY (slot, step))',
    'ship_interact': '(slot INTEGER PRIMARY KEY, at REAL NOT NULL)',
    # Highest step enqueued. Delayed lines persist independently until emitted.
    'ship_guided': '(slot INTEGER PRIMARY KEY, step INTEGER NOT NULL)',
    'ship_guidance_pending': '(slot INTEGER NOT NULL, step INTEGER NOT NULL, line INTEGER NOT NULL, '
                             'due REAL NOT NULL, wire BLOB NOT NULL, PRIMARY KEY (slot, step, line))',
}
DORMANT, ALIVE, DEAD, REMOVED = 0, 1, 2, 3


def tables(prefix='ship'):
    return {prefix + name[4:]: schema for name, schema in TABLES.items()}


def ensure(store, prefix='ship'):
    with store.db:
        for name, schema in tables(prefix).items():
            store.db.execute(f'CREATE TABLE IF NOT EXISTS {name} {schema}')


def current_step(store, prefix='ship'):
    row = store.db.execute(f'SELECT step FROM {prefix}_step WHERE slot=?', (store._slot(),)).fetchone()
    if prefix != 'ship':
        return row[0] if row else 0
    stage = min(store.tutorial_stage(), 3)
    return max(stage, row[0] if row else 0)


def set_step(store, step, prefix='ship'):
    with store.db:
        store.db.execute(f'INSERT OR REPLACE INTO {prefix}_step VALUES (?,?,?)', (store._slot(), step, time.time()))


def npc_rows(store, prefix='ship'):
    return {row[0]: row[1:] for row in store.db.execute(
        f'SELECT npc,x,y,z,state,died FROM {prefix}_npc WHERE slot=?', (store._slot(),))}


def activate(store, script, step):
    """Make a step's wave (and, once, every placed NPC) present."""
    slot = store._slot()
    with store.db:
        for npc in script.npcs:
            if npc.step == step or (npc.step == -1 and step == 0):
                store.db.execute(f'INSERT OR IGNORE INTO {getattr(script, "prefix", "ship")}_npc(slot,npc,x,y,z,state) VALUES (?,?,?,?,?,?)',
                                 (slot, npc.ordinal, *npc.spawn, ALIVE))


def health(store, npc):
    return store.tutorial_actor_health(npc.ordinal, npc.maximum).current


class Roster:
    """Live combat targets for the main-process handlers (iterated per use)."""
    live = True

    def __init__(self, store, script, static=()):
        self.store, self.script, self.static = store, script, tuple(static)
        self.prefix = getattr(script, "prefix", "ship")

    def npc(self, ordinal):
        """The scripted NPC behind a target, alive or not."""
        return self.script.by_ordinal.get(ordinal)

    def __iter__(self):
        from tutorial_ship import StandingActor
        out = list(self.static)
        for ordinal, (x, y, z, state, _) in npc_rows(self.store, self.prefix).items():
            npc = self.script.by_ordinal.get(ordinal)
            if npc is not None and (npc.hostile or npc.prop) and state == ALIVE:
                out.append(StandingActor(ordinal, npc.entity_key, (x, y, z),
                                         health(self.store, npc), npc.maximum))
        return iter(out)

    def __len__(self):
        return sum(1 for _ in self)


# --- zone process --------------------------------------------------------------
def _half(value):
    return struct.unpack('>H', struct.pack('>e', max(-65504.0, min(65504.0, value))))[0]


def physics_update(npc, position, velocity, frame):
    speed = math.hypot(*velocity[:2])
    direction = (velocity[0] / speed, velocity[1] / speed, 0.0) if speed > 1e-3 else None
    props = [components.Property(17, components.I32(frame)),
             components.Property(21, components.ThreeU16(tuple(_half(v) for v in velocity))),
             components.Property(22, components.ThreeU32(struct.unpack('>III', struct.pack('>fff', *position))))]
    if direction:
        bits = tuple(_half(v) for v in direction)
        props[1:1] = [components.Property(13, components.ThreeU16(bits)),
                      components.Property(14, components.ThreeU16(bits))]
    return interest.InterestData(npc.entity_key, 2, components.Component(2, tuple(props)).encode())


def spawn_bootstrap(npc, position, frame):
    """The recorded bootstrap with its physics clock and position made local.

    Recorded bodies carry the retail session's physics frame (thousands of
    ticks in). The local zone clock starts near zero, so every movement update
    would look older than the spawn and be ignored by the client.
    """
    command, _ = interest.read_command(npc.boot, 0)
    out = []
    for interface_id, payload in command.components:
        if interface_id == 2:
            try:
                comp = components.read_component(2, payload)
            except Exception:
                out.append((interface_id, payload))
                continue
            props = []
            for prop in comp.properties:
                if prop.index == 17:
                    prop = components.Property(17, components.I32(frame))
                elif prop.index == 22:
                    prop = components.Property(22, components.ThreeU32(
                        struct.unpack('>III', struct.pack('>fff', *position))))
                props.append(prop)
            payload = components.Component(2, tuple(props)).encode()
        out.append((interface_id, payload))
    from dataclasses import replace
    # u32_d0 is the physics frame at which the entity became relevant in the
    # recorded session (Superman 340, a later sentry 8039); a value ahead of
    # the local clock keeps the client from showing the entity.
    return replace(command, entity_key=npc.entity_key, components=tuple(out),
                   u32_d0=max(0, frame) & 0xffffffff).encode()


def removal(npc, frame):
    return (IRRELEVANT + __import__('kcodec').signed(1) + interest.split64(npc.entity_key)
            + __import__('kcodec').signed(1) + __import__('kcodec').unsigned(frame & 0xffffffff))


class ZonePush:
    """Interest-process tick: spawn, chase, hit, remove."""

    def __init__(self, store, script, log=None, actors=()):
        self.actors = actors        # also resolves recorded (static) actors for combat reports
        self.store, self.script = store, script
        self.log = log or (lambda *_: None)
        self.last = time.monotonic()
        self.prefix = getattr(script, 'prefix', 'ship')
        ensure(store, self.prefix)

    def _frame(self, conn):
        anchor = getattr(conn, 'frame_anchor', None)
        if anchor:
            base, started, _ = anchor
            return base + int((time.monotonic() - started) * 30)
        return int(time.monotonic() * 30)

    def __call__(self, conn):
        if not getattr(conn, 'replay_served', {}).get(bytes.fromhex('100e0029')):
            return ()
        now, mono = time.time(), time.monotonic()
        dt, self.last = min(0.5, mono - self.last), mono
        location = self.store.load()
        if location is None:
            return ()
        import tutorial_ship
        player = tutorial_ship._location_xyz(location)
        if not conn.__dict__.get('ship_props_ready'):
            # props exist from the start, also for saves made before they were added
            conn.ship_props_ready = True
            slot = self.store._slot()
            with self.store.db:
                for prop in self.script.props:
                    self.store.db.execute(f'INSERT OR IGNORE INTO {self.prefix}_npc(slot,npc,x,y,z,state) VALUES (?,?,?,?,?,?)',
                                          (slot, prop.ordinal, *prop.spawn, ALIVE))
        rows = npc_rows(self.store, self.prefix)
        sent = conn.__dict__.setdefault('ship_sent', set())
        frame = self._frame(conn)
        commands, raw = [], []
        for ordinal, (x, y, z, state, died) in rows.items():
            npc = self.script.by_ordinal.get(ordinal)
            if npc is None or state == REMOVED:
                continue
            if ordinal not in sent:
                if state != ALIVE:
                    continue
                raw.append(spawn_bootstrap(npc, (x, y, z), frame))
                sent.add(ordinal)
                continue
            if npc.prop:
                # retail per destroyed prop: health 0 and interface 38, then removal
                if state == ALIVE and health(self.store, npc) == 0:
                    self._set(ordinal, (x, y, z), REMOVED, now)
                    raw.extend(interest.InterestData(npc.entity_key, i, p).encode()
                               for i, p in tutorial_ship.DEATH_COMPONENTS)
                    raw.append(removal(npc, frame))
                    if npc.maximum == COUPLING_HEALTH:
                        self._kill_emitter(npc, rows)
                continue
            if state == ALIVE and npc.hostile and health(self.store, npc) == 0:
                import hope_power
                away = math.dist((x, y), player[:2])
                if hope_power.is_hope(self.store) and 0.1 < away < 12:
                    # Hope's killing blow throws them: a burst outward, stopped after FLING_TIME.
                    ux, uy = (x - player[0]) / away, (y - player[1]) / away
                    x, y = x + ux * FLING_SPEED * FLING_TIME, y + uy * FLING_SPEED * FLING_TIME
                    conn.__dict__.setdefault('ship_flung', {})[ordinal] = mono + FLING_TIME
                    commands.append(physics_update(npc, rows[ordinal][:3], (ux * FLING_SPEED, uy * FLING_SPEED, 0.0), frame))
                else:
                    commands.append(physics_update(npc, (x, y, z), (0.0, 0.0, 0.0), frame))
                self._set(ordinal, (x, y, z), DEAD, now)
                continue
            if state == DEAD and conn.__dict__.get('ship_flung', {}).get(ordinal, math.inf) <= mono:
                del conn.ship_flung[ordinal]
                commands.append(physics_update(npc, (x, y, z), (0.0, 0.0, 0.0), frame))
            if state == DEAD and now - died >= REMOVE_AFTER:
                self._set(ordinal, (x, y, z), REMOVED, died)
                raw.append(removal(npc, frame))
                continue
            if state != ALIVE or not npc.hostile:
                continue
            gap = math.dist((x, y), player[:2])
            # A scripted wave is sent at the player ("Sentries are headed your
            # way!"); placed NPCs only react when the player comes close.
            reach = WAVE_AGGRO_RADIUS if npc.step >= 0 else AGGRO_RADIUS
            if gap <= reach and z - player[2] > 6:
                # Retail: sentries hovering above (e.g. z 60 over a z 22 floor near
                # 236,-102) drop to the player's floor when the player comes near,
                # then fight (live-shipexit-20261013b).
                z = max(player[2], z - DROP_SPEED * dt)
                self._set(ordinal, (x, y, z), ALIVE, 0)
                commands.append(physics_update(npc, (x, y, z), (0.0, 0.0, -DROP_SPEED), frame))
                continue
            if gap > reach or abs(z - player[2]) > 6:
                continue
            moving = conn.__dict__.setdefault('ship_moving', set())
            # Each one heads for its own place around the player, fanned out over the side it
            # comes from, instead of all standing inside each other.
            side = math.atan2(y - player[1], x - player[0]) if gap > STOP_DISTANCE + 1.5 else None
            spots = conn.__dict__.setdefault('ship_spots', {})
            if side is not None or ordinal not in spots:
                spots[ordinal] = (side if side is not None else math.atan2(y - player[1], x - player[0])) \
                    + math.radians((ordinal * 2 % 5 - 2) * 38)
            goal = (player[0] + STOP_DISTANCE * math.cos(spots[ordinal]),
                    player[1] + STOP_DISTANCE * math.sin(spots[ordinal]))
            way = math.dist((x, y), goal)
            if way > 0.3 and (gap > STOP_DISTANCE + 0.3 or ordinal in moving):
                step = min(NPC_SPEED * dt, way)
                ux, uy = (goal[0] - x) / way, (goal[1] - y) / way
                x, y = x + ux * step, y + uy * step
                self._set(ordinal, (x, y, z), ALIVE, 0)
                moving.add(ordinal)
                commands.append(physics_update(npc, (x, y, z), (ux * NPC_SPEED, uy * NPC_SPEED, 0.0), frame))
            elif ordinal in moving:
                # Arrived: say so once, or the client keeps running it past the player.
                moving.discard(ordinal)
                commands.append(physics_update(npc, (x, y, z), (0.0, 0.0, 0.0), frame))
            else:
                last = conn.__dict__.setdefault('ship_hit', {}).get(ordinal, 0)
                if now - last >= NPC_HIT_EVERY:
                    conn.ship_hit[ordinal] = now
                    vit = self.store.vitals()
                    if vit.current > 1:
                        import random
                        attack = combat_reports.npc_attack(npc.maximum, npc.entity_key, self._player_key(),
                                                           frame, player, random)
                        if attack:
                            activation, report, damage = attack
                            if activation:
                                raw.append(activation)   # the attack animation and effects
                        else:
                            damage = random.choice(NPC_HIT_DAMAGE)
                            report = combat_reports.report('npc_sentry', npc.entity_key, self._player_key(),
                                                           damage, 5, frame, player)
                        import rage_state
                        hit = rage_state.receive_damage(self.store, damage, now,
                                                        minimum_health=1, details=True)
                        raw.append(combat_reports.with_applied_damage(report, hit.applied))
                        import fire_state
                        import ice_state
                        fire_state.struck(self.store, npc, now)
                        if ice_state.reflect(self.store, npc, tutorial_ship.AUTHORED_XP_PER_ACTOR, now):
                            self.log(f'    Reflection returned {ice_state.REFLECT_DAMAGE} to {npc.ordinal}')
        raw.extend(self._player_hit_reports(conn, frame))
        commands.extend(self._step_updates(conn, rows, sent))
        probe = os.environ.get('DCUO_SHIP_PROBE')
        if probe and not conn.__dict__.get('ship_probe_sent'):
            # Diagnostic: clone a known-rendering zone entity through this path.
            conn.ship_probe_sent = True
            command, _ = interest.read_command(bytes.fromhex(open(probe).read().strip()), 0)
            fake = Npc(0, (command.entity_key & ~0xffffffff) | 0x7fff0001, 0, (0, 0, 0), command.encode(), -1)
            raw.append(spawn_bootstrap(fake, (player[0] + 2.0, player[1] + 3.0, player[2]), frame))
            self.log('    ship probe clone sent')
        out = []
        if raw:
            for chunk in range(0, len(raw), 8):
                out.append(_frame_of_raw(raw[chunk:chunk + 8]))
            self.log(f'    ship zone sent {len(raw)} spawn/removal commands')
        if commands:
            out.append(interest.frame(commands))
        return out

    def _step_updates(self, conn, rows, sent):
        """Retail's object state changes for every step reached, once each, after the object spawned."""
        done = conn.__dict__.setdefault('ship_updates_done', set())
        step = current_step(self.store, self.prefix)
        out = []
        for index, (at, ordinal, iface, payload) in enumerate(self.script.step_updates):
            if index in done or at > step or ordinal not in sent:
                continue
            done.add(index)
            row = rows.get(ordinal)
            if row is None or row[3] == REMOVED:
                continue
            out.append(interest.InterestData(self.script.by_ordinal[ordinal].entity_key, iface, payload))
        if out:
            self.log(f'    ship object updates sent: {len(out)}')
        return out

    def _kill_emitter(self, coupling, rows):
        """A power coupling takes the nearest force-field emitter with it (retail steps 17-19)."""
        near = [(math.dist(coupling.spawn, p.spawn), p) for p in self.script.props
                if p.maximum == EMITTER_HEALTH and rows.get(p.ordinal, (0, 0, 0, ALIVE))[3] == ALIVE]
        near = [item for item in near if item[0] <= 6.0]
        if near:
            emitter = min(near, key=lambda item: item[0])[1]
            with self.store.db:
                self.store.db.execute('INSERT OR REPLACE INTO tutorial_actor VALUES (?,?,?,?)',
                                      (self.store._slot(), emitter.ordinal, 0, emitter.maximum))

    def _player_key(self):
        import owned_character
        return owned_character.entity_key(self.store.character())

    def _player_hit_reports(self, conn, frame):
        """A CombatReport for every hit the game process logged since the last tick."""
        slot = self.store.selected()
        seen = conn.__dict__.get('combat_seen')
        if seen is None:   # first tick on this connection: history is not replayed
            row = self.store.db.execute('SELECT MAX(id) FROM combat_event').fetchone()
            conn.combat_seen = row[0] or 0
            return []
        rows = self.store.db.execute('SELECT id,actor,damage,result,ability FROM combat_event '
                                     'WHERE id>? AND slot=? ORDER BY id', (seen, slot)).fetchall()
        out = []
        for event, actor, damage, result, ability_id in rows:
            conn.combat_seen = event
            if not isinstance(ability_id, int):     # rows written before the 'dot:' fix
                tail = str(ability_id).rsplit(':', 1)[-1]
                ability_id = int(tail) if tail.isdigit() else 0
            npc = self.script.by_ordinal.get(actor)
            if npc is not None:
                key, row = npc.entity_key, npc_rows(self.store, self.prefix).get(actor)
                position = row[:3] if row else (0.0, 0.0, 0.0)
            else:
                standing = next((a for a in self.actors if a.ordinal == actor), None)
                if standing is None:
                    continue
                key, position = standing.entity_key, standing.position
            kind = 'player_power' if ability_id else 'player_melee'
            out.append(combat_reports.report(kind, self._player_key(), key, damage, result,
                                             frame, position, ability_id))
        return out

    def _set(self, ordinal, pos, state, died):
        with self.store.db:
            self.store.db.execute(f'UPDATE {self.prefix}_npc SET x=?,y=?,z=?,state=?,died=? WHERE slot=? AND npc=?',
                                  (*pos, state, died, self.store._slot(), ordinal))


def _frame_of_raw(commands):
    body = b''.join(commands)
    return interest.FRAME + interest._blob(body)


# --- main process ----------------------------------------------------------------
class MainScript:
    """Advance the step script; return messages for the player's connection."""

    def __init__(self, store, script, log=None):
        self.store, self.script = store, script
        self.log = log or (lambda *_: None)
        self.exit_to = None         # conn -> zone-entry messages (set by game_replay)
        self.pending = []           # (due time, guidance wire)
        self.prefix = getattr(script, 'prefix', 'ship')
        ensure(store, self.prefix)

    def interacted(self):
        with self.store.db:
            self.store.db.execute(f'INSERT OR REPLACE INTO {self.prefix}_interact VALUES (?,?)', (self.store._slot(), time.time()))

    def _trigger(self, step, player):
        rule = TRIGGERS.get(step)
        if rule is None:
            return False
        kind = rule[0]
        rows = npc_rows(self.store, self.prefix)
        if kind == 'immediate':
            return True
        if kind == 'reach':
            return math.dist(player, rule[1]) <= rule[2]
        if kind == 'wave_dead':
            centre, radius = rule[2], rule[3]
            wave = [n for n in self.script.npcs if n.step == rule[1] and n.hostile
                    and (centre is None or math.dist(n.spawn[:2], centre) <= radius)]
            return bool(wave) and all(rows.get(n.ordinal, (0, 0, 0, ALIVE, 0))[3] >= DEAD or
                                      health(self.store, n) == 0 for n in wave)
        if kind == 'area_clear':
            centre, radius = rule[1], rule[2]
            if math.dist(player[:2], centre[:2]) > radius + 10:
                return False
            for ordinal, (x, y, z, state, _) in rows.items():
                npc = self.script.by_ordinal.get(ordinal)
                if npc and npc.hostile and state == ALIVE and health(self.store, npc) > 0 \
                        and math.dist((x, y), centre[:2]) <= radius:
                    return False
            return True
        if kind == 'props_dead':
            rows = npc_rows(self.store, self.prefix)
            dead = 0
            for low in rule[1]:
                ordinal = self.script.recorded.get(low)
                npc = self.script.by_ordinal.get(ordinal)
                if npc is not None and (rows.get(ordinal, (0, 0, 0, ALIVE))[3] >= DEAD or health(self.store, npc) == 0):
                    dead += 1
            return dead >= rule[2]
        if kind == 'interact':
            row = self.store.db.execute(f'SELECT at FROM {self.prefix}_interact WHERE slot=?', (self.store._slot(),)).fetchone()
            return bool(row) and time.time() - row[0] < 5 and math.dist(player, rule[1]) <= rule[2]
        return False

    def tick(self, conn, entity_key):
        import tutorial_ship
        location = self.store.load()
        if location is None or location.path != tutorial_ship.MAP:
            return []
        player = tutorial_ship._location_xyz(location)
        step = current_step(self.store, self.prefix)
        nxt = step + 1
        if nxt < len(self.script.steps) and nxt >= 4 and self._trigger(nxt, player):
            set_step(self.store, nxt, self.prefix)
            step = nxt
            self.log(f'    ship script step {step}')
        out = []
        sent = getattr(conn, 'ship_step_sent', -1)
        # Door changes replayed on (re)connect must wait for the map: sent before
        # the client finished loading (DONE_LOADING), they were dropped and the
        # north door stayed shut. Retail sends them mid-play.
        ready_at = conn.__dict__.get('ship_ready_at')
        if ready_at is None and getattr(conn, 'player_ready', False):
            ready_at = conn.ship_ready_at = time.time() + 3.0
        if sent < step and (sent >= 0 or (ready_at is not None and time.time() >= ready_at)):
            for s in range(sent + 1, step + 1):
                for delay, wire in self.script.doors(s):
                    # a reconnect replays every door change so far at once
                    self.pending.append((time.time() + (delay if sent >= 0 else 0.0), wire))
                activate(self.store, self.script, s)
                if sent >= 0:
                    out.append(as_stream.ASInterestData(entity_key, 54, self.script.objective(s)).encode())
                if s in STEP_XP and self._reward(s):
                    self.log(f'    ship objective XP +{STEP_XP[s]}')
            if sent < 0:
                # A fresh connection needs the current maps, not every finished
                # objective in its history. World catch-up above still restores
                # doors/NPCs and reconciles one-time rewards independently.
                out.append(as_stream.ASInterestData(entity_key, 54,
                    self.script.objective_snapshot(step)).encode())
            conn.ship_step_sent = step
        # Guidance must wait for the same map-ready boundary as the objectives.
        if getattr(conn, 'ship_step_sent', -1) >= step:
            out.extend(self._guidance(step))
        due = [w for at, w in self.pending if at <= time.time()]
        self.pending = [(at, w) for at, w in self.pending if at > time.time()]
        out.extend(due)
        if step >= EXIT_STEP and self.exit_to is not None and not conn.__dict__.get('ship_left'):
            row = self.store.db.execute(f'SELECT at FROM {self.prefix}_interact WHERE slot=?', (self.store._slot(),)).fetchone()
            near = math.dist(player, EXIT_AT) <= EXIT_RADIUS
            # APPROXIMATION: retail leaves on an interact (hold E) with a level usable whose
            # prompt the private ship does not enable yet, so standing at the exit 2 s also works.
            since = conn.__dict__.get('ship_exit_since')
            conn.ship_exit_since = (since or time.time()) if near else None
            dwelt = near and time.time() - conn.ship_exit_since >= 2.0
            if near and ((row and time.time() - row[0] < 5) or dwelt):
                if self._reward(EXIT_STEP + 1):
                    self.log(f'    ship exit XP +{EXIT_XP}')
                out.extend(self.exit_to(conn))
                conn.ship_left = True
                self.log('    left the ship: zone change to the safehouse')
        return out

    def _guidance(self, step):
        """Persist scheduling with its checkpoint; survive process/connection loss.

        Delivery here means returned to the transport, not client acknowledgement.
        The transaction prevents concurrent connections from emitting a row twice.
        """
        slot, now = self.store._slot(), time.time()
        power = self._power()
        with self.store.db:
            self.store.db.execute('BEGIN IMMEDIATE')
            P = self.prefix
            row = self.store.db.execute(f'SELECT step FROM {P}_guided WHERE slot=?', (slot,)).fetchone()
            guided = row[0] if row else -1
            for s in range(guided + 1, step + 1):
                for line, (delay, wire) in enumerate(self.script.guidance(s)):
                    if power != b'Fire' and _fire_specific(wire):
                        wire = self._reworded(power, wire)
                        if wire is None:
                            continue
                    self.store.db.execute(f'INSERT OR IGNORE INTO {P}_guidance_pending VALUES (?,?,?,?,?)',
                                          (slot, s, line, now + (delay if s == step else 0.0), wire))
            if guided < step:
                self.store.db.execute(f'INSERT OR REPLACE INTO {P}_guided VALUES (?,?)', (slot, step))
            due = self.store.db.execute(f'SELECT wire FROM {P}_guidance_pending '
                                       'WHERE slot=? AND due<=? ORDER BY due,step,line', (slot, now)).fetchall()
            self.store.db.execute(f'DELETE FROM {P}_guidance_pending WHERE slot=? AND due<=?', (slot, now))
        if guided < step:
            self.log(f'    ship guidance queued for steps {guided + 1}..{step}')
        return [wire for (wire,) in due]

    def _reworded(self, power, wire):
        if power == b'Hope':
            import hint_text
            import hope_power as H
            return hint_text.for_power(
                wire, H.NAME, H.PACIFYING_STRIKE.name.encode(), H.RESOLUTE_ASSAULT.name.encode(),
                b'deal 220 base damage to one enemy within 25 units and apply Hope Mark '
                b'for 12 seconds if it survives. Costs 200 Power; cooldown 3 seconds. '
                b'Tap Melee then Hold Melee for a palm/slam combo within 6 units '
                b'(90 / 170 base damage), with no extra Power cost. Mark detonation is unfinished.')
        if power != b'Rage':
            return None
        import json
        import hint_text
        import rage_content
        with open(paths.data('data/rage-public-catalog.json')) as handle:
            described = {a['name']: a['description'] for a in json.load(handle)['abilities']}
        first, second = (rage_content.BY_ID[i].name for i in rage_content.STARTER_IDS[:2])
        text = described.get(first, '').rstrip('.')
        text = (text[:1].lower() + text[1:] + '.').encode() if text else b''
        return hint_text.for_power(wire, b'Rage', first.encode(), second.encode(), text)

    def _power(self):
        record = self.store.character()
        return record.references[1].raw_08 if len(record.references) > 1 else b''

    def _reward(self, step):
        amount = EXIT_XP if step == EXIT_STEP + 1 else STEP_XP[step]
        slot = self.store._slot()
        with self.store.db:
            self.store.db.execute('BEGIN IMMEDIATE')
            cur = self.store.db.execute(f'INSERT OR IGNORE INTO {self.prefix}_reward VALUES (?,?)', (slot, step))
            if cur.rowcount:
                # Claim, XP, level, pools and unlocks must commit together. The
                # old two transactions could claim the reward then lose its XP.
                self.store._credit_tutorial_xp(slot, amount)
        return cur.rowcount == 1
