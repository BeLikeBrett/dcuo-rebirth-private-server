"""Hope: a bare-bones custom power set for the private server (Classic+ concept,
the Blue Lantern idea).

Built entirely from shipped assets (docs/blue-lantern-assets.md):
- creator row: the Light set's ring pose (ATTACKRINGABILITYSELF01) with Saint Walker's
  blue glowing ring instead of the green/red one. Creator test 2026-10-14: the preview
  effect column sets the ring (CC_POWERTYPE_LIGHT_RED gives red); Saint Walker's
  DCFXICOHRO_SNTWALKER_COMBAT01 loads in the creator, DCFXNPCGEN_BLUE_LIGHT_COMBAT01
  does not (the client falls back to the green ring);
- abilities: see ABILITIES (proof of concept: existing casts re-pointed at Saint
  Walker / Blue Lantern effects and animations).
Enabled with DCUO_HOPE_POWER=1 (login server adds the creator row).
"""
import dataclasses
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, '..', 'tools'))
import creation  # noqa: E402

POWER_ID = 7700001                     # outside every shipped power id
# Under the hood a Hope character runs on Rage's power set: the client has no power
# profile for POWER_ID (its tray emptied), so the record and avatar carry this id while
# everything visible says Hope and casts are restyled.
BASE_POWER_ID = 1992462                # Rage
NAME = b'Hope'
DESCRIPTION = (b'Hope prototype<br><br>Strike with blue constructs, mark a foe for 12 seconds, '
               b'and restore your own health.<br>Three abilities unlock at levels 1, 2 and 3.'
               b'<br>Melee follow-up combos extend the first two powers.'
               b'<br>Group healing, shields and Hope Burns Bright are still in development.')
FX_PACKAGE = 'DCFXICOHRO_SNTWALKER_COMBAT01'           # Saint Walker: loads in the creator
PREVIEW_FX = f'{FX_PACKAGE}.SW_GLOWY_RING'.encode()      # blue ring on the hand
SELECT_FX = f'{FX_PACKAGE}.SW_GLOWY_RING'.encode()
PREVIEW_ANIMATION = b'ATTACKRINGABILITYSELF01'          # the Light set's ring pose
REACT_ANIMATION = b'REACTROOTSHAKE01'


def enabled():
    return os.environ.get('DCUO_HOPE_POWER') == '1'


def creator_row(data):
    """A PowerOption for the creator, styled on the Light row of the same creation data."""
    _, powers, _ = creation._powers_span(data)
    light = next(p for p in powers if p.name.raw_08 == b'Light')
    return dataclasses.replace(
        light, power_id=POWER_ID,
        raws_14=(PREVIEW_ANIMATION, PREVIEW_FX, REACT_ANIMATION, SELECT_FX),
        u32_84=125,
        name=dataclasses.replace(light.name, raw_08=NAME),
        description=dataclasses.replace(light.description, raw_08=DESCRIPTION),
        raw_130=PREVIEW_FX, u32_14c=0, u32_150=0xffffffff)


def with_creator_row(data):
    data = creation.add_power(data, creator_row(data))
    return data


# --- abilities ----------------------------------------------------------------------
# the project owner's "Blue Lantern ... DPS / Healer Powerset Design v0.3+" (docs/hope-powerset.md):
# powers 1-3 of the 24, unlocked at levels 1-3 so the ship tutorial teaches all three.
# Costs and cooldowns are the doc's; damage and heal amounts are authored prototype
# values. Three starter buttons; internal combo moves are not separate unlocks.
_SW = FX_PACKAGE
_BL = 'DCFXNPCGEN_BLUE_LIGHT_COMBAT01'
RING_FX = f'{_SW}.SW_GLOWY_RING'.encode()
MARK_SECONDS = 12


