"""Runtime25 item record: 1411fce40 -> 1411f2e00 -> 1411f3f50.

Offset labels intentionally retain unknown semantics. Collection element
types come from the native readers named beside each alias below and are
checked by exact re-encoding of every retail inspect reply (24 items each).
This is a codec, not an inventory or equipment implementation.
"""
from dataclasses import dataclass, field
import struct
import character as W
import avatar_components as A
import components
from property_variant import Change, Changes


@dataclass(frozen=True)
class StarterItem(W.WireModel):
    asset_08: W.AssetReference = field(default=W.AssetReference(), repr=False)
    words_5c: tuple = field(default=(0,) * 6, repr=False)
    coll_74: tuple = field(default=(), repr=False)
    raw_94: bytes = field(default=b'', repr=False)
    coll_b0: tuple = field(default=(), repr=False)
    coll_d8: tuple = field(default=(), repr=False)
    coll_100: tuple = field(default=(), repr=False)
    coll_128: tuple = field(default=(), repr=False)
    coll_150: tuple = field(default=(), repr=False)
    coll_178: tuple = field(default=(), repr=False)
    coll_1a0: tuple = field(default=(), repr=False)
    coll_1c8: tuple = field(default=(), repr=False)
    asset_1f0: W.AssetReference = field(default=W.AssetReference(), repr=False)
    asset_244: W.AssetReference = field(default=W.AssetReference(), repr=False)
    fields_298: tuple = field(default=(0,) * 11, repr=False)
    assets_2c8: tuple = field(default=(), repr=False)
    raw_2f0: bytes = field(default=b'', repr=False)
    coll_30c: tuple = field(default=(), repr=False)
    coll_334: tuple = field(default=(), repr=False)
    coll_35c: tuple = field(default=(), repr=False)
    asset_384: W.AssetReference = field(default=W.AssetReference(), repr=False)
    asset_3d8: W.AssetReference = field(default=W.AssetReference(), repr=False)
    asset_42c: W.AssetReference = field(default=W.AssetReference(), repr=False)
    # flags at +4bb precede +4ba. Last word is relative-time wire bits;
    # no clock conversion is performed. Zero-time sentinel is 0x80000000.
    fields_480: tuple = field(default=(0,) * 24 + (0x80000000,), repr=False)


_A = W.AssetReference
_VA = W.V(_A)                                    # 140a3bbd0
_MQ = W.M('signed', 'Q')                         # 141200fb0 / 141208800
_ASSETS = W.M('I', W.T('B', _A, _VA))            # 141206b60
_SUB74 = W.V(W.T('signed', 'signed', 'I', _A, _A, _VA, _ASSETS, _MQ, _MQ,   # 141207150
                 'I', 'I', 'I', 'I', 'I', 'I', W.V('I'), 'I', 'I'))
_SUBB0 = W.V(W.T('I', 'I', 'I', _A, 'string'))   # 141207b80
_SUBD8 = W.M('I', _VA)                           # 140a3c020
_SUB100 = W.M('I', W.M('I', W.T(W.V('signed'), _VA, _VA, _VA, _VA)))   # 1412080e0 / 141212fa0
_SUB128 = W.M('signed', 'I')                     # 1412084a0
W.SCHEMAS[StarterItem] = (
    ('asset_08', W.AssetReference), ('words_5c', W.T(*('I',) * 6)),
    ('coll_74', _SUB74), ('raw_94', 'string'),
    ('coll_b0', _SUBB0), ('coll_d8', _SUBD8), ('coll_100', _SUB100), ('coll_128', _SUB128),
    *((f'coll_{i:x}', _MQ) for i in (0x150, 0x178, 0x1a0, 0x1c8)),
    ('asset_1f0', W.AssetReference), ('asset_244', W.AssetReference),
    ('fields_298', W.T(*('I',) * 6, 'signed', 'B', 'B', 'B', 'Q')),
    ('assets_2c8', _ASSETS),
    ('raw_2f0', 'string'),
    *((f'coll_{i:x}', _MQ) for i in (0x30c, 0x334, 0x35c)),
    *((f'asset_{i:x}', W.AssetReference) for i in (0x384, 0x3d8, 0x42c)),
    ('fields_480', W.T('Q', *('I',) * 8, 'signed', 'signed', 'H', *('B',) * 12, 'I')),
)


def read_items(body):
    reader = W._Reader(body, 0)
    count = reader.read('H')
    items = []
    for _ in range(count):
        if reader.read('H') != 25:
            raise ValueError('unsupported inventory runtime type')
        items.append(reader.read(StarterItem))
    if reader.at != len(body):
        raise ValueError('trailing inventory item bytes')
    return tuple(items)


def item_vector(items):
    if len(items) > 0xffff:
        raise ValueError('too many inventory items')
    return struct.pack('>H', len(items)) + b''.join(b'\x00\x19' + item.encode() for item in items)


# Slot index -> slot type, identical in properties 17 and 18 of the retail
# component (live-tutorial-20261010c main peer). It is structural, not
# character data. The Inventory screen (140ea8db0, crash at 140eae36f) walks
# all 42 entries of property 17 and dereferences a null table without it.
SLOT_TYPES = (0, 11, 6, 5, 3, 7, 4, 9, 15, 1, 2, 8, 12, 12, 10, 14, 15, 13, 16, 16, 16,
              16, 18, 18, 19, 19, 19, 19, 20, 20, 18, 21, 21, 21, 18, 18, 18, 22, 22, 22, 22, 22)
# Retail sizes of the fixed slot arrays whose entries were all null objects.
NULL_SLOT_COUNTS = {9: 12, 10: 10, 11: 20, 15: 9}
SEQUENCES = {9: 24, 10: 10, 11: 20, 15: 18, 17: 84, 18: 84}   # as retail sent them
RESET_ONLY = (7, 8, 13, 19)   # retail sent a bare reset for these collections


def _vector(index, body, sequence, kind='vector'):
    return components.Property(index, A.OpaqueChanges(kind, Changes(sequence, (Change(1, body),))))


def slot_type_vector():
    return struct.pack('>H', len(SLOT_TYPES)) + b''.join(struct.pack('>HH', 4, value) for value in SLOT_TYPES)


def null_slots(count):
    return struct.pack('>H', count) + b'\x00\x00' * count


def component(items):
    """Items in property 16 plus the fixed slot structure the client UI needs.

    Properties 12 (bag contents) and 14 are not authored: their retail bodies
    are personal inventory and no empty form has been established.
    """
    properties = {16: _vector(16, item_vector(items), 0),
                  17: _vector(17, slot_type_vector(), SEQUENCES[17]),
                  18: _vector(18, slot_type_vector(), SEQUENCES[18])}
    for index, count in NULL_SLOT_COUNTS.items():
        properties[index] = _vector(index, null_slots(count), SEQUENCES[index])
    for index in RESET_ONLY:
        properties[index] = components.Property(index, A.OpaqueChanges(
            'map' if index == 19 else 'vector', Changes(0, (Change(5, b''),))))
    return A.AvatarComponent(22, tuple(properties[i] for i in sorted(properties))).encode()
