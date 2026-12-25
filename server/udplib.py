"""Server side of the UdpLibrary transport as the 2026-10-01 DCUO client speaks it.

Everything here is from the live capture described in docs/findings.md:
protocol version 3, max raw packet 512, no CRC, no transport encryption, one
reliable channel. Only what the login flow needs is implemented.
"""
import collections
import os
import struct
import time

MAX_RAW = 512
PROTOCOL_VERSION = 3
WINDOW = 48            # reliable packets in flight at once
RESEND_AFTER = 0.3     # seconds
SUPERSEDE_IDLE = 10.0   # seconds of silence before a new connect replaces an old peer

CONNECT, CONFIRM, MULTI, TERMINATE, KEEPALIVE = 1, 2, 3, 5, 6
CLOCK_SYNC, CLOCK_REFLECT, RELIABLE, FRAGMENT, ACK_ONE, ACK_ALL = 7, 8, 9, 0x0d, 0x11, 0x15


def unwrap_sequence(wire, reference):
    """Map a wire u16 to the nearest absolute sequence around reference.

    The reliable window is much smaller than half the 16-bit sequence space.
    Queued but unsent packets must not be used as the ACK reference.
    """
    return reference + ((wire - reference + 0x8000) & 0xffff) - 0x8000


def read_len(buf, at):
    n = buf[at]
    if n != 0xff:
        return n, at + 1
    if buf[at + 1:at + 3] == b"\xff\xff":
        return int.from_bytes(buf[at + 3:at + 7], "big"), at + 7
    return int.from_bytes(buf[at + 1:at + 3], "big"), at + 3


def split_lengths(body):
    at = 0
    while at < len(body):
        n, at = read_len(body, at)
        yield body[at:at + n]
        at += n


def parse_connect(pkt):
    """-> (version, connect code, max raw packet size, string) or None."""
    if len(pkt) < 14 or pkt[:2] != b"\x00\x01":
        return None
    version, code, max_raw = struct.unpack(">III", pkt[2:14])
    return version, code, max_raw, pkt[14:].split(b"\0")[0]


class Connection:
    def __init__(self, send, connect_code, on_message, on_close):
        self._send, self.connect_code = send, connect_code
        self.on_message, self.on_close = on_message, on_close
        self.encrypt_code = int.from_bytes(os.urandom(4), "big")
        self.started = time.monotonic()
        self.sent = self.received = 0
        self.last_received = self.started
        self.in_next, self.in_pending = 0, {}
        self.frag, self.frag_total = None, 0
        self.out_seq, self.out_queue, self.unacked = 0, collections.deque(), {}
        self.last_sent_seq = -1
        self.closed = False

    # --- raw ---------------------------------------------------------------
    def raw(self, pkt):
        self.sent += 1
        self._send(pkt)

    def confirm(self):
        # type, connect code, encrypt code, crc bytes, 2 encrypt methods, max raw, version
        self.raw(struct.pack(">HIIB2sII", CONFIRM, self.connect_code, self.encrypt_code,
                             0, b"\0\0", MAX_RAW, PROTOCOL_VERSION))

    def handle(self, pkt):
        self.received += 1
        self.last_received = time.monotonic()
        self._packet(pkt)

    def _packet(self, pkt):
        kind = int.from_bytes(pkt[:2], "big")
        if kind == MULTI:
            for sub in split_lengths(pkt[2:]):
                self._packet(sub)
        elif kind == CLOCK_SYNC and len(pkt) >= 40:
            tick = pkt[2:4]
            client_sent, client_recv = struct.unpack(">QQ", pkt[24:40])
            now = int((time.monotonic() - self.started) * 1000) & 0xffffffff
            self.raw(struct.pack(">H2sIQQQQ", CLOCK_REFLECT, tick, now, client_sent,
                                 client_recv, self.sent + 1, self.received))
        elif kind in (RELIABLE, FRAGMENT):
            self._reliable(kind, int.from_bytes(pkt[2:4], "big"), pkt[4:])
        elif kind == ACK_ALL:
            seq = unwrap_sequence(int.from_bytes(pkt[2:4], "big"), self.last_sent_seq)
            for s in [s for s in self.unacked if s <= seq]:
                del self.unacked[s]
            self.pump()
        elif kind == ACK_ONE:
            seq = unwrap_sequence(int.from_bytes(pkt[2:4], "big"), self.last_sent_seq)
            self.unacked.pop(seq, None)
            self.pump()
        elif kind == TERMINATE:
            self.raw(pkt)          # the live server echoes the terminate packet
            self.closed = True
            self.on_close(self, int.from_bytes(pkt[6:8], "big"))

    # --- reliable receive --------------------------------------------------
    def _reliable(self, kind, seq, body):
        seq = unwrap_sequence(seq, self.in_next)
        if seq >= self.in_next and seq not in self.in_pending:
            self.in_pending[seq] = (kind, body)
        while self.in_next in self.in_pending:
            kind, body = self.in_pending.pop(self.in_next)
            self.in_next += 1
            if kind == RELIABLE:
                self._deliver(body)
            elif self.frag is None:
                self.frag_total = int.from_bytes(body[:4], "big")
                self.frag = bytearray(body[4:])
            else:
                self.frag += body
            if self.frag is not None and len(self.frag) >= self.frag_total:
                data, self.frag = bytes(self.frag), None
                self._deliver(data)
        if self.in_next:
            self.raw(struct.pack(">HH", ACK_ALL, (self.in_next - 1) & 0xffff))

    def _deliver(self, data):
        msgs = split_lengths(data[2:]) if data[:2] == b"\x00\x19" else [data]
        for msg in msgs:
            if len(msg) % 16 == 1 and msg[0] == 0:
                msg = msg[1:]
            self.on_message(self, msg)

    # --- reliable send -----------------------------------------------------
    def send(self, payload):
        """Queue one application message (already encrypted) on the reliable channel."""
        if payload[:1] == b"\0":
            payload = b"\0" + payload
        if len(payload) + 4 <= MAX_RAW:
            self._queue(RELIABLE, payload)
        else:
            first = MAX_RAW - 8
            self._queue(FRAGMENT, struct.pack(">I", len(payload)) + payload[:first])
            for at in range(first, len(payload), MAX_RAW - 4):
                self._queue(FRAGMENT, payload[at:at + MAX_RAW - 4])
        self.pump()

    def _queue(self, kind, body):
        self.out_queue.append((self.out_seq, struct.pack(">HH", kind, self.out_seq & 0xffff) + body))
        self.out_seq += 1

    def pump(self):
        now = time.monotonic()
        while self.out_queue and len(self.unacked) < WINDOW:
            seq, pkt = self.out_queue.popleft()
            self.unacked[seq] = [pkt, now]
            self.last_sent_seq = seq
            self.raw(pkt)

    def tick(self):
        now = time.monotonic()
        for entry in self.unacked.values():
            if now - entry[1] > RESEND_AFTER:
                entry[1] = now
                self.raw(entry[0])
        self.pump()