@dataclasses.dataclass(frozen=True)
class Power:
    identifier: int
    name: str
    level: int
    cost: int
    cooldown_ms: int
    reach: float
    damage: int
    heal_fraction: float      # of the caster's maximum health
    marks: bool               # Applies Hope Mark
    animation_key: int        # PowerSourceAnimsResponse default category (tools/power_source_anims.py)
    caster_fx: tuple
    target_fx: tuple
    text: str
    effect_seconds: float = 2.0
    effect_delay: float = 0.0
    # Choreographed moves: (seconds after the cast, 'self' or 'target', effect), played as separate
    # one-shot layers on top of the body move, with one lasting aura under the whole chain.
    layers: tuple = ()
    aura: bytes = b''
    beat: float = 0.0         # the next combo input counts from here; earlier taps are ignored
    impact: float = 0.0       # damage lands this long after the cast, together with the hit effects
    area: float = 0.0         # also hits every foe this close to the caster


PACIFYING_STRIKE = Power(
    0xf40001, 'Pacifying Strike', 1, 200, 3000, 25.0, 220, 0, True,
    690963,                                              # ATTACKRINGPROJECTILE01: forward ring cast
    (f'{_SW}.SW_HEAVY_IMPACT'.encode(),), (f'{_SW}.SW_LANTERN_FIELD'.encode(),),
    'Strike one enemy with blue light. Base damage: 220. Range: 25 units. '
    'Applies Hope Mark for 12 seconds if the target survives.<br><br>'
    'Power: 200. Cooldown: 3 seconds. Damage rolls can vary.'
    '<br>Combo: Tap Melee for a radiant palm (90 base damage), then Hold Melee '
    'for a construct slam (170). Follow-ups have 6-unit reach and cost no extra Power.'
    '<br>Prototype: knockdown and mark detonation are unfinished.', effect_delay=0.45)
# Resolute Assault is the showpiece chain (2026-12-23, picked from in-game pictures):
# leaping claws, chain lash, chainsaw, clapping hands, then a leap and slam where the light
# lotus blooms, spikes erupt and a blue shockwave rolls out. Animation lengths: 2.1, 1.27,
# 1.67, about 1 and 1.5 s; the slam lands 0.75 s in.
_OURS = 'DCFXHOPE_COMBAT01'                              # tools/hope_fx.py: Light's constructs in blue
_STORY = 'DCFXENVUNI'
# The aura builds with the chain: the lantern sigil lights up under the hero, turns into a pillar of
# light with rings pulsing outward at the clap, and the finisher lets everything bloom.
SIGIL_FX = f'{_STORY}_DLC9_RAID.BLUE_LANTERN_BUFF_CIRCLE'.encode()
AURA_FX = f'{_SW}.SW_LANTERN_FIELD'.encode()


def _layers(*rows):
    return tuple((delay, who, fx.encode()) for delay, who, fx in rows)


RESOLUTE_ASSAULT = Power(
    0xf40002, 'Resolute Assault', 2, 100, 1500, 6.0, 60, 0, False,
    3165347,                                              # ATTACKDUALWIELDCONSTRUCTLUNGE01
    (f'{_OURS}.HOPE_CLAWS'.encode(),), (),
    'Leap at a foe with claws of blue light and ignite an aura of hope. '
    'Base damage: 60 to one enemy. Range: 6 units.<br><br>'
    'Power: 100. Cooldown: 1.5 seconds. Damage rolls can vary.'
    '<br>Combo: Tap Melee for Chain Lash (35), Tap Melee for Relentless Saw (40), '
    'Tap Melee for Hands of Hope (45), then Hold Melee for Dawn of Hope: leap and slam, '
    '150 base damage to every enemy within 8 units. '
    'Follow-ups cost no extra Power.'
    '<br>Prototype: Hope Burns Bright is unfinished.',
    impact=0.55, effect_seconds=5.0, aura=SIGIL_FX, beat=1.05, layers=_layers(
        (0.0, 'self', f'{_OURS}.HOPE_CLAWS'),
        (0.55, 'self', f'{_OURS}.HOPE_STRIKE_HIGH'),
        (0.55, 'target', f'{_STORY}_DLC9_SPECOPS.SAINT_WALKER_PURGE_IMPACT'),
        (0.55, 'target', f'{_OURS}.HOPE_HIT')))
