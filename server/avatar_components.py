"""Corpus-verified avatar interfaces 5, 8, 11 and 15.

Constructors 141092270/141096ba0 establish property types; registration
141094610 and constructor registration preserve ascending offsets. Collection
operation envelopes are recovered, but their nested runtime values remain
opaque. This module intentionally assigns no gameplay meaning to indices.
All model representations suppress state, including opaque collections.
"""
from dataclasses import dataclass, field
import struct
import components as c
import kcodec
from property_variant import Changes, read_changes


@dataclass(frozen=True)
class CompactU32:
    value: int = field(repr=False)


@dataclass(frozen=True)
class FixedU64:
    value: int = field(repr=False)


@dataclass(frozen=True)
class OpaqueChanges:
    kind: str = field(repr=False)
    changes: Changes = field(repr=False)


SCHEMAS = {
    5: {**{i: 'u8' for i in (0, 1, 2, 3, 4, 60, 61)},
        **{i: 'i32' for i in (5, 6, 62, 63)}, 7: 'compact_u32',
        **{i: 'u32' for i in (*range(8, 24), 64, 65, 66)},
        **{i: 'string' for i in (*range(24, 51), 67)},
        **{i: 'vector' for i in range(51, 56)},
        **{i: 'map' for i in range(56, 60)}},
    # Constructor 141095b60: the last ten fields of interface 5 on their own.
    6: {0: 'u32', 1: 'string', 2: 'u8', 3: 'u8', 4: 'i32', 5: 'i32', 6: 'u32', 7: 'u32', 8: 'u32', 9: 'string'},
    8: {0: 'i32', 1: 'i32', 2: 'i32',
        **{i: 'fixed_u64' for i in range(3, 7)}},
    11: {**{i: 'raw_u16' for i in range(9)}, 9: 'vector',
         10: 'map', 11: 'map', 12: 'map'},
    # Constructor 14109a6f0; exact decode/re-encode of all 8 EU bootstraps.
    24: {0: 'raw_u16', 1: 'raw_u16', 2: 'i32', 3: 'i32',
         4: 'compact_u32', 5: 'compact_u32', 6: 'compact_u32',
         7: 'vector', 8: 'map', 9: 'map'},
    15: {**{i: 'u8' for i in range(13)},
         **{i: 'i32' for i in range(13, 26)},
         26: 'u32', 27: 'u32', 28: 'vector', 29: 'map', 30: 'map'},
}


def _schema(interface_id, index):
    try:
        return SCHEMAS[interface_id][index]
    except KeyError:
        raise c.SchemaUnknown('unmapped avatar component property') from None


def _encode(schema, value):
    if schema == 'compact_u32':
        if not isinstance(value, CompactU32) or not 0 <= value.value <= 0xffffffff:
            raise ValueError('invalid compact unsigned avatar field')
        return kcodec.unsigned(value.value)
    if schema == 'fixed_u64':
        if not isinstance(value, FixedU64) or not 0 <= value.value <= 0xffffffffffffffff:
            raise ValueError('invalid fixed unsigned avatar field')
        return struct.pack('>Q', value.value)
    if schema in ('vector', 'map'):
        if not isinstance(value, OpaqueChanges) or value.kind != schema:
            raise ValueError('invalid avatar collection kind')
        value.changes.validate_operations(schema)
        return value.changes.encode()
    return c._encode_value('half' if schema == 'raw_u16' else schema, value)


@dataclass(frozen=True)
class AvatarComponent:
    interface_id: int = field(repr=False)
    properties: tuple[c.Property, ...] = field(repr=False)

    def encode(self):
        if len(self.properties) > 255:
            raise ValueError('avatar component property count out of range')
        return bytes([len(self.properties)]) + b''.join(
            bytes([p.index]) + _encode(_schema(self.interface_id, p.index), p.value)
            for p in self.properties)

    def replace(self, replacements):
        """Replace existing indexed fields, retaining ordering and other values."""
        missing = set(replacements) - {p.index for p in self.properties}
        if missing:
            raise ValueError('replacement avatar property missing')
        result = AvatarComponent(self.interface_id, tuple(
            c.Property(p.index, replacements.get(p.index, p.value))
            for p in self.properties))
        result.encode()
        return result


