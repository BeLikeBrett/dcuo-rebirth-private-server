#!/usr/bin/env python3
"""Reassemble the application messages carried by a UdpLibrary flow in a capture.

    soe.py FILE REMOTE msgs [N]     # first N application messages (all if omitted)
    soe.py FILE REMOTE types        # histogram of the 4-byte message type header
    soe.py FILE REMOTE stats        # packet-type counts and message-length summary

Assumes what docs/findings.md records for this build: 2-byte big-endian packet
type, no CRC trailer, no transport compression/encryption (the session reply
said crcBytes=0, encrypt methods 0/0). Packet types handled:

    0x01 connect  0x02 confirm  0x03 multi  0x05 terminate  0x06 keep-alive
    0x07/0x08 clock sync  0x09 reliable data  0x0d reliable fragment
    0x11 ack (single/out-of-order)  0x15 ack-all

Reliable payloads starting 00 19 are a group of length-prefixed messages.
A message whose ciphertext starts with 00 is sent with one extra 00 in front
(seen as length 16n+1); that byte is dropped here.

Messages are decrypted with tools/dccrypt.py and unpadded. Only the first
bytes (the message type header) are printed, never the body: bodies hold
session ids, account ids and tickets.
"""
import collections
import os
import sys

import dccrypt
import pcap

NAMES = {1: "connect", 2: "confirm", 3: "multi", 5: "terminate", 6: "keepalive",
         7: "clocksync", 8: "clockreflect", 9: "reliable", 0x0d: "fragment",
         0x11: "ack1", 0x15: "ackall"}


def read_len(buf, at):
    """Variable length prefix: 1 byte, or ff + 2 bytes, or ff ff ff + 4 bytes."""
    n = buf[at]
    if n != 0xff:
        return n, at + 1
    if buf[at + 1:at + 3] == b"\xff\xff":
        return int.from_bytes(buf[at + 3:at + 7], "big"), at + 7
    return int.from_bytes(buf[at + 1:at + 3], "big"), at + 3


def split_multi(body):
    at = 0
    while at < len(body):
        n, at = read_len(body, at)
        yield body[at:at + n]
        at += n


def raw_packets(payload):
    """Expand multi packets into the packets they carry."""
    if payload[:2] == b"\x00\x03":
        for sub in split_multi(payload[2:]):
            yield from raw_packets(sub)
    else:
        yield payload


def split_group(data):
    if data[:2] != b"\x00\x19":
        yield data
        return
    yield from split_multi(data[2:])


class Channel:
    """One direction of reliable channel 0: orders by sequence, joins fragments."""

    def __init__(self, join=None):
        # join=True (or DCUO_MID_SESSION=1): the recording started mid-session.
        # Start at the first whole message seen (a fragment continuation
        # cannot be framed).
        if join is None:
            join = os.environ.get("DCUO_MID_SESSION") == "1"
        self.pending, self.next_seq = {}, None if join else 0
        self.frag, self.frag_total = None, 0
        self.messages = []          # (timestamp, bytes)
        self.duplicates = 0

    def feed(self, ts, kind, seq, body):
        if self.next_seq is None:
            if kind != 0x09:
                return
            self.next_seq = seq
        # Sequence numbers are 16 bits on the wire; unwrap around next_seq.
        seq += self.next_seq - (self.next_seq & 0xffff)
        if seq < self.next_seq - 0x8000:
            seq += 0x10000
        elif seq > self.next_seq + 0x8000:
            seq -= 0x10000
        if seq < self.next_seq or seq in self.pending:
            self.duplicates += 1
            return
        self.pending[seq] = (ts, kind, body)
        while self.next_seq in self.pending:
            ts, kind, body = self.pending.pop(self.next_seq)
            self.next_seq += 1
            if kind == 0x09:
                self._deliver(ts, body)
            elif self.frag is None:
                self.frag_total = int.from_bytes(body[:4], "big")
                self.frag = bytearray(body[4:])
                self._maybe_done(ts)
            else:
                self.frag += body
                self._maybe_done(ts)

    def _maybe_done(self, ts):
        if len(self.frag) >= self.frag_total:
            data, self.frag = bytes(self.frag), None
            self._deliver(ts, data)

    def _deliver(self, ts, data):
        for msg in split_group(data):
            if len(msg) % 16 == 1 and msg[0] == 0:
                msg = msg[1:]
            self.messages.append((ts, msg))


def reassemble(path, remote):
    """Return (t0, packet-type counts, {'C>S': Channel, 'S>C': Channel}).

    A new connect packet (the client relaunched or reconnected to the same
    address) restarts both reliable streams; the messages of every connection
    are kept, in order, in the returned channels.
    """
    chans = {"C>S": Channel(), "S>C": Channel()}
    kinds = collections.Counter()
    t0, code = None, None
    for ts, direction, _, payload in pcap.flow_packets(path, remote):
        t0 = ts if t0 is None else t0
        for pkt in raw_packets(payload):
            kind = int.from_bytes(pkt[:2], "big")
            kinds[(direction, kind)] += 1
            if kind == 0x01 and direction == "C>S" and pkt[6:10] != code:
                if code is not None:
                    for name in chans:
                        fresh = Channel()
                        fresh.messages = chans[name].messages
                        chans[name] = fresh
                code = pkt[6:10]
            if kind in (0x09, 0x0d):
                chans[direction].feed(ts, kind, int.from_bytes(pkt[2:4], "big"), pkt[4:])
    return t0, kinds, chans


def plain(msg):
    """Decrypt one message and strip its padding (zeros, then a count byte)."""
    if not msg or len(msg) % 16:
        return None
    p = dccrypt.decrypt(msg)
    n = p[-1]
    return p[:-n] if 1 <= n <= 16 and p[-n:-1] == bytes(n - 1) else None


def merged(chans):
    out = [(ts, d, m) for d, c in chans.items() for ts, m in c.messages]
    return sorted(out, key=lambda x: x[0])


def main(argv):
    if len(argv) < 4:
        sys.exit(__doc__)
    path, remote, cmd = argv[1:4]
    t0, kinds, chans = reassemble(path, remote)
    if cmd == "msgs":
        limit = int(argv[4]) if len(argv) > 4 else None
        for i, (ts, d, m) in enumerate(merged(chans)[:limit]):
            p = plain(m)
            head = p[:8].hex(" ") if p is not None else "(not decryptable) " + m[:8].hex(" ")
            size = len(p) if p is not None else len(m)
            print(f"{i:4} +{ts - t0:8.3f}s {d} len={size:6} {head}")
    elif cmd == "types":
        hist = collections.Counter()
        for ts, d, m in merged(chans):
            p = plain(m)
            hist[(d, p[:4].hex(" ") if p is not None else "undecryptable")] += 1
        for (d, head), n in sorted(hist.items(), key=lambda kv: (kv[0][0], -kv[1])):
            print(f"{d} {head} x{n}")
    elif cmd == "stats":
        for (d, kind), n in sorted(kinds.items()):
            print(f"{d} {kind:#04x} {NAMES.get(kind, '?'):12} x{n}")
        for d, c in chans.items():
            sizes = [len(m) for _, m in c.messages]
            aligned = sum(1 for s in sizes if s % 16 == 0)
            print(f"{d}: {len(sizes)} messages, {sum(sizes)} bytes, {aligned} with len%16==0, "
                  f"{c.duplicates} duplicate packets, {len(c.pending)} left out of order, "
                  f"fragment open: {c.frag is not None}")
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv)
