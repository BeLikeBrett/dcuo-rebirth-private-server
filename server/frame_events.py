#!/usr/bin/env python3
"""Read every nested command in interest frames, not just the first ones.

`interest.read_frame` stops at the first command it has no codec for. This
reader dispatches each nested command to the codec that exists for it in
this repository and only gives up on a frame at a truly unknown header.

    frame_events.py CAPTURE INTEREST_PEER      # per-type counts and coverage

Nested types (serializer, codec):
  10030002 EntityRelevant      interest.read_command
  10030005 InterestData        interest.read_command
  10030003 EntityIrrelevant    140c6ca30, here: signed, split64 entity, signed, unsigned
  10030007 AddFXToEntity       managed_fx
  1003000e StopTellFXOnEntity  managed_fx
  10030008 ImpactFX            impact_fx
  10030009 CombatReport        ability (140c6d320)
  100e0010 ActivateAbility     cast_reply (140d1ff20)
  1003000c EntityAnimation     140c6d5c0: string, string, split64, signed, signed, byte
  100e0011 DeactivateAbility   140a417b0: split64, u32, byte, byte, signed, signed, signed,
                               3xu32, 3xu32, signed
  100e0008 Knockback           140d20090: split64, 3xu32, u32, u32, signed, signed, byte, byte
Nothing here prints entity keys or payload bytes.
"""
import collections
import os
import sys
from dataclasses import dataclass

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [HERE, os.path.join(HERE, "..", "server")]
import interest
import kcodec

IRRELEVANT = bytes.fromhex("10030003")


@dataclass(frozen=True)
class EntityIrrelevant:
    i32_9c: int
    entity_key: int
    i32_a8: int
    u32_ac: int

    def encode(self):
        return (IRRELEVANT + kcodec.signed(self.i32_9c) + interest.split64(self.entity_key)
                + kcodec.signed(self.i32_a8) + kcodec.unsigned(self.u32_ac))


def read_irrelevant(data, at):
    at += 4
    a, at = kcodec.read_signed(data, at)
    entity, at = interest.read_split64(data, at)
    b, at = kcodec.read_signed(data, at)
    c, at = kcodec.read_unsigned(data, at)
    return EntityIrrelevant(a, entity, b, c), at


import struct

ANIMATION, DEACTIVATE, KNOCKBACK = (bytes.fromhex(h) for h in ("1003000c", "100e0011", "100e0008"))
INTERACTION_BEGIN, INTERACTION_DONE = (bytes.fromhex(h) for h in ("100e00e3", "100e00e6"))      # target, player, animation ...


@dataclass(frozen=True)
class Nested:
    """A nested command read field by field; `fields` holds the values in order."""
    header: bytes
    fields: tuple

    def encode(self):
        out = [self.header]
        for kind, value in zip(SCHEMAS[self.header], self.fields):
            if kind == 'signed':
                out.append(kcodec.signed(value))
            elif kind == 'unsigned':
                out.append(kcodec.unsigned(value))
            elif kind == 'split64':
                out.append(interest.split64(value))
            elif kind == 'u32':
                out.append(struct.pack('>I', value))
            elif kind == 'vec3':
                out.append(struct.pack('>fff', *value))
            elif kind == 'byte':
                out.append(bytes((value,)))
            elif kind == 'string':
                out.append(kcodec.unsigned(len(value)) + value)
        return b''.join(out)

    @property
    def entity_key(self):
        return next(v for kind, v in zip(SCHEMAS[self.header], self.fields) if kind == "split64")


SCHEMAS = {
    ANIMATION: ("string", "string", "split64", "signed", "signed", "byte"),
    DEACTIVATE: ("split64", "u32", "byte", "byte", "signed", "signed", "signed", "vec3", "vec3", "signed"),
    KNOCKBACK: ("split64", "vec3", "u32", "u32", "signed", "signed", "byte", "byte"),
    INTERACTION_BEGIN: ("split64", "split64", "string", "string", "string", "signed", "signed", "byte", "byte", "byte", "u32"),
    INTERACTION_DONE: ("split64", "split64", "signed", "u32"),
}


