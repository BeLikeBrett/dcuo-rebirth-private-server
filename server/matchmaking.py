"""Matchmaking (CmdMM, group 2a) messages recovered from the client's serializers.

Schemas were read from the serializer functions found with tools/msgclass.py
and checked against the one queue request the client sent to the local stub.
Field names are object offsets and wire types; meanings in comments are
inferences from that single observation and the UI.

    102a0005 queue request   (client)  serializer 140e9b240 -> 1411bb740
    102a0006 queue response  (server)  serializer 140e9b3a0
    102a0015 TicketUpdatedNotification serializer 140f360d0 -> 1411bba00

Primitives: 140a3a8c0 compact i32, 14118a290 BE u32, 141189ff0 u8,
141187a00 BE u64, 141189f60 split64 (two compact i32, high then low),
140a42c50 [u32], 140c27a00 [u64], 140f60600 [(u64, u32)],
1412044f0 [(u64, u32, u32)], 140b8ec90 [(u32, u32)], 14118a470 BE i32 seconds
relative to the receiver's clock. Every collection has a compact count.
"""
from dataclasses import dataclass, field
import struct

import kcodec
from interest import split64

QUEUE_REQUEST = bytes.fromhex("102a0005")
QUEUE_RESPONSE = bytes.fromhex("102a0006")
TICKET_UPDATED = bytes.fromhex("102a0015")
LIMIT = 0x100000


def _u32s(values):
    return kcodec.unsigned(len(values)) + b"".join(struct.pack(">I", v) for v in values)


def _read_u32s(data, at):
    count, at = kcodec.read_unsigned(data, at)
    if count > LIMIT or at + 4 * count > len(data):
        raise ValueError("u32 collection out of bounds")
    return struct.unpack_from(f">{count}I", data, at), at + 4 * count


@dataclass(frozen=True)
class QueueRequest:
    i32_0: int                      # 0 in the observed request
    u32s_4: tuple                   # scenario ids (inferred: matches the selected entry)
    u32s_2c: tuple                  # run ids within the scenario (inferred)
    u32_54: int
    u8s_58: tuple                   # five flags; observed 0,1,1,1,1

    def encode(self):
        return (QUEUE_REQUEST + kcodec.signed(self.i32_0) + _u32s(self.u32s_4)
                + _u32s(self.u32s_2c) + struct.pack(">I", self.u32_54) + bytes(self.u8s_58))


def decode_queue_request(data):
    if data[:4] != QUEUE_REQUEST:
        raise ValueError("not a queue request")
    i32_0, at = kcodec.read_signed(data, 4)
    first, at = _read_u32s(data, at)
    second, at = _read_u32s(data, at)
    if at + 9 != len(data):
        raise ValueError("queue request has an unexpected length")
    return QueueRequest(i32_0, first, second, struct.unpack_from(">I", data, at)[0],
                        tuple(data[at + 4:at + 9]))


def queue_response(u64_9c, u32_a4):
    """BE u64 then BE u32. Which is the ticket id and which the result is not established."""
    return QUEUE_RESPONSE + struct.pack(">QI", u64_9c, u32_a4)


@dataclass(frozen=True)
class Ticket:
    u32_0: int = 0
    i32_4: int = 0
    split64_8: int = 0
    u32s_10: tuple = ()             # same element type as the request's first list
    u32s_38: tuple = ()             # same element type as the request's second list
    u64s_60: tuple = ()
    u64s_88: tuple = ()
    pairs_b0: tuple = ()            # (u64, u32)
    pairs_d8: tuple = ()            # (u64, u32)
    triples_100: tuple = ()         # (u64, u32, u32)
    pairs_128: tuple = ()           # (u64, u32)
    pairs_150: tuple = ()           # (u32, u32)
    time_178: int = 0               # seconds relative to now
    u32_17c: int = 0
    u8s_180: tuple = (0,) * 9

    def encode(self):
        def many(fmt, items):
            return kcodec.unsigned(len(items)) + b"".join(struct.pack(fmt, *i) for i in items)

        return (struct.pack(">I", self.u32_0) + kcodec.signed(self.i32_4)
                + split64(self.split64_8) + _u32s(self.u32s_10) + _u32s(self.u32s_38)
                + many(">Q", [(v,) for v in self.u64s_60]) + many(">Q", [(v,) for v in self.u64s_88])
                + many(">QI", self.pairs_b0) + many(">QI", self.pairs_d8)
                + many(">QII", self.triples_100) + many(">QI", self.pairs_128)
                + many(">II", self.pairs_150) + struct.pack(">iI", self.time_178, self.u32_17c)
                + bytes(self.u8s_180))


def ticket_updated(ticket, u8_228=0):
    if len(ticket.u8s_180) != 9:
        raise ValueError("ticket needs nine trailing bytes")
    return TICKET_UPDATED + ticket.encode() + bytes([u8_228])


READY_UP = bytes.fromhex("102a000f")              # client: ready (ticket id + flags)
GROUP_REQUEST = bytes.fromhex("102a000b")         # client: sent right after a ticket appears
GROUP_UPDATED = bytes.fromhex("102a001a")
ENTER_INSTANCE = bytes.fromhex("102a0020")        # server: confirm entering the instance


class RecordedQueue:
    """The one queue-to-instance conversation in a capture, replayed by step.

    Server pushes cannot be attributed to requests by position (the client
    sends state updates constantly), so the steps are tied explicitly, in the
    order observed on the live game 2026-10-08:

        queue request  -> ticket update
        102a000b       -> ticket update + group data
        ready up       -> ticket update + EnterInstanceConfirmationRequest

    The accept (102a0021) is a zone exit and is handled by the zone director.
    Only the recorded scenario can be queued this way.
    """

    def __init__(self, messages_in_order):
        self.request = next((p for d, p in messages_in_order
                             if d == "C>S" and p[:4] == QUEUE_REQUEST), None)
        pushes = [p for d, p in messages_in_order if d == "S>C"]
        self.tickets = [p for p in pushes if p[:4] == TICKET_UPDATED]
        self.group = [p for p in pushes if p[:4] == GROUP_UPDATED]
        self.confirm = [p for p in pushes if p[:4] == ENTER_INSTANCE]

    def usable(self):
        return self.request is not None and len(self.tickets) >= 3 and bool(self.confirm)

    def handlers(self):
        return {QUEUE_REQUEST: self.on_queue, GROUP_REQUEST: self.on_group, READY_UP: self.on_ready}

    def on_queue(self, conn, request, bucket):
        if request != self.request:
            return None                      # a scenario that was not recorded
        conn.queue_step = 1
        return [self.tickets[0]]

    def on_group(self, conn, request, bucket):
        if getattr(conn, "queue_step", 0) != 1:
            return None
        conn.queue_step = 2
        return [self.tickets[1]] + self.group[:1]

    def on_ready(self, conn, request, bucket):
        if getattr(conn, "queue_step", 0) not in (1, 2):
            return None
        conn.queue_step = 3
        return [self.tickets[2], self.confirm[0]]