GUIDING_LIGHT = Power(
    0xf40003, 'Guiding Light', 3, 250, 500, 0.0, 0, 0.3, False,
    899675,                                               # ATTACKRINGABILITYSELF01
    (f'{_BL}.BL_HEAL'.encode(),), (),
    'Restore up to 30% of your maximum health, limited by missing health. '
    'Heals only you.<br><br>Power: 250. Cooldown: 0.5 seconds.'
    '<br>Prototype: ally healing and Afterglow are unfinished.')
POWERS = (PACIFYING_STRIKE, RESOLUTE_ASSAULT, GUIDING_LIGHT)
POWER_BY_ID = {p.identifier: p for p in POWERS}
ABILITY_IDS = tuple(p.identifier for p in POWERS)
STARTER_IDS = (PACIFYING_STRIKE.identifier,)

# These are server-selected follow-ups, never tray slots or independent casts.
RADIANT_PALM = Power(
    0xf40101, 'Radiant Palm', 1, 0, 0, 6., 90, 0, False, 503896,
    (f'{_SW}.SW_IMPACT_HAND'.encode(),), (f'{_SW}.SW_IMPACT_HAND'.encode(),),
    'Pacifying Strike combo: radiant palm, 90 base damage.', effect_delay=0.3)
CONSTRUCT_SLAM = Power(
    0xf40102, 'Construct Slam', 1, 0, 0, 6., 170, 0, False, 1012686,
    (f'{_SW}.SW_HEAVY_IMPACT'.encode(),), (f'{_SW}.SW_HEAVY_IMPACT'.encode(),),
    'Pacifying Strike combo: heavy construct impact, 170 base damage.', effect_delay=0.5)
CHAIN_LASH = Power(
    0xf40201, 'Chain Lash', 2, 0, 0, 7., 35, 0, False, 3374086,      # ATTACKWHIPCONSTRUCTBASIC04
    (f'{_OURS}.HOPE_WHIP_THRASH'.encode(),), (),
    'Resolute Assault combo: whirling chains of light, 35 base damage.',
    impact=0.4, effect_seconds=5.0, aura=SIGIL_FX, beat=0.85, layers=_layers(
        (0.0, 'self', f'{_OURS}.HOPE_WHIP_THRASH'),
        (0.38, 'self', f'{_OURS}.HOPE_STRIKE_LOW'),
        (0.62, 'self', f'{_OURS}.HOPE_STRIKE_LOW'),
        (0.4, 'target', f'{_STORY}_DLC9_SPECOPS.SAINT_WALKER_PURGE_IMPACT'),
        (0.4, 'target', f'{_OURS}.HOPE_HIT')))
RELENTLESS_SAW = Power(
    0xf40202, 'Relentless Saw', 2, 0, 0, 7., 40, 0, False, 3374091,  # ATTACKWHIPCONSTRUCTHEAVY02
    (f'{_OURS}.HOPE_CHAINSAW'.encode(),), (),
    'Resolute Assault combo: a construct chainsaw brought down hard, 40 base damage.',
    impact=0.7, effect_seconds=5.0, aura=SIGIL_FX, beat=1.15, layers=_layers(
        (0.0, 'self', f'{_OURS}.HOPE_CHAINSAW'),
        (0.7, 'target', f'{_SW}.SW_HEAVY_IMPACT'),
        (0.7, 'target', f'{_STORY}_DLC9_SPECOPS.SAINT_WALKER_PURGE_IMPACT')))
HANDS_OF_HOPE = Power(
    0xf40203, 'Hands of Hope', 2, 0, 0, 7., 45, 0, False, 568206,   # ATTACKHEADCLAP01: the hero claps too
    (f'{_OURS}.HOPE_HAND_CLAP'.encode(),), (),
    'Resolute Assault combo: two giant hands clap shut on the foe, 45 base damage.',
    impact=0.56, effect_seconds=5.0, aura=SIGIL_FX, beat=1.05, layers=_layers(
        (0.0, 'self', f'{_OURS}.HOPE_HAND_CLAP'),
        (0.56, 'target', f'{_SW}.SW_HEAVY_IMPACT')))
