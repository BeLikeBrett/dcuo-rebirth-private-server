"""Recovered interaction/exit request schemas from the retail client.

100e00e2: CmdTranslatorInteraction, vtable 141d63d00, FUN_140adf6e0.
100e01eb: vtable 141d76578, FUN_140d5cb40.
Both unconditionally use the established split compact 64-bit codec; 01eb
starts with an additional fixed BEu32. Neutral names describe object offsets.
Models are hashable routing keys independent of integer encoding choices.
All field values are excluded from representations and error messages.
"""
from dataclasses import dataclass, field
import struct

from interest import read_split64, split64

INTERACTION = bytes.fromhex("100e00e2")
EXIT_01EB = bytes.fromhex("100e01eb")


class SchemaUnknown(ValueError):
    """An interaction request has an unimplemented wire schema."""


@dataclass(frozen=True)
class Interaction:
    split64_9c: int = field(repr=False)
    split64_a4: int = field(repr=False)

    def encode(self):
        return INTERACTION + split64(self.split64_9c) + split64(self.split64_a4)


@dataclass(frozen=True)
class Exit01eb:
    u32_9c: int = field(repr=False)
    split64_a0: int = field(repr=False)
    split64_a8: int = field(repr=False)

    def encode(self):
        try:
            fixed = struct.pack(">I", self.u32_9c)
        except struct.error:
            raise ValueError("exit fixed field out of range") from None
        return EXIT_01EB + fixed + split64(self.split64_a0) + split64(self.split64_a8)


def read_message(data, at=0):
    """Return (typed request, next offset), without inferring field semantics."""
    if at < 0 or at + 4 > len(data):
        raise ValueError("missing exit request header")
    header = data[at:at + 4]
    at += 4
    if header == INTERACTION:
        first, at = read_split64(data, at)
        second, at = read_split64(data, at)
        return Interaction(first, second), at
    if header != EXIT_01EB:
        raise SchemaUnknown("unmapped exit request schema")
    if at + 4 > len(data):
        raise ValueError("truncated exit fixed field")
    fixed = struct.unpack_from(">I", data, at)[0]
    first, at = read_split64(data, at + 4)
    second, at = read_split64(data, at)
    return Exit01eb(fixed, first, second), at


def decode(data):
    """Decode one complete request; returned model is safe to use as a dict key."""
    request, at = read_message(data)
    if at != len(data):
        raise ValueError("trailing exit request bytes")
    return request