def decode(interface_id, data):
    if interface_id not in SCHEMAS:
        raise c.SchemaUnknown('unmapped avatar component interface')
    if not data:
        raise ValueError('missing avatar property count')
    at, props = 1, []
    for _ in range(data[0]):
        if at >= len(data):
            raise ValueError('missing avatar property index')
        index = data[at]
        at += 1
        schema = _schema(interface_id, index)
        if schema == 'compact_u32':
            n, at = kcodec.read_unsigned(data, at)
            value = CompactU32(n)
        elif schema == 'fixed_u64':
            raw, at = c._take(data, at, 8)
            value = FixedU64(int.from_bytes(raw, 'big'))
        elif schema in ('vector', 'map'):
            changes, at = read_changes(data, at, kind=schema)
            value = OpaqueChanges(schema, changes)
        else:
            value, at = c._read_value('half' if schema == 'raw_u16' else schema, data, at)
        props.append(c.Property(index, value))
    if at != len(data):
        raise ValueError('trailing avatar component bytes')
    return AvatarComponent(interface_id, tuple(props))


@dataclass(frozen=True)
class AppearanceValue:
    """Runtime type34, reader1411fb730 ->140b868e0. Offset-named fields.

    The string selects a public appearance asset; these records describe
    rendering and do not establish possession of an inventory item instance.
    """
    u32_0: int = field(repr=False)
    vectors_10_20_30: tuple[tuple[int, int, int], ...] = field(repr=False)
    i32_40: int = field(repr=False)
    asset_44: bytes = field(repr=False)
    bytes_60_61_62_63: tuple[int, int, int, int] = field(repr=False)
    u32_64: int = field(repr=False)
    i32_68: int = field(repr=False)

    def encode(self):
        if len(self.vectors_10_20_30) != 3:
            raise ValueError('appearance vector count invalid')
        try:
            return (struct.pack('>I', self.u32_0)
                    + b''.join(struct.pack('>III', *v) for v in self.vectors_10_20_30)
                    + kcodec.signed(self.i32_40)
                    + c._encode_value('string', c.RawString(self.asset_44))
                    + struct.pack('>BBBBI', *self.bytes_60_61_62_63, self.u32_64)
                    + kcodec.signed(self.i32_68))
        except (struct.error, TypeError, OverflowError):
            raise ValueError('appearance field width invalid') from None


def read_appearance(data, at=0):
    raw, at = c._take(data, at, 40)
    scalars = struct.unpack('>10I', raw)
    signed1, at = kcodec.read_signed(data, at)
    asset, at = c._read_value('string', data, at)
    raw, at = c._take(data, at, 8)
    b1, b2, b3, b4, scalar = struct.unpack('>BBBBI', raw)
    signed2, at = kcodec.read_signed(data, at)
    return AppearanceValue(scalars[0], tuple(tuple(scalars[i:i+3]) for i in (1,4,7)),
                           signed1, asset.data, (b1,b2,b3,b4), scalar, signed2), at


def decode_appearance_replacement(payload):
    """Decode map operation1's body: count, BEu64 slot, type34, appearance."""
    raw, at = c._take(payload, 0, 2)
    result = []
    for _ in range(int.from_bytes(raw, 'big')):
        raw, at = c._take(payload, at, 10)
        key, type_id = struct.unpack('>QH', raw)
        if type_id != 34:
            raise c.SchemaUnknown('unmapped appearance runtime type')
        value, at = read_appearance(payload, at)
        result.append((key, value))
    if at != len(payload):
        raise ValueError('trailing appearance replacement bytes')
    return tuple(result)


def appearance_replacement(entries):
    """Build an authored replacement map without recording-derived bytes."""
    if len(entries) > 65535:
        raise ValueError('appearance replacement count out of range')
    try:
        payload = struct.pack('>H', len(entries)) + b''.join(
            struct.pack('>QH', key, 34) + value.encode() for key, value in entries)
    except (struct.error, TypeError, OverflowError):
        raise ValueError('appearance replacement entry invalid') from None
    from property_variant import Change
    return OpaqueChanges('map', Changes(0, (Change(1, payload),)))


def default_appearance(asset=b''):
    """Author a type34 record from retail constructor140b9def0 defaults.

    Asset-path resolution with definition-ID sentinel -1 remains a live-client
    compatibility question. This supplies syntax and constructor state only.
    """
    return AppearanceValue(0xffffffff, ((0, 0, 0),) * 3,
                           -1, asset, (0, 0, 0, 1), 0, -1)
