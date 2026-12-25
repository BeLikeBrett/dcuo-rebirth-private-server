"""Server-authored level and health fields recovered from retail UI consumers.

Interface46/property20 is fixed BEu16 level. Interface8/properties3 and4 are
fixed BE64 current/max health, interpreted as signed native longlong. These
builders emit only the owned fields, leaving other properties at client defaults.
They do not import, retain or require recorded avatar state.
"""
from dataclasses import dataclass, field
import struct

LEVEL_INTERFACE, LEVEL_PROPERTY = 46, 20
HEALTH_INTERFACE, HEALTH_CURRENT_PROPERTY, HEALTH_MAX_PROPERTY = 8, 3, 4
POWER_CURRENT_PROPERTY, POWER_MAX_PROPERTY = 5, 6


@dataclass(frozen=True)
class Level:
    value: int = field(repr=False)

    def encode(self):
        if not isinstance(self.value, int) or not 1 <= self.value <= 0xffff:
            raise ValueError('avatar level out of range')
        return bytes((1, LEVEL_PROPERTY)) + struct.pack('>H', self.value)


@dataclass(frozen=True)
class Health:
    current: int = field(repr=False)
    maximum: int = field(repr=False)

    def encode(self):
        if (not isinstance(self.current, int) or not isinstance(self.maximum, int)
                or not 0 <= self.current <= self.maximum <= 0x7fffffffffffffff
                or self.maximum == 0):
            raise ValueError('avatar health out of range')
        return (bytes((2, HEALTH_CURRENT_PROPERTY)) + struct.pack('>q', self.current)
                + bytes((HEALTH_MAX_PROPERTY,)) + struct.pack('>q', self.maximum))




@dataclass(frozen=True)
class Power:
    current: int = field(repr=False)
    maximum: int = field(repr=False)

    def encode(self):
        if (not isinstance(self.current, int) or not isinstance(self.maximum, int)
                or not 0 <= self.current <= self.maximum <= 0x7fffffffffffffff
                or self.maximum == 0):
            raise ValueError('avatar power out of range')
        return (bytes((2, POWER_CURRENT_PROPERTY)) + struct.pack('>q', self.current)
                + bytes((POWER_MAX_PROPERTY,)) + struct.pack('>q', self.maximum))


def level_component(level):
    """Build interface46 payload containing only its level property."""
    return Level(level).encode()


def health_component(current, maximum):
    """Build interface8 payload containing only current and maximum health."""
    return Health(current, maximum).encode()


def power_component(current, maximum):
    """Build interface8 payload containing only current and maximum power."""
    return Power(current, maximum).encode()


def bootstrap_components(level, current_health, max_health):
    """Return owned component payloads ready for an AS relevance bootstrap."""
    return {LEVEL_INTERFACE: level_component(level),
            HEALTH_INTERFACE: health_component(current_health, max_health)}


def read_level_component(data):
    """Read an authored level-only payload, not an arbitrary interface46 blob."""
    if len(data) != 4 or data[:2] != bytes((1, LEVEL_PROPERTY)):
        raise ValueError('unexpected level component shape')
    result = Level(int.from_bytes(data[2:4], 'big'))
    result.encode()
    return result


def read_health_component(data):
    """Read an authored two-field payload, accepting either property order."""
    if len(data) != 19 or data[0] != 2:
        raise ValueError('unexpected health component shape')
    properties = {}
    for at in (1, 10):
        index = data[at]
        if index not in (HEALTH_CURRENT_PROPERTY, HEALTH_MAX_PROPERTY) or index in properties:
            raise ValueError('unexpected health property')
        properties[index] = struct.unpack_from('>q', data, at + 1)[0]
    result = Health(properties[HEALTH_CURRENT_PROPERTY], properties[HEALTH_MAX_PROPERTY])
    result.encode()
    return result


def read_power_component(data):
    if len(data) != 19 or data[0] != 2:
        raise ValueError('unexpected power component shape')
    properties = {}
    for at in (1, 10):
        index = data[at]
        if index not in (POWER_CURRENT_PROPERTY, POWER_MAX_PROPERTY) or index in properties:
            raise ValueError('unexpected power property')
        properties[index] = struct.unpack_from('>q', data, at + 1)[0]
    result = Power(properties[POWER_CURRENT_PROPERTY], properties[POWER_MAX_PROPERTY])
    result.encode()
    return result
