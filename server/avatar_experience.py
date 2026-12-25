"""Interface24 experience fields recovered from the retail UI consumer.

140e166a0's ExperienceData branch reads level at +4c, total XP at +6c,
level-floor XP at +74 and next-level XP at +7c. Constructor14109a6f0
uses fixed-u16 property0 and compact-unsigned properties4/5/6.
Level thresholds come from data/level-numbers.json: recorded for levels 1-10,
estimated above that (docs/numbers.md).
"""
import struct
import functools
import json
import kcodec
import paths

INTERFACE = 24
MAX_LEVEL = 30


@functools.cache
def level_numbers():
    """Per-level player numbers (value, confidence and source each); index 0 is level 1."""
    with open(paths.data('data/level-numbers.json')) as handle:
        return json.load(handle)


def threshold(level):
    """Total XP at which `level` begins."""
    if type(level) is not int or not 1 <= level <= MAX_LEVEL + 1:
        raise ValueError('invalid level')
    numbers = level_numbers()
    return (numbers['levels'][level - 1]['xp_total'] if level <= MAX_LEVEL else numbers['xp_after_30'])['value']


def level_for_xp(xp):
    if type(xp) is not int or not 0 <= xp <= 0xffffffff:
        raise ValueError('invalid authored experience')
    level = 1
    while level < MAX_LEVEL and xp >= threshold(level + 1):
        level += 1
    return level


def component(xp):
    level = level_for_xp(xp)
    floor = threshold(level)
    ceiling = max(threshold(level + 1), xp + 1)
    if ceiling > 0xffffffff:
        ceiling = 0xffffffff
    return (bytes((4, 0)) + struct.pack('>H', level)
            + bytes((4,)) + kcodec.unsigned(xp)
            + bytes((5,)) + kcodec.unsigned(floor)
            + bytes((6,)) + kcodec.unsigned(ceiling))
