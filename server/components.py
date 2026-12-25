"""Traced replicated component schemas, with private values hidden in repr.

FUN_141199cf0 reads a raw u8 count and repeated raw u8 property indices.
Only interfaces/properties established by the entity-relevance trace are
supported here. Scalar names intentionally describe wire types, not gameplay
semantics. Three-u32 values retain raw bits without assuming spatial floats.

Collections use property_variant's recovered framing. Their nested payloads
remain opaque; only known operations and runtime type 9 (fixed BEu64) are
accepted. No function logs fields or interpolates values into error messages.
"""
from dataclasses import dataclass, field
import struct
from typing import TypeAlias

import kcodec
from interest import read_split64, split64
from property_variant import Changes, read_changes


class SchemaUnknown(ValueError):
    """A field requires a schema that has not been established."""


@dataclass(frozen=True)
class U8:
    value: int = field(repr=False)


@dataclass(frozen=True)
class I32:
    value: int = field(repr=False)


@dataclass(frozen=True)
class U32:
    bits: int = field(repr=False)


@dataclass(frozen=True)
class SplitU64:
    value: int = field(repr=False)


@dataclass(frozen=True)
class RawString:
    data: bytes = field(repr=False)


@dataclass(frozen=True)
class ThreeU32:
    bits: tuple[int, int, int] = field(repr=False)


@dataclass(frozen=True)
class U16:
    """Raw binary16 bits; preserve NaNs and signed zero without conversion."""
    bits: int = field(repr=False)


@dataclass(frozen=True)
class ThreeU16:
    bits: tuple[int, int, int] = field(repr=False)


@dataclass(frozen=True)
class AbsentObject:
    """The observed fixed-u32 discriminator 0xffffffff, with no object body."""


@dataclass(frozen=True)
class Collection:
    kind: str = field(repr=False)
    changes: Changes = field(repr=False)


Value: TypeAlias = U8 | I32 | U32 | U16 | ThreeU16 | SplitU64 | RawString | ThreeU32 | AbsentObject | Collection


@dataclass(frozen=True)
class Property:
    index: int = field(repr=False)
    value: Value = field(repr=False)


@dataclass(frozen=True)
class Component:
    interface_id: int = field(repr=False)
    properties: tuple[Property, ...] = field(repr=False)

    def encode(self):
        if len(self.properties) > 0xff:
            raise ValueError("component property count out of range")
        result = bytearray([len(self.properties)])
        for prop in self.properties:
            schema = _schema(self.interface_id, prop.index)
            result.append(prop.index)
            result.extend(_encode_value(schema, prop.value))
        return bytes(result)


_SCHEMAS = {
    # Constructor 140bdb700 and registration 140bdc3e0 establish order.
    # Readers 14119eaf0 / 14119a870 use one / three BE binary16 words.
    2: {0: "u8", 1: "u8", 2: "u8", 3: "half", 4: "i32",
        **{i: "u32" for i in range(5, 12)},
        12: "three_half", 13: "three_half", 14: "three_half", 15: "u8",
        16: "i32", 17: "i32", 18: "u32", 19: "split64", 20: "split64",
        21: "three_half", 22: "three_u32"},
    18: {0: "u8", 1: "u8", 2: "i32", 3: "i32", 4: "i32",
         5: "u32", 6: "u32", 7: "u32", 8: "u32", 9: "string",
         10: "vector", 11: "vector"},
    19: {0: "three_u32"},
    33: {0: "vector", 1: "map", 2: "map"},
    78: {0: "split64", 1: "optional"},
}


def _schema(interface_id, index):
    try:
        return _SCHEMAS[interface_id][index]
    except KeyError:
        raise SchemaUnknown("unmapped component interface or property") from None


def _take(data, at, size):
    end = at + size
    if at < 0 or end > len(data):
        raise ValueError("truncated component property")
    return data[at:end], end


def _u16(data, at):
    raw, at = _take(data, at, 2)
    return int.from_bytes(raw, "big"), at


def _typed_item(data, at, *, map_entry=False):
    if map_entry:
        _, at = _take(data, at, 8)  # Fixed BEu64 map key, never exposed.
    runtime_type, at = _u16(data, at)
    if runtime_type != 9:
        raise SchemaUnknown("unmapped collection runtime value type")
    _, at = _take(data, at, 8)  # Type 9: fixed BEu64 (FUN_141187f20).
    return at


