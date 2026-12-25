"""Talks to the version of the game the player has.

Everything in this server (recordings, message builders, message numbers) is in the format of the client of
October 1, 2026. Game updates change some messages. Every message passes here on its way out and in, so nothing
else needs to know. What changed is found with tools/wirediff.py and tools/clientdiff.py.

December 1, 2026:
  - messages 100e0257 and up got new numbers;
  - three on/off fields were put in the middle of entity interfaces 5 and 6, so the fields after them moved up;
  - a few messages have extra fields at the end of a part.
"""
import functools
import os
import struct

import dccrypt
import interest
import kcodec

FRAME, ADD_FX = interest.FRAME, bytes.fromhex('10030007')
JOIN, CONFIGURATION, DAILY_REWARDS = (bytes.fromhex(h) for h in ('100e0005', '100e01f5', '100e023f'))
EVENTS = bytes.fromhex('100e0257')          # the event list; its new layout isn't known, and the game does without
RELEVANT = (interest.RELEVANT, bytes.fromhex('10050003'))
DATA = (interest.DATA, bytes.fromhex('10050002'))
NOBODY = interest.split64((1 << 64) - 1)
NEW_SETTINGS = struct.pack('>IBBBB', 0, 0, 0, 0, 0)
MOVED_FIELDS = {5: 61, 6: 3}                # interface -> the first field that moved up by three


@functools.cache
def december():
    """Whether the game is from December 2026 or later: only then it knows message 100e0277."""
    with open(os.environ.get('DCUO_GAME_EXE') or dccrypt.BINARY, 'rb') as f:
        return b'\xb8\x77\x02\x0e\x10\xc3' in f.read()


def _new_number(number):
    return number + (0 if number < 0x257 else 12 if number <= 0x25c else 14)


NUMBERS = {bytes.fromhex(f'100e{n:04x}'): bytes.fromhex(f'100e{_new_number(n):04x}') for n in range(0x257, 0x26a)}
OLD_NUMBERS = {new: old for old, new in NUMBERS.items()}


@functools.lru_cache(4096)
def component(interface, payload):
    """An entity component with its fields renumbered."""
    first = MOVED_FIELDS.get(interface)
    if first is None or not payload or not payload[0]:
        return payload
    import avatar_components
    import components
    value = avatar_components.decode(interface, payload)
    out = [payload[:1]]
    for p in value.properties:
        schema = avatar_components._schema(interface, p.index)
        out.append(bytes((p.index + 3 * (p.index >= first),)) + avatar_components._encode(schema, p.value))
    return b''.join(out)


def _command(command):
    """One command, as bytes, in the player's format."""
    if isinstance(command, interest.EntityRelevant):
        parts = tuple((i, component(i, payload)) for i, payload in command.components)
        return type(command)(command.i32_9c, command.entity_key, parts, command.u32_d0).encode()
    if isinstance(command, interest.InterestData):
        return type(command)(command.entity_key, command.interface_id, component(command.interface_id, command.payload)).encode()
    data = command.encode()
    return data + NOBODY if data[:4] == ADD_FX else data


CHANGED = (interest.RELEVANT, interest.DATA, ADD_FX)      # the commands inside a frame that need translating


def _read(body, at):
    """(command, end) of a command that needs translating, or None if there isn't a whole one here."""
    import managed_fx
    try:
        reader = managed_fx.read_message if body[at:at + 4] == ADD_FX else interest.read_command
        command, end = reader(body, at)
    except (ValueError, IndexError, KeyError):
        return None
    follows = end == len(body) or body[end:end + 3] in (b'\x10\x03\x00', b'\x10\x0e\x00', b'\x10\x0e\x01', b'\x10\x0e\x02')
    return (command, end) if follows else None


@functools.lru_cache(512)
def _frame(message):
    """A frame is commands one after another without lengths. All but the changed ones are kept byte for byte."""
    body, _ = interest._read_blob(message, 4)
    out, kept, at = [], 0, 0
    while True:
        at = min((i for i in (body.find(kind, at) for kind in CHANGED) if i >= 0), default=-1)
        if at < 0:
            break
        found = _read(body, at)
        if found is None:
            at += 1
            continue
        out += [body[kept:at], _command(found[0])]
        kept = at = found[1]
    return FRAME + interest._blob(b''.join(out) + body[kept:])


def outgoing(message):
    """A message for the player's version of the game, or None when it has to be left out."""
    if not december():
        return message
    kind = message[:4]
    if kind == FRAME:
        return _frame(message)
    if kind == EVENTS:
        return None
    if kind in NUMBERS:
        return NUMBERS[kind] + message[4:]
    if kind in RELEVANT or kind in DATA:
        command, at = interest.read_command((interest.RELEVANT if kind in RELEVANT else interest.DATA) + message[4:])
        return kind + _command(command)[4:]
    if kind == ADD_FX:
        return message + NOBODY
    if kind == CONFIGURATION:
        return message + NEW_SETTINGS
    if kind == DAILY_REWARDS:
        return message + kcodec.unsigned(0)
    if kind == JOIN:
        import join
        value = join.read_join_response(message)
        tail = kcodec.unsigned(len(value.raw_234)) + value.raw_234 + kcodec.unsigned(value.u32_250)
        if not message.endswith(tail):
            raise ValueError('unexpected end of JoinResponse')
        return message[:-len(tail)] + NEW_SETTINGS + tail
    return message


def incoming(message):
    """A message from the player, with the numbers this server knows."""
    if december() and message[:4] in OLD_NUMBERS:
        return OLD_NUMBERS[message[:4]] + message[4:]
    return message
