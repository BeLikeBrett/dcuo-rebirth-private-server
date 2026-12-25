"""Incrementally follow one SOE/UdpLibrary flow in a growing pcap.

Unlike soe.reassemble(), this keeps transport state and only parses records
appended since the previous poll.  It is intended for private live-capture
automation where repeatedly reparsing a growing pcap is too expensive.
"""
from __future__ import annotations

import os
import socket
import struct
from pathlib import Path

import pcap
import soe


class GrowingFlow:
    """Incremental reliable-channel state for one remote peer."""

    def __init__(self, path, remote):
        self.path = Path(path)
        host, sep, port = remote.rpartition(':')
        if not sep:
            host, port = remote, None
        try:
            if socket.inet_ntoa(socket.inet_aton(host)) != host:
                raise ValueError('noncanonical IPv4')
            self.remote_port = None if port is None else int(port)
            if self.remote_port is not None and not 0 < self.remote_port <= 65535:
                raise ValueError('invalid port')
        except (OSError, ValueError):
            raise ValueError('remote must be an IPv4 address with optional port') from None
        self.remote_ip = host
        self.chans = {"C>S": soe.Channel(), "S>C": soe.Channel()}
        self.code = None
        self.offset = 24
        self._read_header()
        self.poll()

    def _read_header(self):
        with self.path.open("rb") as f:
            magic = f.read(4)
            value = struct.unpack("<I", magic)[0] if len(magic) == 4 else None
            if value not in (0xA1B2C3D4, 0xA1B23C4D):
                raise ValueError("not a supported little-endian pcap")
            self.nano = value == 0xA1B23C4D
            f.read(16)
            raw = f.read(4)
            if len(raw) != 4:
                raise ValueError("truncated pcap header")
            self.link = struct.unpack("<I", raw)[0]
            if self.link not in (pcap.LINK_ETH, pcap.LINK_SLL, pcap.LINK_SLL2):
                raise ValueError("unsupported pcap link type")

    def _udp(self, data):
        if self.link == pcap.LINK_SLL2:
            if len(data) < 40 or struct.unpack(">H", data[:2])[0] != 0x0800:
                return None
            ip = data[20:]
        elif self.link == pcap.LINK_SLL:
            if len(data) < 36 or struct.unpack(">H", data[14:16])[0] != 0x0800:
                return None
            ip = data[16:]
        else:
            if len(data) < 34 or struct.unpack(">H", data[12:14])[0] != 0x0800:
                return None
            ip = data[14:]
        if len(ip) < 20 or ip[9] != 17:
            return None
        if ip[0] >> 4 != 4:
            return None
        ihl = (ip[0] & 15) * 4
        total = struct.unpack(">H", ip[2:4])[0]
        if ihl < 20 or total < ihl + 8 or total > len(ip):
            return None
        # Fragmented UDP cannot be decoded as an independent datagram.
        if int.from_bytes(ip[6:8], "big") & 0x3fff:
            return None
        l4 = ip[ihl:total]
        udp_length = int.from_bytes(l4[4:6], "big")
        if udp_length < 8 or udp_length > len(l4):
            return None
        src = socket.inet_ntoa(ip[12:16])
        dst = socket.inet_ntoa(ip[16:20])
        sport, dport = struct.unpack(">HH", l4[:4])
        return src, sport, dst, dport, l4[8:]

    def _feed_record(self, ts, data):
        packet = self._udp(data)
        if packet is None:
            return
        src, sport, dst, dport, payload = packet
        if dst == self.remote_ip and (self.remote_port is None or dport == self.remote_port):
            direction = "C>S"
        elif src == self.remote_ip and (self.remote_port is None or sport == self.remote_port):
            direction = "S>C"
        else:
            return
        for raw in soe.raw_packets(payload):
            if len(raw) < 2:
                continue
            kind = int.from_bytes(raw[:2], "big")
            if kind == 0x01 and direction == "C>S" and len(raw) >= 10 and raw[6:10] != self.code:
                if self.code is not None:
                    for name in self.chans:
                        fresh = soe.Channel()
                        fresh.messages = self.chans[name].messages
                        self.chans[name] = fresh
                self.code = raw[6:10]
            if kind in (0x09, 0x0D) and len(raw) >= 4:
                self.chans[direction].feed(ts, kind, int.from_bytes(raw[2:4], "big"), raw[4:])

    def poll(self):
        """Consume every complete pcap record currently appended to the file."""
        consumed = 0
        with self.path.open("rb") as f:
            f.seek(self.offset)
            while True:
                start = f.tell()
                hdr = f.read(16)
                if not hdr:
                    break
                if len(hdr) != 16:
                    f.seek(start)
                    break
                sec, frac, caplen, _ = struct.unpack("<IIII", hdr)
                data = f.read(caplen)
                if len(data) != caplen:
                    f.seek(start)
                    break
                ts = sec + frac / (1e9 if self.nano else 1e6)
                self._feed_record(ts, data)
                consumed += 1
            self.offset = f.tell()
        return consumed

    def plain_messages(self, direction):
        """Return decryptable application messages for one direction."""
        self.poll()
        out = []
        for ts, cipher in self.chans[direction].messages:
            plain = soe.plain(cipher)
            if plain is not None:
                out.append((ts, plain))
        return out

    def latest(self, direction, header=None):
        """Return the newest decryptable message, optionally matching header."""
        self.poll()
        for ts, cipher in reversed(self.chans[direction].messages):
            plain = soe.plain(cipher)
            if plain is not None and (header is None or plain.startswith(header)):
                return ts, plain
        return None
