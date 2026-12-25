"""Recovered ability request/status/deactivation schemas, without gameplay semantics.

AbilityStatusResponse: vtable 141d7eb10, serializer FUN_140d1ffd0.
DeactivateAbility: vtable 141d46960, serializer FUN_140a417b0.
Activation request 100e000f: vtable 141d469a0, serializer FUN_140a419d0.
CombatReport: vtable 141d78570, serializer FUN_140c6d320 / FUN_1411f0450.
Fields use neutral object offsets; vector fields retain three raw BEu32 words.
Identifiers and other private values are excluded from repr and error messages.
These codecs do not implement ability activation, effects or damage simulation.
"""
from dataclasses import dataclass, field
import struct

import kcodec
from interest import read_split64, split64

STATUS_REQUEST = bytes.fromhex("100e0018")
STATUS = bytes.fromhex("100e0019")
DEACTIVATE = bytes.fromhex("100e0011")
ACTIVATE_REQUEST = bytes.fromhex("100e000f")
COMBAT_REPORT = bytes.fromhex("10030009")


class SchemaUnknown(ValueError):
    """An ability message does not have an implemented field schema."""



@dataclass(frozen=True)
class AbilityStatusRequest:
    u32_9c: int = field(repr=False)

    def encode(self):
        return STATUS_REQUEST + _pack(">I", self.u32_9c)


@dataclass(frozen=True)
class AbilityStatusResponse:
    u32_9c: int = field(repr=False)
    i32_a0: int = field(repr=False)

    def encode(self):
        return STATUS + _pack(">I", self.u32_9c) + kcodec.signed(self.i32_a0)


@dataclass(frozen=True)
class ActivateAbilityRequest:
    u32_9c: int = field(repr=False)
    split64_a0: int = field(repr=False)
    u32x3_b0: tuple[int, int, int] = field(repr=False)
    u32x3_c0: tuple[int, int, int] = field(repr=False)
    u32x3_d0: tuple[int, int, int] = field(repr=False)
    u32_e0: int = field(repr=False)
    i32_e4: int = field(repr=False)
    i32_e8: int = field(repr=False)

    def encode(self):
        return (ACTIVATE_REQUEST + _pack(">I", self.u32_9c)
                + split64(self.split64_a0)
                + _pack(">III", *self.u32x3_b0)
                + _pack(">III", *self.u32x3_c0)
                + _pack(">III", *self.u32x3_d0)
                + _pack(">I", self.u32_e0)
                + kcodec.signed(self.i32_e4) + kcodec.signed(self.i32_e8))


@dataclass(frozen=True)
class DeactivateAbility:
    split64_a0: int = field(repr=False)
    u32_a8: int = field(repr=False)
    u8_ac: int = field(repr=False)
    u8_ad: int = field(repr=False)
    i32_b0: int = field(repr=False)
    split64_b4: int = field(repr=False)
    u32x3_c0: tuple[int, int, int] = field(repr=False)
    u32x3_d0: tuple[int, int, int] = field(repr=False)
    i32_e0: int = field(repr=False)

    def encode(self):
        return (DEACTIVATE + split64(self.split64_a0)
                + _pack(">IBB", self.u32_a8, self.u8_ac, self.u8_ad)
                + kcodec.signed(self.i32_b0) + split64(self.split64_b4)
                + _pack(">III", *self.u32x3_c0)
                + _pack(">III", *self.u32x3_d0)
                + kcodec.signed(self.i32_e0))


@dataclass(frozen=True)
class CombatData:
    """FUN_1411f0450 fields; offsets are relative to this nested structure."""
    i32x2_00: tuple[int, int] = field(repr=False)
    split64_08: int = field(repr=False)
    u32_10: int = field(repr=False)
    u8_14: int = field(repr=False)
    i32_18: int = field(repr=False)
    i32_1c: int = field(repr=False)
    raw_20: bytes = field(repr=False)
    raw_3c: bytes = field(repr=False)
    raw_58: bytes = field(repr=False)
    u32_74: int = field(repr=False)
    u32_78: int = field(repr=False)
    u32x3_80: tuple[int, int, int] = field(repr=False)
    half_bits_90: tuple[int, int, int] = field(repr=False)
    i32_a0: int = field(repr=False)
    u8_a4: int = field(repr=False)

    def encode(self):
        return (_signed_pair(self.i32x2_00) + split64(self.split64_08)
                + _pack(">IB", self.u32_10, self.u8_14)
                + kcodec.signed(self.i32_18) + kcodec.signed(self.i32_1c)
                + _string(self.raw_20) + _string(self.raw_3c) + _string(self.raw_58)
                + _pack(">II", self.u32_74, self.u32_78)
                + _pack(">III", *self.u32x3_80)
                + _pack(">HHH", *self.half_bits_90)
                + kcodec.signed(self.i32_a0) + _pack("B", self.u8_a4))


