"""Generated message bodies with schemas recovered from the retail parser.

Scalar names based on record offsets are deliberate: their widths are known,
their meanings are not. See docs/findings.md before assigning semantic names.
This module needs neither a capture nor the client binary/cipher key.
"""
from dataclasses import dataclass
import dataclasses
import struct

import kcodec

WORLD_LIST_RESPONSE = bytes.fromhex("1036000c")
CONNECT_RESPONSE = bytes.fromhex("100e0003")
PHYS_FRAME_RESPONSE = bytes.fromhex("100e002a")


def _string(value):
    data = value.encode("utf-8")
    if len(data) > 0x1000:
        raise ValueError("world-list string exceeds the client's byte limit")
    return kcodec.unsigned(len(data)) + data


@dataclass(frozen=True)
class World:
    # Defaults retain the observed world metadata, with a new local label.
    entry_id: int = 2
    region: str = "US"
    u16_20: int = 0x8918
    u16_22: int = 0x874f
    u16_24: int = 1
    u8_26: int = 0x20
    name: str = "Local"
    u32_44: int = 620263
    i32_48: int = 2
    u8_4c: int = 0
    values_50: tuple[int, ...] = ()  # u32 set; nonempty schema from static code
    i32_78: int = 2

    def encode(self):
        if len(self.values_50) > 0x100000:
            raise ValueError("world-list set exceeds the client's element limit")
        if len(set(self.values_50)) != len(self.values_50):
            raise ValueError("world-list set contains duplicate values")
        return b"".join((
            kcodec.unsigned(self.entry_id),
            _string(self.region),
            struct.pack(">HHHB", self.u16_20, self.u16_22, self.u16_24, self.u8_26),
            _string(self.name),
            struct.pack(">I", self.u32_44),
            kcodec.signed(self.i32_48),
            struct.pack("B", self.u8_4c),
            kcodec.unsigned(len(self.values_50)),
            b"".join(struct.pack(">I", value) for value in sorted(self.values_50)),
            kcodec.signed(self.i32_78),
        ))


def world_list(worlds=(World(),), *, u8_bc=1, u32_c0=3):
    """Build CmdLSWorldListResponse; no captured message is consulted."""
    if len(worlds) > 0x100000:
        raise ValueError("world list exceeds the client's entry limit")
    return b"".join((
        WORLD_LIST_RESPONSE,
        kcodec.unsigned(len(worlds)),
        b"".join(world.encode() for world in worlds),
        struct.pack(">BI", u8_bc, u32_c0),
    ))


def connect_response(u32_9c=1):
    """CmdTranslatorConnectResponse: one fixed u32; semantics still unknown."""
    return CONNECT_RESPONSE + struct.pack(">I", u32_9c)


def physics_frame_response(frame, flag=1):
    """CmdTranslatorGetServerPhysFrameResponse; caller supplies the clock."""
    return PHYS_FRAME_RESPONSE + kcodec.signed(frame) + struct.pack("B", flag)


# Only capture-independent defaults belong here. Physics-frame replies need
# a clock consistent with the entity stream before replacing their replays.
def read_world(data, at):
    """Decode one world entry (the inverse of World.encode); returns (World, next offset)."""
    def text(at):
        size, at = kcodec.read_unsigned(data, at)
        if at + size > len(data):
            raise ValueError("world string out of bounds")
        return data[at:at + size].decode("latin-1"), at + size

    entry_id, at = kcodec.read_unsigned(data, at)
    region, at = text(at)
    u16_20, u16_22, u16_24, u8_26 = struct.unpack_from(">HHHB", data, at)
    name, at = text(at + 7)
    u32_44, = struct.unpack_from(">I", data, at)
    i32_48, at = kcodec.read_signed(data, at + 4)
    u8_4c = data[at]
    count, at = kcodec.read_unsigned(data, at + 1)
    values = struct.unpack_from(f">{count}I", data, at)
    i32_78, at = kcodec.read_signed(data, at + 4 * count)
    return World(entry_id, region, u16_20, u16_22, u16_24, u8_26, name, u32_44, i32_48, u8_4c,
                 tuple(values), i32_78), at


def local_world_list(captured=None):
    """The world list for a session served from a recording.

    A character belongs to a world entry (US was entry 2, EU entry 4); the list
    must offer that entry or the client shows "WORLD DOWN". So the identity is
    taken from the recording's first world and only the label is ours.
    """
    if captured is not None:
        try:
            count, at = kcodec.read_unsigned(captured, 4)
            if count:
                world, _ = read_world(captured, at)
                return world_list((dataclasses.replace(world, name="Local"),))
        except (ValueError, IndexError, struct.error):
            pass
    return world_list()


# Called with the captured message being replaced (or nothing).
BUILDERS = {WORLD_LIST_RESPONSE: local_world_list,
            CONNECT_RESPONSE: lambda captured=None: connect_response()}
