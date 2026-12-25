"""Interface32 full framing; gameplay meanings are deliberately unassigned.

Constructor14109c130: bytes0/1, compact fields2/3, object4, vectors5/6.
Object runtime reader1411fb4c0; record vector1412006d0.
"""
from dataclasses import dataclass, field
import character as W
import avatar_components as A
from property_variant import read_changes


@dataclass(frozen=True)
class ListRecord(W.WireModel):
    word_08: int = field(default=0, repr=False)
    reference_0c: W.AssetReference = field(default=W.AssetReference(), repr=False)
    flags_60: tuple = field(default=(0, 0, 0), repr=False)
    word_64: int = field(default=0, repr=False)


@dataclass(frozen=True)
class Lists(W.WireModel):
    lists_00: tuple = field(default=(), repr=False)
    records_20: tuple = field(default=(), repr=False)
    set_40: tuple = field(default=(), repr=False)
    raw_68: bytes = field(default=b'', repr=False)


W.SCHEMAS.update({
    ListRecord: (('word_08', 'I'), ('reference_0c', W.AssetReference),
                 ('flags_60', W.T('B', 'B', 'B')), ('word_64', 'I')),
    Lists: (('lists_00', W.V(W.V('I'))), ('records_20', W.V(ListRecord)),
            ('set_40', W.V('I')), ('raw_68', 'string')),
})
SCHEMA = {0: 'B', 1: 'B', 2: 'signed', 3: 'unsigned', 4: Lists}


@dataclass(frozen=True)
class LoadoutComponent:
    properties: tuple = field(repr=False)

    def encode(self):
        if len(self.properties) > 255:
            raise ValueError('too many loadout properties')
        return bytes((len(self.properties),)) + b''.join(bytes((i,)) +
            (v.changes.encode() if i in (5, 6) else W._write(SCHEMA[i], v))
            for i, v in self.properties)


def decode(data):
    r = W._Reader(data, 0)
    count = r.read('B')
    props = []
    for _ in range(count):
        index = r.read('B')
        if index in (5, 6):
            changes, r.at = read_changes(data, r.at, kind='vector')
            value = A.OpaqueChanges('vector', changes)
        elif index in SCHEMA:
            value = r.read(SCHEMA[index])
        else:
            raise ValueError('unmapped loadout property')
        props.append((index, value))
    if r.at != len(data):
        raise ValueError('trailing loadout bytes')
    return LoadoutComponent(tuple(props))


def subset(data, indices):
    if not set(indices) <= set(range(7)):
        raise ValueError('unsupported loadout property')
    return LoadoutComponent(tuple((i, v) for i, v in decode(data).properties if i in indices)).encode()