def _validate_collection(kind, changes):
    changes.validate_operations(kind)
    known = {1, 2, 3, 4, 5, 6, 7} if kind == "vector" else {1, 3, 4, 5, 6}
    for change in changes.changes:
        op, data = change.change_type, change.payload
        if op not in known:
            raise SchemaUnknown("unmapped collection operation")
        at = 0
        if op == 1:
            count, at = _u16(data, at)
            for _ in range(count):
                at = _typed_item(data, at, map_entry=kind == "map")
        elif kind == "vector" and op in (2, 6):
            if op == 6:
                _, at = _u16(data, at)
            at = _typed_item(data, at)
        elif kind == "map" and op == 3:
            at = _typed_item(data, at, map_entry=True)
        else:
            # Already checked fixed-size operations have no nested value.
            at = len(data)
        if at != len(data):
            raise ValueError("trailing collection operation bytes")


def _read_value(schema, data, at):
    if schema == "half":
        value, at = _u16(data, at)
        return U16(value), at
    if schema == "three_half":
        raw, at = _take(data, at, 6)
        return ThreeU16(struct.unpack(">HHH", raw)), at
    if schema == "u8":
        raw, at = _take(data, at, 1)
        return U8(raw[0]), at
    if schema == "i32":
        value, at = kcodec.read_signed(data, at)
        return I32(value), at
    if schema == "u32":
        raw, at = _take(data, at, 4)
        return U32(int.from_bytes(raw, "big")), at
    if schema == "split64":
        value, at = read_split64(data, at)
        return SplitU64(value), at
    if schema == "string":
        length, at = kcodec.read_unsigned(data, at)
        if length > 0x1000:
            raise ValueError("component string exceeds established bound")
        raw, at = _take(data, at, length)
        return RawString(bytes(raw)), at
    if schema == "three_u32":
        raw, at = _take(data, at, 12)
        return ThreeU32(struct.unpack(">III", raw)), at
    if schema == "optional":
        raw, at = _take(data, at, 4)
        if raw != b"\xff" * 4:
            raise SchemaUnknown("present optional property object is unmapped")
        return AbsentObject(), at
    if schema in ("vector", "map"):
        changes, at = read_changes(data, at, kind=schema)
        _validate_collection(schema, changes)
        return Collection(schema, changes), at
    raise SchemaUnknown("unmapped property wire type")


def _encode_value(schema, value):
    try:
        if schema == "half" and isinstance(value, U16):
            return struct.pack(">H", value.bits)
        if schema == "three_half" and isinstance(value, ThreeU16):
            return struct.pack(">HHH", *value.bits)
        if schema == "u8" and isinstance(value, U8):
            return struct.pack("B", value.value)
        if schema == "i32" and isinstance(value, I32):
            return kcodec.signed(value.value)
        if schema == "u32" and isinstance(value, U32):
            return struct.pack(">I", value.bits)
        if schema == "split64" and isinstance(value, SplitU64):
            return split64(value.value)
        if schema == "string" and isinstance(value, RawString):
            if len(value.data) > 0x1000:
                raise ValueError("component string exceeds established bound")
            return kcodec.unsigned(len(value.data)) + value.data
        if schema == "three_u32" and isinstance(value, ThreeU32):
            return struct.pack(">III", *value.bits)
        if schema == "optional" and isinstance(value, AbsentObject):
            return b"\xff" * 4
        if schema in ("vector", "map") and isinstance(value, Collection):
            if value.kind != schema:
                raise ValueError("collection kind does not match property schema")
            _validate_collection(schema, value.changes)
            return value.changes.encode()
    except struct.error:
        raise ValueError("component scalar out of range or wrong width") from None
    raise ValueError("component value does not match property schema")


def read_component(interface_id, data):
    """Decode a complete supported component; unknown schemas raise distinctly."""
    if interface_id not in _SCHEMAS:
        raise SchemaUnknown("unmapped component interface")
    raw, at = _take(data, 0, 1)
    properties = []
    for _ in range(raw[0]):
        raw, at = _take(data, at, 1)
        index = raw[0]
        value, at = _read_value(_schema(interface_id, index), data, at)
        properties.append(Property(index, value))
    if at != len(data):
        raise ValueError("trailing component bytes")
    return Component(interface_id, tuple(properties))
