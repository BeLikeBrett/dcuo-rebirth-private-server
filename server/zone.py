"""Neutral Warp/BeginZone/Zone schemas recovered from the retail client.

Serializers: 140b54d90, 140d27a90, 140d61c70. Nested helpers:
1411c3bc0 (transform), 1411ba3e0/141202eb0 (conditional/string map),
140d61860 (scalar map), 1411c3b30/140d2f010 (final structure/vector map).
Field names describe object offsets or wire types, not gameplay semantics.
Strings retain raw bytes; vectors retain raw u32 bits. All state is excluded
from repr and errors. These builders do not choose destinations or spawn state.
"""
from dataclasses import dataclass, field
import struct

import kcodec
from interest import read_split64, split64

WARP = bytes.fromhex("100e00f8")
BEGIN = bytes.fromhex("100e0081")
ZONE = bytes.fromhex("100e0082")
STRING_LIMIT = 0x1000
MAP_LIMIT = 0x100000
STRING_MAP_LIMIT = 0x100


class SchemaUnknown(ValueError):
    """An unsupported zoning command."""


@dataclass(frozen=True)
class Transform:
    u8_0: int = field(repr=False)
    u32x3_10: tuple[int, int, int] = field(repr=False)
    u32x3_20: tuple[int, int, int] = field(repr=False)

    def encode(self):
        return (_pack(">B", self.u8_0) + _pack(">III", *self.u32x3_10)
                + _pack(">III", *self.u32x3_20))


@dataclass(frozen=True)
class StringMapEntry:
    key: bytes = field(repr=False)
    str_34: bytes = field(repr=False)
    u8_5d: int = field(repr=False)
    u32_50: int = field(repr=False)
    i32_54: int = field(repr=False)
    i32_58: int = field(repr=False)
    u8_5c: int = field(repr=False)

    def encode(self):
        return (_string(self.key) + _string(self.str_34)
                + _pack(">BI", self.u8_5d, self.u32_50)
                + kcodec.signed(self.i32_54) + kcodec.signed(self.i32_58)
                + _pack(">B", self.u8_5c))


@dataclass(frozen=True)
class ConditionalTail:
    u64_24: int = field(repr=False)
    map_2c: tuple[StringMapEntry, ...] = field(repr=False)

    def encode(self):
        return (_pack(">Q", self.u64_24)
                + _map(self.map_2c, STRING_MAP_LIMIT, lambda x: x.key))


@dataclass(frozen=True)
class Conditional:
    u8_0: int = field(repr=False)
    u8_1: int = field(repr=False)
    i32_4: int = field(repr=False)
    str_8: bytes = field(repr=False)
    presence_u8: int = field(repr=False)
    tail: ConditionalTail | None = field(default=None, repr=False)

    def encode(self):
        if bool(self.presence_u8) != (self.tail is not None):
            raise ValueError("inconsistent zoning optional tail")
        return (_pack(">BB", self.u8_0, self.u8_1)
                + kcodec.signed(self.i32_4) + _string(self.str_8)
                + _pack(">B", self.presence_u8)
                + (self.tail.encode() if self.tail is not None else b""))


@dataclass(frozen=True)
class ScalarMapEntry:
    key: int = field(repr=False)
    i32_14: int = field(repr=False)
    u8_18: int = field(repr=False)
    u8_19: int = field(repr=False)

    def encode(self):
        return (_pack(">I", self.key) + kcodec.signed(self.i32_14)
                + _pack(">BB", self.u8_18, self.u8_19))


@dataclass(frozen=True)
class VectorMapEntry:
    key: int = field(repr=False)
    u32x3_20: tuple[int, int, int] = field(repr=False)

    def encode(self):
        return _pack(">I", self.key) + _pack(">III", *self.u32x3_20)


@dataclass(frozen=True)
class Structure180:
    u64_0: int = field(repr=False)
    map_8: tuple[VectorMapEntry, ...] = field(repr=False)
    str_30: bytes = field(repr=False)
    u32_4c: int = field(repr=False)

    def encode(self):
        return (_pack(">Q", self.u64_0)
                + _map(self.map_8, MAP_LIMIT, lambda x: x.key)
                + _string(self.str_30) + _pack(">I", self.u32_4c))


@dataclass(frozen=True)
class Warp:
    u32_9c: int = field(repr=False)
    u64_a0: int = field(repr=False)

    def encode(self):
        return WARP + _pack(">IQ", self.u32_9c, self.u64_a0)


@dataclass(frozen=True)
class BeginZone:
    str_9c: bytes = field(repr=False)
    str_b8: bytes = field(repr=False)
    transform_e0: Transform = field(repr=False)
    str_110: bytes = field(repr=False)
    str_12c: bytes = field(repr=False)
    conditional_148: Conditional = field(repr=False)
    str_19c: bytes = field(repr=False)
    u32_1b8: int = field(repr=False)
    u8_1bc: int = field(repr=False)

    def encode(self):
        return (BEGIN + _string(self.str_9c) + _string(self.str_b8)
                + self.transform_e0.encode() + _string(self.str_110)
                + _string(self.str_12c) + self.conditional_148.encode()
                + _string(self.str_19c) + _pack(">IB", self.u32_1b8, self.u8_1bc))


