"""Recovered avatar-switchboard envelopes and client state message.

Static vtables 141d787a8/141d78768/141d78728 select serializers
140c6d9a0/140c6ccd0/140c6c760 for headers 10050001/10050002/10050003.
The last two inherit the corresponding IS envelopes and share their exact
serializers. Component bytes remain opaque. Input fields use object-offset
names and raw bits: their gameplay meanings need controlled runtime evidence.
Private state is excluded from representations and error messages.
"""
from dataclasses import dataclass, field
import struct

import interest
import kcodec

INPUT = bytes.fromhex("10050001")
DATA = bytes.fromhex("10050002")
RELEVANT = bytes.fromhex("10050003")


class SchemaUnknown(ValueError):
    """An AS command does not have an implemented field schema."""


@dataclass(frozen=True)
class InputState:
    u32_9c: int = field(repr=False)
    u32x3_a0: tuple[int, int, int] = field(repr=False)
    u32x3_b0: tuple[int, int, int] = field(repr=False)
    u32_c0: int = field(repr=False)
    u32x3_d0: tuple[int, int, int] = field(repr=False)
    i32_e0: int = field(repr=False)
    u32_e4: int = field(repr=False)
    u8_e8: int = field(repr=False)
    u8_e9: int = field(repr=False)
    i32_ec: int = field(repr=False)
    i32_f0: int = field(repr=False)
    u32_f4: int = field(repr=False)
    u32x3_100: tuple[int, int, int] = field(repr=False)

    def encode(self):
        return (INPUT + _pack(">I", self.u32_9c)
                + _pack(">III", *self.u32x3_a0)
                + _pack(">III", *self.u32x3_b0)
                + _pack(">I", self.u32_c0)
                + _pack(">III", *self.u32x3_d0)
                + kcodec.signed(self.i32_e0)
                + _pack(">IBB", self.u32_e4, self.u8_e8, self.u8_e9)
                + kcodec.signed(self.i32_ec) + kcodec.signed(self.i32_f0)
                + _pack(">I", self.u32_f4)
                + _pack(">III", *self.u32x3_100))


@dataclass(frozen=True)
class ASInterestData(interest.InterestData):
    def encode(self):
        return DATA + super().encode()[4:]


@dataclass(frozen=True)
class ASEntityRelevant(interest.EntityRelevant):
    def encode(self):
        return RELEVANT + super().encode()[4:]


def _pack(fmt, *values):
    try:
        return struct.pack(fmt, *values)
    except (struct.error, TypeError, OverflowError):
        raise ValueError("AS field out of range or wrong width") from None


def _fixed(data, at, fmt):
    end = at + struct.calcsize(fmt)
    if at < 0 or end > len(data):
        raise ValueError("truncated AS field")
    return struct.unpack_from(fmt, data, at), end


def read_message(data, at=0):
    """Return (typed command, next offset); do not infer field semantics."""
    if at < 0 or at + 4 > len(data):
        raise ValueError("missing AS message header")
    header = data[at:at + 4]
    if header in (DATA, RELEVANT):
        # The actual client classes share these IS serializers. Reuse the
        # recovered decoder rather than maintain another compression/map copy.
        mapped = interest.DATA if header == DATA else interest.RELEVANT
        model, used = interest.read_command(mapped + data[at + 4:])
        if header == DATA:
            result = ASInterestData(model.entity_key, model.interface_id,
                                    model.payload)
        else:
            result = ASEntityRelevant(model.i32_9c, model.entity_key,
                                      model.components, model.u32_d0)
        return result, at + used
    if header != INPUT:
        raise SchemaUnknown("unmapped AS message schema")
    at += 4
    (first,), at = _fixed(data, at, ">I")
    vector1, at = _fixed(data, at, ">III")
    vector2, at = _fixed(data, at, ">III")
    (second,), at = _fixed(data, at, ">I")
    vector3, at = _fixed(data, at, ">III")
    signed1, at = kcodec.read_signed(data, at)
    (third, byte1, byte2), at = _fixed(data, at, ">IBB")
    signed2, at = kcodec.read_signed(data, at)
    signed3, at = kcodec.read_signed(data, at)
    (fourth,), at = _fixed(data, at, ">I")
    vector4, at = _fixed(data, at, ">III")
    return InputState(first, vector1, vector2, second, vector3, signed1,
                      third, byte1, byte2, signed2, signed3, fourth, vector4), at


def decode(data):
    """Decode one complete supported command, rejecting trailing bytes."""
    message, at = read_message(data)
    if at != len(data):
        raise ValueError("trailing AS message bytes")
    return message
