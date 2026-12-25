"""Static retail attached/tell FX wire codecs; no runtime verification.

DCGAME-win64-20261001.exe SHA256:
a5a14396497bd05336e0267d14a1c3442fec5c21b4c28b8d298fa0a6e0105cf3
Registration 140c743f0 maps 10030007 -> 140c8eda0 and
1003000e -> 140c8eff0. Serializers 140c6cde0 / 140c6cf30 use
141189f60 (split signed compact halves), 1411c3220 (bounded raw string),
141189ff0 (one byte), and 141189870/9a0 (signed compact integer).
Constructors 140d0fc80 / 140d0f990 establish the defaults below.

Start byte_c0 != 0: 140c8eeb0 calls 140beebc0 to stop the previous
actor +0x340 handle, then stores the return of 140c94680 -> 141056050.
Stop 140c8eff0 calls 141056c60 on that slot and clears it to -1.
This is ONE actor slot, not an asset/id-addressable collection. ImpactFX
10030008 does not populate this slot in its ordinary attached path.
Positive i32_c4/i32_a4 select synchronized insertion via 140c88e00 and
140c98e00; dispatcher 140c86bf0 cases 0xe/0xf execute start/stop on the
same slot. Nonpositive values select immediate execution. These are NOT
durations. Frame units/epoch and actual Rage expiry/fade remain unverified.
String cache +0xbc is not serialized. No lifetime or target field is present.

Policy: reject invalid types/ranges and noncanonical compact encodings,
never truncate strings, and exclude identifiers/assets from repr/errors.
Canonical rejection is codec policy, not a claim about native acceptance.
"""

from dataclasses import dataclass, field

import kcodec
from interest import read_split64, split64

ADD_HEADER = bytes.fromhex('10030007')
STOP_HEADER = bytes.fromhex('1003000e')
MAX_ASSET = 0x1000
INVALID_ENTITY = 0xffffffffffffffff


def _integer(value, low, high):
    if type(value) is not int or not low <= value <= high:
        raise ValueError('managed FX integer out of range')


@dataclass(frozen=True)
class AddFXToEntity:
    split64_9c: int = field(default=INVALID_ENTITY, repr=False)
    raw_a4: bytes = field(default=b'', repr=False)
    byte_c0: int = field(default=0, repr=False)
    i32_c4: int = field(default=0, repr=False)

    def encode(self):
        _integer(self.split64_9c, 0, INVALID_ENTITY)
        _integer(self.byte_c0, 0, 255)
        _integer(self.i32_c4, -(1 << 31), (1 << 31) - 1)
        if type(self.raw_a4) is not bytes or len(self.raw_a4) > MAX_ASSET:
            raise ValueError('invalid managed FX asset width')
        return (ADD_HEADER + split64(self.split64_9c)
                + kcodec.unsigned(len(self.raw_a4)) + self.raw_a4
                + bytes([self.byte_c0]) + kcodec.signed(self.i32_c4))


@dataclass(frozen=True)
class StopTellFXOnEntity:
    split64_9c: int = field(default=INVALID_ENTITY, repr=False)
    i32_a4: int = field(default=0, repr=False)

    def encode(self):
        _integer(self.split64_9c, 0, INVALID_ENTITY)
        _integer(self.i32_a4, -(1 << 31), (1 << 31) - 1)
        return STOP_HEADER + split64(self.split64_9c) + kcodec.signed(self.i32_a4)


def read_message(data, at=0):
    """Read one of these commands at a known boundary; never scan for headers."""
    if type(data) not in (bytes, bytearray) or type(at) is not int or not 0 <= at <= len(data):
        raise ValueError('invalid managed FX input')
    start = at
    header = data[at:at + 4]
    if header not in (ADD_HEADER, STOP_HEADER):
        raise ValueError('unexpected managed FX header')
    at += 4
    entity, at = read_split64(data, at)
    if header == ADD_HEADER:
        size, at = kcodec.read_unsigned(data, at)
        if size > MAX_ASSET or at + size + 1 > len(data):
            raise ValueError('invalid managed FX asset width')
        asset = bytes(data[at:at + size])
        at += size
        flag = data[at]
        at += 1
        frame, at = kcodec.read_signed(data, at)
        value = AddFXToEntity(entity, asset, flag, frame)
    else:
        frame, at = kcodec.read_signed(data, at)
        value = StopTellFXOnEntity(entity, frame)
    if value.encode() != data[start:at]:
        raise ValueError('noncanonical managed FX encoding')
    return value, at


def decode(data):
    value, at = read_message(data)
    if at != len(data):
        raise ValueError('trailing managed FX bytes')
    return value


def managed_start(actor, asset):
    """Immediate managed start, replacing the single actor tell FX slot."""
    _integer(actor, 0, INVALID_ENTITY - 1)
    if type(asset) is not bytes or not asset or len(asset) > MAX_ASSET:
        raise ValueError('invalid managed FX asset width')
    return AddFXToEntity(actor, asset, 1, 0)


def managed_stop(actor):
    """Immediate stop of the CURRENT tell FX slot, with no generation selector."""
    _integer(actor, 0, INVALID_ENTITY - 1)
    return StopTellFXOnEntity(actor, 0)