@dataclass(frozen=True)
class Zone:
    u16_9c: int = field(repr=False)
    str_a0: bytes = field(repr=False)
    u32x3_f0: tuple[int, int, int] = field(repr=False)
    u32x3_e0: tuple[int, int, int] = field(repr=False)
    str_bc: bytes = field(repr=False)
    transform_100: Transform = field(repr=False)
    split64_130: int = field(repr=False)
    u32_138: int = field(repr=False)
    u32_13c: int = field(repr=False)
    i32_140: int = field(repr=False)
    u16_144: int = field(repr=False)
    u8_146: int = field(repr=False)
    u8_147: int = field(repr=False)
    map_148: tuple[ScalarMapEntry, ...] = field(repr=False)
    u64_170: int = field(repr=False)
    u32_178: int = field(repr=False)
    i32_17c: int = field(repr=False)
    structure_180: Structure180 = field(repr=False)
    u32_1d0: int = field(repr=False)

    def encode(self):
        return (ZONE + _pack(">H", self.u16_9c) + _string(self.str_a0)
                + _pack(">III", *self.u32x3_f0) + _pack(">III", *self.u32x3_e0)
                + _string(self.str_bc) + self.transform_100.encode()
                + split64(self.split64_130) + _pack(">II", self.u32_138, self.u32_13c)
                + kcodec.signed(self.i32_140)
                + _pack(">HBB", self.u16_144, self.u8_146, self.u8_147)
                + _map(self.map_148, MAP_LIMIT, lambda x: x.key)
                + _pack(">QI", self.u64_170, self.u32_178)
                + kcodec.signed(self.i32_17c) + self.structure_180.encode()
                + _pack(">I", self.u32_1d0))


def _pack(fmt, *values):
    try:
        return struct.pack(fmt, *values)
    except (struct.error, TypeError, OverflowError):
        raise ValueError("zoning field out of range or wrong width") from None


def _string(data):
    if not isinstance(data, bytes) or len(data) > STRING_LIMIT:
        raise ValueError("zoning string exceeds bound or has wrong type")
    return kcodec.unsigned(len(data)) + data


def _map(entries, limit, key):
    if len(entries) > limit:
        raise ValueError("zoning map exceeds bound")
    if len({key(entry) for entry in entries}) != len(entries):
        raise ValueError("duplicate zoning map key")
    # Preserve wire order rather than assume the native key comparator.
    return kcodec.unsigned(len(entries)) + b"".join(x.encode() for x in entries)


class _Reader:
    def __init__(self, data, at):
        self.data, self.at = data, at

    def fixed(self, fmt):
        end = self.at + struct.calcsize(fmt)
        if end > len(self.data):
            raise ValueError("truncated zoning field")
        values = struct.unpack_from(fmt, self.data, self.at)
        self.at = end
        return values[0] if len(values) == 1 else values

    def signed(self):
        value, self.at = kcodec.read_signed(self.data, self.at)
        return value

    def unsigned(self):
        value, self.at = kcodec.read_unsigned(self.data, self.at)
        return value

    def split64(self):
        value, self.at = read_split64(self.data, self.at)
        return value

    def string(self):
        size = self.unsigned()
        if size > STRING_LIMIT:
            raise ValueError("zoning string exceeds bound")
        end = self.at + size
        if end > len(self.data):
            raise ValueError("truncated zoning string")
        data, self.at = self.data[self.at:end], end
        return data

    def transform(self):
        return Transform(self.fixed(">B"), self.fixed(">III"), self.fixed(">III"))

    def map(self, reader, limit):
        count = self.unsigned()
        if count > limit:
            raise ValueError("zoning map exceeds bound")
        entries = tuple(reader() for _ in range(count))
        if len({entry.key for entry in entries}) != count:
            raise ValueError("duplicate zoning map key")
        return entries

    def string_entry(self):
        return StringMapEntry(self.string(), self.string(), self.fixed(">B"),
                              self.fixed(">I"), self.signed(), self.signed(),
                              self.fixed(">B"))

    def scalar_entry(self):
        return ScalarMapEntry(self.fixed(">I"), self.signed(), self.fixed(">B"),
                              self.fixed(">B"))

    def vector_entry(self):
        return VectorMapEntry(self.fixed(">I"), self.fixed(">III"))

    def conditional(self):
        byte1, byte2 = self.fixed(">BB")
        signed, string, present = self.signed(), self.string(), self.fixed(">B")
        tail = None
        if present:
            tail = ConditionalTail(self.fixed(">Q"),
                                   self.map(self.string_entry, STRING_MAP_LIMIT))
        return Conditional(byte1, byte2, signed, string, present, tail)

    def structure180(self):
        return Structure180(self.fixed(">Q"), self.map(self.vector_entry, MAP_LIMIT),
                            self.string(), self.fixed(">I"))


def read_message(data, at=0):
    """Return (typed zoning command, next offset), keeping all state private."""
    if at < 0 or at + 4 > len(data):
        raise ValueError("missing zoning message header")
    header = data[at:at + 4]
    reader = _Reader(data, at + 4)
    if header == WARP:
        message = Warp(reader.fixed(">I"), reader.fixed(">Q"))
    elif header == BEGIN:
        message = BeginZone(reader.string(), reader.string(), reader.transform(),
                            reader.string(), reader.string(), reader.conditional(),
                            reader.string(), reader.fixed(">I"), reader.fixed(">B"))
    elif header == ZONE:
        message = Zone(reader.fixed(">H"), reader.string(), reader.fixed(">III"),
                       reader.fixed(">III"), reader.string(), reader.transform(),
                       reader.split64(), reader.fixed(">I"), reader.fixed(">I"),
                       reader.signed(), reader.fixed(">H"), reader.fixed(">B"),
                       reader.fixed(">B"), reader.map(reader.scalar_entry, MAP_LIMIT),
                       reader.fixed(">Q"), reader.fixed(">I"), reader.signed(),
                       reader.structure180(), reader.fixed(">I"))
    else:
        raise SchemaUnknown("unmapped zoning message schema")
    return message, reader.at


def decode(data):
    """Decode one complete command, rejecting trailing bytes."""
    message, at = read_message(data)
    if at != len(data):
        raise ValueError("trailing zoning message bytes")
    return message