@dataclass(frozen=True)
class CombatReport:
    i32x2_9c: tuple[int, int] = field(repr=False)
    i32_a4: int = field(repr=False)
    u8_a8: int = field(repr=False)
    u8_a9: int = field(repr=False)
    data_b0: CombatData = field(repr=False)
    i32_160: int = field(repr=False)

    def encode(self):
        return (COMBAT_REPORT + _signed_pair(self.i32x2_9c)
                + kcodec.signed(self.i32_a4) + _pack("BB", self.u8_a8, self.u8_a9)
                + self.data_b0.encode() + kcodec.signed(self.i32_160))


def _signed_pair(values):
    if len(values) != 2:
        raise ValueError("ability compact pair has wrong width")
    return b"".join(kcodec.signed(value) for value in values)


def _string(data):
    if len(data) > 0x1000:
        raise ValueError("ability string exceeds established bound")
    return kcodec.unsigned(len(data)) + data


def _pack(fmt, *values):
    try:
        return struct.pack(fmt, *values)
    except struct.error:
        raise ValueError("ability field out of range or wrong width") from None


def _fixed(data, at, fmt):
    end = at + struct.calcsize(fmt)
    if at < 0 or end > len(data):
        raise ValueError("truncated ability field")
    return struct.unpack_from(fmt, data, at), end


def _read_pair(data, at):
    first, at = kcodec.read_signed(data, at)
    second, at = kcodec.read_signed(data, at)
    return (first, second), at


def _read_string(data, at):
    length, at = kcodec.read_unsigned(data, at)
    end = at + length
    if length > 0x1000:
        raise ValueError("ability string exceeds established bound")
    if end > len(data):
        raise ValueError("truncated ability string")
    return bytes(data[at:end]), end


def _read_combat_data(data, at):
    pair, at = _read_pair(data, at)
    split, at = read_split64(data, at)
    (fixed, byte), at = _fixed(data, at, ">IB")
    signed1, at = kcodec.read_signed(data, at)
    signed2, at = kcodec.read_signed(data, at)
    raw1, at = _read_string(data, at)
    raw2, at = _read_string(data, at)
    raw3, at = _read_string(data, at)
    (fixed1, fixed2), at = _fixed(data, at, ">II")
    vector, at = _fixed(data, at, ">III")
    # FUN_140ccec00 reads three IEEE binary16 fields through FUN_141189770.
    # Keep their wire bits, avoiding float/NaN conversion or canonicalization.
    half_bits, at = _fixed(data, at, ">HHH")
    signed3, at = kcodec.read_signed(data, at)
    (byte2,), at = _fixed(data, at, "B")
    return CombatData(pair, split, fixed, byte, signed1, signed2,
                      raw1, raw2, raw3, fixed1, fixed2, vector,
                      half_bits, signed3, byte2), at


def read_message(data, at=0):
    """Return (typed message, next offset), without interpreting field meanings."""
    if at < 0 or at + 4 > len(data):
        raise ValueError("missing ability message header")
    header = data[at:at + 4]
    at += 4
    if header == STATUS_REQUEST:
        (fixed,), at = _fixed(data, at, ">I")
        return AbilityStatusRequest(fixed), at
    if header == STATUS:
        (fixed,), at = _fixed(data, at, ">I")
        signed, at = kcodec.read_signed(data, at)
        return AbilityStatusResponse(fixed, signed), at
    if header == ACTIVATE_REQUEST:
        (fixed,), at = _fixed(data, at, ">I")
        split, at = read_split64(data, at)
        vector1, at = _fixed(data, at, ">III")
        vector2, at = _fixed(data, at, ">III")
        vector3, at = _fixed(data, at, ">III")
        (fixed2,), at = _fixed(data, at, ">I")
        signed1, at = kcodec.read_signed(data, at)
        signed2, at = kcodec.read_signed(data, at)
        return ActivateAbilityRequest(fixed, split, vector1, vector2, vector3,
                                       fixed2, signed1, signed2), at
    if header == COMBAT_REPORT:
        pair, at = _read_pair(data, at)
        signed1, at = kcodec.read_signed(data, at)
        (byte1, byte2), at = _fixed(data, at, "BB")
        nested, at = _read_combat_data(data, at)
        signed2, at = kcodec.read_signed(data, at)
        return CombatReport(pair, signed1, byte1, byte2, nested, signed2), at
    if header != DEACTIVATE:
        raise SchemaUnknown("unmapped ability message schema")
    first, at = read_split64(data, at)
    (fixed, byte1, byte2), at = _fixed(data, at, ">IBB")
    signed1, at = kcodec.read_signed(data, at)
    second, at = read_split64(data, at)
    vector1, at = _fixed(data, at, ">III")
    vector2, at = _fixed(data, at, ">III")
    signed2, at = kcodec.read_signed(data, at)
    return DeactivateAbility(first, fixed, byte1, byte2, signed1, second,
                             vector1, vector2, signed2), at


def decode(data):
    """Decode one complete supported message, rejecting trailing bytes."""
    message, at = read_message(data)
    if at != len(data):
        raise ValueError("trailing ability message bytes")
    return message