DAWN_OF_HOPE = Power(
    0xf40204, 'Dawn of Hope', 2, 0, 0, 8., 150, 0, False, 1287010,   # ATTACKRINGAOE01: leap and slam
    (f'{_SW}.SW_SUPERCHARGE'.encode(),), (),
    'Resolute Assault finisher: slam down and let hope bloom, 150 base damage around you.',
    impact=0.75, effect_seconds=2.4, aura=f'{_STORY}_EP49_SOLO.DCFXG_BLUE_LANTERN_LANDING'.encode(), area=8.0, layers=_layers(
        (0.0, 'self', f'{_SW}.SW_SUPERCHARGE'),
        (0.7, 'self', f'{_OURS}.HOPE_SPIKES'),
        (0.7, 'self', f'{_OURS}.HOPE_DAWN'),
        (0.75, 'target', f'{_OURS}.HOPE_HIT')))
COMBO_SEQUENCES = {
    PACIFYING_STRIKE.identifier: (RADIANT_PALM, CONSTRUCT_SLAM),
    RESOLUTE_ASSAULT.identifier: (CHAIN_LASH, RELENTLESS_SAW, HANDS_OF_HOPE, DAWN_OF_HOPE),
}
COMBO_INPUTS = {PACIFYING_STRIKE.identifier: ('tap', 'hold'),
                RESOLUTE_ASSAULT.identifier: ('tap', 'tap', 'tap', 'hold')}


def beat(root, stage):
    """Seconds after the last move before the next combo input counts."""
    return POWER_BY_ID[root].beat if stage == 0 else COMBO_SEQUENCES[root][stage - 1].beat


COMBO_ROOTS = {p.identifier: root for root, moves in COMBO_SEQUENCES.items() for p in moves}
COMBO_POWERS = tuple(p for moves in COMBO_SEQUENCES.values() for p in moves)
PRESENTATION_BY_ID = {p.identifier: p for p in (*POWERS, *COMBO_POWERS)}
ICONS = {PACIFYING_STRIKE.identifier:b'DUIICONS171.UIICONS171#56',
         RESOLUTE_ASSAULT.identifier:b'DUIICONS171.UIICONS171#06',
         GUIDING_LIGHT.identifier:b'DUIICONS171.UIICONS171#19'}
ICONS.update((identifier, ICONS[root]) for identifier, root in COMBO_ROOTS.items())
# Custom PNG masters and a private texture profile replace these three backing
# glyph slots. The profile must be enabled in the private client (tools/hope_icons.py).


def is_hope(store):
    choices = store.choices()
    return choices is not None and choices.get('power') == POWER_ID


def client_power(power):
    """The power id the client is given for a stored power choice."""
    return BASE_POWER_ID if power == POWER_ID else power


def unlocked(level):
    return tuple(p.identifier for p in POWERS if p.level <= level)


def _definition(power):
    import struct
    import rage_content
    base = rage_content.REVENGE      # a cast template the client already plays
    pair = dataclasses.replace(
        base.pair_1b8,
        reference_00=dataclasses.replace(base.pair_1b8.reference_00, raw_08=power.name.encode()),
        reference_58=dataclasses.replace(base.pair_1b8.reference_58, raw_08=power.text.encode()),
        raw_ac=ICONS[power.identifier])
    return dataclasses.replace(
        base, identifier=power.identifier, raw_20=power.caster_fx[0], pair_1b8=pair,
        word_04=power.cost, word_18=power.cooldown_ms, word_60=power.animation_key,
        word_1c=struct.unpack('>I', struct.pack('>f', max(power.reach, 6.0)))[0])


