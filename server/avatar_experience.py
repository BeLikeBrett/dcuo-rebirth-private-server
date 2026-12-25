"""Interface24 experience fields recovered from the retail UI consumer.

140e166a0's ExperienceData branch reads level at +4c, total XP at +6c,
level-floor XP at +74 and next-level XP at +7c. Constructor14109a6f0
uses fixed-u16 property0 and compact-unsigned properties4/5/6.
Level thresholds are retail for levels 2-4 (500, 1833, 4000 total XP,
live-fulltutorial-20261013a: floor/next fields at each level-up). Those three
points fit threshold(L) = floor(500(L-1) + 2500(L-1)(L-2)/6) exactly, i.e. each
level costs 833.33 more than the last; levels 5-30 use that formula as an
extrapolation and are NOT yet observed.
"""
import struct
import kcodec

INTERFACE = 24
MAX_LEVEL = 30
OBSERVED_THRESHOLDS = {1: 0, 2: 500, 3: 1833, 4: 4000}


def threshold(level):
    """Total XP at which `level` begins."""
    if type(level) is not int or not 1 <= level <= MAX_LEVEL + 1:
        raise ValueError('invalid level')
    n = level - 1
    return (500 * n * 6 + 2500 * n * (n - 1)) // 6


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
