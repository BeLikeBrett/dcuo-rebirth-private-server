"""Fail-closed codec for CmdTranslatorAbilityLearned (100e00f5).

Native serializer 140d3d740 writes a bounded vector through 140d3d2e0 and a
fixed BEu32.  The vector record's extended branch is intentionally unsupported
until a capture or consumer establishes its nested 141202eb0 payload.
Gameplay meanings therefore remain offset-named.
"""
from dataclasses import dataclass, field
import struct
import kcodec

HEADER = bytes.fromhex('100e00f5')
MAX_ENTRIES = 0x100000
STRING_LIMIT = 0x1000


@dataclass(frozen=True)
class LearnedEntry:
    u8_00: int = field(default=0, repr=False)
    u8_01: int = field(default=0, repr=False)
    i32_04: int = field(default=0x16, repr=False)
    raw_08: bytes = field(default=b'', repr=False)
    raw_54: bytes = field(default=b'', repr=False)

    def encode(self):
        if (not isinstance(self.raw_08, bytes) or len(self.raw_08) > STRING_LIMIT
                or not isinstance(self.raw_54, bytes) or len(self.raw_54) > STRING_LIMIT):
            raise ValueError('invalid AbilityLearned string')
        try:
            prefix = struct.pack('>BB', self.u8_00, self.u8_01)
        except (struct.error, TypeError, OverflowError):
            raise ValueError('invalid AbilityLearned byte field') from None
        return (prefix + kcodec.signed(self.i32_04)
                + kcodec.unsigned(len(self.raw_08)) + self.raw_08
                + b'\x00'  # native network-version branch: no extended object
                + kcodec.unsigned(len(self.raw_54)) + self.raw_54)


@dataclass(frozen=True)
class AbilityLearned:
    entries: tuple[LearnedEntry, ...] = field(default=(), repr=False)
    u32_bc: int = field(default=0xffffffff, repr=False)

    def encode(self):
        if len(self.entries) > MAX_ENTRIES or any(not isinstance(x, LearnedEntry) for x in self.entries):
            raise ValueError('invalid AbilityLearned entries')
        try:
            tail = struct.pack('>I', self.u32_bc)
        except (struct.error, TypeError, OverflowError):
            raise ValueError('invalid AbilityLearned fixed field') from None
        return HEADER + kcodec.unsigned(len(self.entries)) + b''.join(x.encode() for x in self.entries) + tail


def decode(data):
    if data[:4] != HEADER:
        raise ValueError('unexpected AbilityLearned header')
    at = 4

    def take(n):
        nonlocal at
        if at + n > len(data):
            raise ValueError('truncated AbilityLearned')
        value = bytes(data[at:at + n]); at += n
        return value

    count, at = kcodec.read_unsigned(data, at)
    if count > MAX_ENTRIES:
        raise ValueError('AbilityLearned entry count too large')
    entries = []
    for _ in range(count):
        u8_00, u8_01 = struct.unpack('>BB', take(2))
        i32_04, at = kcodec.read_signed(data, at)
        n, at = kcodec.read_unsigned(data, at)
        if n > STRING_LIMIT or at + n > len(data):
            raise ValueError('invalid AbilityLearned string')
        raw_08 = bytes(data[at:at + n]); at += n
        extended, = struct.unpack('>B', take(1))
        if extended:
            raise ValueError('unsupported extended AbilityLearned entry')
        n, at = kcodec.read_unsigned(data, at)
        if n > STRING_LIMIT or at + n > len(data):
            raise ValueError('invalid AbilityLearned string')
        raw_54 = bytes(data[at:at + n]); at += n
        entries.append(LearnedEntry(u8_00, u8_01, i32_04, raw_08, raw_54))
    u32_bc, = struct.unpack('>I', take(4))
    if at != len(data):
        raise ValueError('trailing AbilityLearned bytes')
    return AbilityLearned(tuple(entries), u32_bc)
