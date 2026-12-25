"""CombatReports (interest nested command 10030009) for locally applied hits.

The client shows floating damage numbers, crits and combat-log lines from these;
health updates alone change the bar silently. Field map (retail, 2026-10-14;
docs/current-goal.md "combat report field map"):
- i32x2_9c: the target key (instance, id). data i32x2_00: the source key.
- i32_a4: the signed health change (damage is negative). u8_a9: 1 damage, 4 heal.
- data i32_a0: hit result (5 hit, 6 critical; the fire power's reports carry 7).
- data u32_74: the ability id. data u32x3_80: a position.
- i32_160: the physics frame (30 per second).
Everything else is kept from a recorded report of the same kind
(captures/data/combat-templates.json, from live-shipexit-20261013b).
"""
import dataclasses
import json
import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, '..', 'tools'))
import paths  # noqa: E402
import ability  # noqa: E402

TEMPLATES = paths.data('captures/data/combat-templates.json')
CRITICAL = 6
_templates = None


def templates():
    global _templates
    if _templates is None:
        with open(TEMPLATES) as f:
            raw = json.load(f)
        _templates = {name: ability.read_message(bytes.fromhex(t['wire']), 0)[0] for name, t in raw.items()}
    return _templates


def _pair(key):
    hi, lo = key >> 32, key & 0xffffffff
    return (hi - (1 << 32) if hi >= 1 << 31 else hi, lo - (1 << 32) if lo >= 1 << 31 else lo)


def report(kind, source, target, damage, result, frame, position, ability_id=None):
    """Encoded CombatReport: `kind` names a template (player_melee, player_power, npc_sentry)."""
    t = templates()[kind]
    data = t.data_b0
    if result == CRITICAL or kind != 'player_power':
        hit = result
    else:
        hit = data.i32_a0                       # the power template's own normal result (7)
    data = dataclasses.replace(
        data, i32x2_00=_pair(source), i32_a0=hit,
        u32x3_80=tuple(struct.unpack('>3I', struct.pack('>3f', *position))),
        u32_74=data.u32_74 if ability_id in (None, 0) else ability_id & 0xffffffff)
    return dataclasses.replace(t, i32x2_9c=_pair(target), i32_a4=-int(damage), u8_a9=1,
                               data_b0=data, i32_160=int(frame)).encode()


def report_from(wire, source, target, damage, result, frame, position):
    """A recorded CombatReport (hex) re-keyed and re-valued, keeping its ability and effects."""
    t, _ = ability.read_message(bytes.fromhex(wire), 0)
    data = dataclasses.replace(t.data_b0, i32x2_00=_pair(source), i32_a0=result,
                               u32x3_80=tuple(struct.unpack('>3I', struct.pack('>3f', *position))))
    return dataclasses.replace(t, i32x2_9c=_pair(target), i32_a4=-int(damage), u8_a9=1,
                               data_b0=data, i32_160=int(frame)).encode()


def with_applied_damage(wire, damage):
    """Keep an NPC attack's metadata but report only its committed health loss."""
    if type(damage) is not int or not 0 <= damage <= 1000000:
        raise ValueError('invalid applied combat damage')
    report, at = ability.read_message(wire, 0)
    if not isinstance(report, ability.CombatReport) or at != len(wire):
        raise ValueError('expected one combat report')
    return dataclasses.replace(report, i32_a4=-damage).encode()


NPC_ATTACKS = paths.data('captures/data/npc-attacks.json')
_attacks = None


def npc_attack(maximum, source, target, frame, position, rng):
    """(activation wire or None, report wire, damage) for an NPC type's recorded attack, or None.

    The attack is drawn by how often that enemy type used it on retail's player and
    the damage from what that attack did to him (tools/npc_attacks.py).
    """
    global _attacks
    if _attacks is None:
        try:
            with open(NPC_ATTACKS) as f:
                _attacks = json.load(f)
        except OSError:
            _attacks = {}
    rows = _attacks.get(str(maximum))
    if not rows:
        return None
    row = rng.choices(rows, weights=[len(r['damage']) for r in rows])[0]
    damage = rng.choice(row['damage'])
    activation = None
    if row['activation']:
        import cast_reply
        c, _ = cast_reply.read_message(bytes.fromhex(row['activation']), 0)
        a = c.activation
        a = dataclasses.replace(a, split64_00=_pair(source),
                                split64_0c=a.split64_0c if a.split64_0c == (-1, -1) else _pair(target))
        activation = dataclasses.replace(c, activation=a).encode()
    return activation, report_from(row['report'], source, target, damage, 5, frame, position), damage
