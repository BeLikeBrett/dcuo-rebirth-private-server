"""Static cache collection11 asset/string maps, serializer1410f1cc0.

Only this collection is decoded. Other collections are not inferred from raw
string offsets. Native map readers1410f1890/1410f14d0/1410f0830 establish the
three nested map levels. Public content identifiers are not player state.
"""
from dataclasses import dataclass, field
import character as W

PAIR = W.T('string', 'string')
MAP = W.M('I', PAIR)
NESTED = W.M('I', MAP)
DEEP = W.M('I', NESTED)


@dataclass(frozen=True)
class EffectDefinition(W.WireModel):
    identifier: int = field(default=0, repr=False)
    label_04: bytes = field(default=b'', repr=False)
    label_20: bytes = field(default=b'', repr=False)
    map_3c: tuple = field(default=(), repr=False)
    map_64: tuple = field(default=(), repr=False)
    map_8c: tuple = field(default=(), repr=False)
    map_b4: tuple = field(default=(), repr=False)
    map_dc: tuple = field(default=(), repr=False)
    map_104: tuple = field(default=(), repr=False)
    map_12c: tuple = field(default=(), repr=False)
    map_154: tuple = field(default=(), repr=False)
    map_17c: tuple = field(default=(), repr=False)
    map_1a4: tuple = field(default=(), repr=False)


W.SCHEMAS[EffectDefinition] = (
    ('identifier', 'I'), ('label_04', 'string'), ('label_20', 'string'),
    ('map_3c', MAP), ('map_64', NESTED), ('map_8c', MAP), ('map_b4', MAP),
    ('map_dc', MAP), ('map_104', MAP), ('map_12c', NESTED),
    ('map_154', DEEP), ('map_17c', NESTED), ('map_1a4', MAP),
)


def read_collection(data, at):
    """Return typed collection and next offset; caller owns message framing."""
    r = W._Reader(data, at)
    result = r.read(W.V(EffectDefinition))
    return result, r.at


def strings(definition):
    def walk(value):
        if isinstance(value, bytes):
            yield value
        elif isinstance(value, tuple):
            for child in value:
                yield from walk(child)
    for name, _ in W.SCHEMAS[EffectDefinition]:
        yield from walk(getattr(definition, name))
