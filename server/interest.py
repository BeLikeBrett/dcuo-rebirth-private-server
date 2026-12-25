"""Recovered interest command envelopes; component payloads remain opaque.

Private identifiers and payloads are excluded from dataclass representations.
No function prints fields or includes their contents in error messages.
"""
from dataclasses import dataclass, field
import struct

import kcodec
import kcompression

FRAME = bytes.fromhex("10030001")
RELEVANT = bytes.fromhex("10030002")
DATA = bytes.fromhex("10030005")


def split64(value):
    if not 0 <= value < 1 << 64:
        raise ValueError("split compact integer out of range")
    halves = (value >> 32, value & 0xffffffff)
    return b"".join(kcodec.signed(x if x < 1 << 31 else x - (1 << 32))
                    for x in halves)


def read_split64(data, at=0):
    high, at = kcodec.read_signed(data, at)
    low, at = kcodec.read_signed(data, at)
    return ((high & 0xffffffff) << 32) | (low & 0xffffffff), at


def _blob(data):
    return struct.pack(">I", len(data)) + data


def _read_blob(data, at):
    if at + 4 > len(data):
        raise ValueError("missing embedded stream length")
    end = at + 4 + int.from_bytes(data[at:at + 4], "big")
    if end > len(data):
        raise ValueError("truncated embedded stream")
    return data[at + 4:end], end


@dataclass(frozen=True)
class InterestData:
    entity_key: int = field(repr=False)
    interface_id: int
    payload: bytes = field(repr=False)

    def encode(self):
        return (DATA + split64(self.entity_key) + kcodec.signed(self.interface_id)
                + _blob(self.payload))


@dataclass(frozen=True)
class EntityRelevant:
    i32_9c: int = field(repr=False)
    entity_key: int = field(repr=False)
    components: tuple[tuple[int, bytes], ...] = field(repr=False)
    u32_d0: int = field(repr=False)

    def encode(self):
        ids = [key for key, _ in self.components]
        if len(ids) > 0x100000 or len(set(ids)) != len(ids):
            raise ValueError("invalid component map")
        body = (kcodec.signed(self.i32_9c) + split64(self.entity_key)
                + kcodec.unsigned(len(ids))
                + b"".join(kcodec.signed(key) + _blob(payload)
                           for key, payload in sorted(self.components))
                + kcodec.unsigned(self.u32_d0))
        return RELEVANT + _blob(kcompression.compress(body))


def read_command(data, at=0):
    """Decode one known command, returning (model, next offset)."""
    header = data[at:at + 4]
    at += 4
    if header == DATA:
        entity, at = read_split64(data, at)
        interface, at = kcodec.read_signed(data, at)
        payload, at = _read_blob(data, at)
        return InterestData(entity, interface, payload), at
    if header != RELEVANT:
        raise ValueError("unknown nested command schema")
    packed, at = _read_blob(data, at)
    body, used = kcompression.decompress(packed)
    if used != len(packed):
        raise ValueError("trailing compressed bytes")
    scalar, cursor = kcodec.read_signed(body)
    entity, cursor = read_split64(body, cursor)
    count, cursor = kcodec.read_unsigned(body, cursor)
    if count > 0x100000:
        raise ValueError("component map exceeds limit")
    components = []
    for _ in range(count):
        interface, cursor = kcodec.read_signed(body, cursor)
        payload, cursor = _read_blob(body, cursor)
        components.append((interface, payload))
    tail, cursor = kcodec.read_unsigned(body, cursor)
    if cursor != len(body):
        raise ValueError("trailing entity relevance bytes")
    if len({key for key, _ in components}) != count:
        raise ValueError("duplicate component interface")
    return EntityRelevant(scalar, entity, tuple(components), tail), at


def frame_encoded(messages):
    messages = tuple(messages)
    if any(not isinstance(message, bytes) or not message for message in messages):
        raise ValueError('invalid encoded interest command')
    return FRAME + _blob(b''.join(messages))


def frame(commands):
    return frame_encoded(command.encode() for command in commands)


def read_frame(data):
    if data[:4] != FRAME:
        raise ValueError("not an interest frame")
    body, used = _read_blob(data, 4)
    if used != len(data):
        raise ValueError("trailing interest frame bytes")
    commands, at = [], 0
    while at < len(body):
        command, at = read_command(body, at)
        commands.append(command)
    return tuple(commands)


def rebuild_known_prefix(data):
    """Re-encode known envelopes, preserving opaque properties/unknown suffix.

    Used only by the opt-in local replay experiment. This does not generate
    entity properties or make replayed state independent of its capture.
    """
    if data[:4] != FRAME:
        return data
    body, used = _read_blob(data, 4)
    if used != len(data):
        raise ValueError("trailing interest frame bytes")
    parts, at = [], 0
    while at < len(body) and body[at:at + 4] in (DATA, RELEVANT):
        command, at = read_command(body, at)
        parts.append(command.encode())
    return FRAME + _blob(b"".join(parts) + body[at:])