DEFINITIONS = tuple(_definition(p) for p in (*POWERS, *COMBO_POWERS))
BY_ID = {row.identifier: row for row in DEFINITIONS}


def install(index):
    for row in DEFINITIONS:
        index.add(10, row, dependencies=())
    return index


def power_abilities():
    import power_queries as Q
    return Q.PowerAbilities(tuple((p.level, (p.identifier,)) for p in POWERS)).encode()


def learned_notification(identifiers):
    import ability_definitions as A
    import ability_learned as L
    entries = []
    for identifier in identifiers:
        if identifier in BY_ID:
            summary = A.public_summary(BY_ID[identifier])
            entries.append(L.LearnedEntry(raw_08=summary['name'].encode('utf8'),
                                          raw_54=summary['icon'].encode('utf8')))
    return L.AbilityLearned(tuple(entries), BASE_POWER_ID).encode() if entries else None


# --- Hope Mark and the last cast's outcome --------------------------------------------
# Kept in the player database: the game server casts, the interest server draws the
# visuals, and they are separate processes.
TABLES = {'hope_status': '(slot INTEGER NOT NULL, kind TEXT NOT NULL, '
          'actor INTEGER NOT NULL, expires REAL NOT NULL, amount INTEGER NOT NULL, '
          'PRIMARY KEY (slot, kind, actor))'}
_TABLE = 'CREATE TABLE IF NOT EXISTS hope_status ' + TABLES['hope_status']
MARK, LAST = 'mark', 'last'


def _db(store):
    store.db.execute(_TABLE)
    return store.db, store._slot()


def marks(store, now):
    db, slot = _db(store)
    return {a for (a,) in db.execute('SELECT actor FROM hope_status WHERE slot=? AND kind=? AND expires>?',
                                     (slot, MARK, now))}


def apply_mark(store, now, target):
    db, slot = _db(store)
    with db:
        db.execute('INSERT OR REPLACE INTO hope_status VALUES (?,?,?,?,0)', (slot, MARK, target, now + MARK_SECONDS))


def set_last(store, now, healed):
    """Legacy explicit state helper. Actual casts use commit_cast atomically."""
    db, slot = _db(store)
    with db:
        db.execute('INSERT OR REPLACE INTO hope_status VALUES (?,?,0,?,?)', (slot, LAST, now, healed))


def last_heal(store):
    db, slot = _db(store)
    row = db.execute('SELECT amount FROM hope_status WHERE slot=? AND kind=?', (slot, LAST)).fetchone()
    return row[0] if row else 0


def validate_cast(identifier, now):
    if (type(identifier) is not int or identifier not in PRESENTATION_BY_ID
            or isinstance(now,bool) or not isinstance(now,(int,float))
            or not math.isfinite(now) or now < 0):
        raise ValueError('invalid Hope cast state')


def commit_cast(store, slot, identifier, now, changes):
    """Apply heal/marks/outcome under the cast's existing write transaction.

    The power cost, damage, cooldown and visual queue must roll back with these
    writes. Read health here so another process's hit cannot be overwritten by
    the handler's earlier health snapshot. No new damage/healing values.
    """
    if not store.db.in_transaction:
        raise RuntimeError('Hope effects require a cast transaction')
    power = PRESENTATION_BY_ID[identifier]
    vitals = store.vitals()
    healed = (min(vitals.maximum-vitals.current, round(vitals.maximum*power.heal_fraction))
              if vitals.current>0 else 0)
    if healed:
        store.db.execute('INSERT OR REPLACE INTO vitals VALUES (?,?,?)',
                         (slot,vitals.current+healed,vitals.maximum))
    if power.marks:
        for actor,(_,after,_) in changes.items():
            if after>0:
                store.db.execute('INSERT OR REPLACE INTO hope_status VALUES (?,?,?,?,0)',
                                 (slot,MARK,actor,now+MARK_SECONDS))
    store.db.execute('INSERT OR REPLACE INTO hope_status VALUES (?,?,0,?,?)',
                     (slot,LAST,now,healed))