def _read_field(kind, data, at):
    if kind == "signed":
        return kcodec.read_signed(data, at)
    if kind == "unsigned":
        return kcodec.read_unsigned(data, at)
    if kind == "split64":
        return interest.read_split64(data, at)
    if kind == "u32":
        if at + 4 > len(data):
            raise ValueError("truncated u32")
        return struct.unpack_from(">I", data, at)[0], at + 4
    if kind == "vec3":
        if at + 12 > len(data):
            raise ValueError("truncated vector")
        return struct.unpack_from(">fff", data, at), at + 12
    if kind == "byte":
        if at >= len(data):
            raise ValueError("truncated byte")
        return data[at], at + 1
    if kind == "string":
        size, at = kcodec.read_unsigned(data, at)
        if size > 0x1000 or at + size > len(data):
            raise ValueError("invalid string")
        return data[at:at + size], at + size
    raise ValueError(kind)


def read_nested(data, at):
    header = data[at:at + 4]
    at += 4
    values = []
    for kind in SCHEMAS[header]:
        value, at = _read_field(kind, data, at)
        values.append(value)
    return Nested(header, tuple(values)), at


def _readers():
    import managed_fx
    import impact_fx
    import ability
    import cast_reply
    return {
        interest.RELEVANT: interest.read_command,
        interest.DATA: interest.read_command,
        IRRELEVANT: read_irrelevant,
        managed_fx.ADD_HEADER: managed_fx.read_message,
        managed_fx.STOP_HEADER: managed_fx.read_message,
        impact_fx.HEADER: impact_fx.read_message,
        ability.COMBAT_REPORT: ability.read_message,
        bytes.fromhex("100e0010"): cast_reply.read_message,
        **{header: read_nested for header in SCHEMAS},
    }


READERS = None


def _read(body, at):
    """Commands from `at` on, and where reading stopped."""
    out = []
    while at < len(body):
        reader = READERS.get(body[at:at + 4])
        if reader is None:
            break
        try:
            command, at = reader(body, at)
        except (ValueError, IndexError, KeyError):
            break
        out.append(command)
    return out, at


def read_frame(frame_message):
    """(commands, complete): every decodable nested command, in order.

    A command nobody has decoded yet is left out: reading goes on at
    the first place after it from which known commands follow each other up to the end, or up to the next
    unknown one after at least two of them. `complete` says that nothing was left out.
    """
    global READERS
    if READERS is None:
        READERS = _readers()
    body, _ = interest._read_blob(frame_message, 4)
    out, at = _read(body, 0)
    complete = at == len(body)
    while at < len(body):
        for start in range(at + 4, len(body) - 3):
            if body[start] == 0x10 and body[start:start + 4] in READERS:
                more, end = _read(body, start)
                if more and (end == len(body) or len(more) > 1 and body[end] == 0x10):
                    break
        else:
            break
        out.extend(more)
        at = end
    return out, complete


def events(messages_in_order):
    """Yield (message index, command) for every nested command in S>C frames."""
    for index, (direction, plain) in enumerate(messages_in_order):
        if direction == "S>C" and plain[:4] == interest.FRAME:
            commands, _ = read_frame(plain)
            for command in commands:
                yield index, command


if __name__ == "__main__":
    import login_replay as L
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    kinds, frames, incomplete, stopped = collections.Counter(), 0, 0, collections.Counter()
    for direction, plain in L.flow(sys.argv[1], sys.argv[2]):
        if direction != "S>C" or plain[:4] != interest.FRAME:
            continue
        frames += 1
        commands, complete = read_frame(plain)
        for command in commands:
            kinds[type(command).__name__] += 1
        if not complete:
            incomplete += 1
            body, _ = interest._read_blob(plain, 4)
            # header where decoding stopped
            at, ok = 0, True
            for command in commands:
                pass
            stopped[len(commands)] += 1
    print(f"{frames} frames, {incomplete} not fully decoded")
    for name, count in kinds.most_common():
        print(f"  {name}: {count}")
