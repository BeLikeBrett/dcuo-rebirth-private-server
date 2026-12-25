#!/usr/bin/env python3
"""Summarise a capture without dumping it: flows, then selected packets.

    pcap.py FILE flows                      # one line per (local, remote, proto)
    pcap.py FILE sizes  REMOTE_IP           # payload-length histogram per direction
    pcap.py FILE head   REMOTE_IP [N]       # first N packets each way, hexdump
    pcap.py FILE prefix REMOTE_IP [K]       # histogram of the first K payload bytes
    pcap.py FILE dump   REMOTE_IP A B       # packets number A..B of that flow

REMOTE_IP may be a prefix ("64.37.173.") and may carry ":port".

Secrets: every line of captures/data/secrets*.txt is treated as NAME=VALUE. Any
VALUE found in a payload (ASCII or UTF-16LE) is masked in the hexdump and
reported by name and offset only, so output is safe to paste into notes.
"""
import collections
import glob
import os
import socket
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
LINK_SLL2, LINK_SLL, LINK_ETH = 276, 113, 1


def secrets():
    out = []
    roots = [os.path.join(HERE, "..", "captures"),
             os.path.join(HERE, "..", "captures", "data")]
    for path in [p for r in roots for p in glob.glob(os.path.join(r, "secrets*.txt"))]:
        for line in open(path):
            name, _, value = line.strip().partition("=")
            if len(value) >= 6:
                name = name.lstrip("-")
                out.append((name, value.encode()))
                out.append((name + "/utf16", value.encode("utf-16-le")))
    return out


def packets(path):
    """Yield (ts, proto, src, sport, dst, dport, payload). IPv4 UDP/TCP only."""
    with open(path, "rb") as f:
        magic, = struct.unpack("<I", f.read(4))
        if magic not in (0xa1b2c3d4, 0xa1b23c4d):
            sys.exit("not a little-endian pcap file")
        nano = magic == 0xa1b23c4d
        f.read(16)
        link, = struct.unpack("<I", f.read(4))
        while hdr := f.read(16):
            sec, frac, caplen, _ = struct.unpack("<IIII", hdr)
            data = f.read(caplen)
            ts = sec + frac / (1e9 if nano else 1e6)
            if link == LINK_SLL2:
                ethertype, ip = struct.unpack(">H", data[:2])[0], data[20:]
            elif link == LINK_SLL:
                ethertype, ip = struct.unpack(">H", data[14:16])[0], data[16:]
            elif link == LINK_ETH:
                ethertype, ip = struct.unpack(">H", data[12:14])[0], data[14:]
            else:
                sys.exit(f"unsupported link type {link}")
            if ethertype != 0x0800 or len(ip) < 20:
                continue
            ihl, proto = (ip[0] & 15) * 4, ip[9]
            total = struct.unpack(">H", ip[2:4])[0]
            src, dst = socket.inet_ntoa(ip[12:16]), socket.inet_ntoa(ip[16:20])
            l4 = ip[ihl:total]
            if proto == 17 and len(l4) >= 8:
                sport, dport = struct.unpack(">HH", l4[:4])
                yield ts, "udp", src, sport, dst, dport, l4[8:]
            elif proto == 6 and len(l4) >= 20:
                sport, dport = struct.unpack(">HH", l4[:4])
                yield ts, "tcp", src, sport, dst, dport, l4[(l4[12] >> 4) * 4:]


def is_local(ip):
    return ip.startswith(("192.168.", "10.", "127."))


def flow_packets(path, remote):
    """Packets to/from `remote`, as (ts, 'C>S'|'S>C', remote 'ip:port', payload)."""
    for ts, proto, src, sport, dst, dport, payload in packets(path):
        a, b = f"{src}:{sport}", f"{dst}:{dport}"
        if b.startswith(remote) or (":" not in remote and dst.startswith(remote)):
            yield ts, "C>S", b, payload
        elif a.startswith(remote) or (":" not in remote and src.startswith(remote)):
            yield ts, "S>C", a, payload


def mask(payload, known):
    """Return (masked payload, notes) with every known secret blanked out."""
    buf, notes = bytearray(payload), []
    for name, value in known:
        start = 0
        while (at := payload.find(value, start)) >= 0:
            buf[at:at + len(value)] = b"\xff" * len(value)
            notes.append(f"    !! {name} in clear at offset {at:#x}, {len(value)} bytes (masked as ff)")
            start = at + len(value)
    return bytes(buf), notes


def hexdump(data, limit=96, width=16):
    lines = []
    for off in range(0, min(len(data), limit), width):
        chunk = data[off:off + width]
        hexes = " ".join(f"{b:02x}" for b in chunk)
        text = "".join(chr(b) if 32 <= b < 127 else "." for b in chunk)
        lines.append(f"    {off:04x}  {hexes:<{width * 3}} {text}")
    if len(data) > limit:
        lines.append(f"    … {len(data) - limit} more bytes")
    return "\n".join(lines)


def show(index, t0, ts, direction, peer, payload, known, limit=96):
    masked, notes = mask(payload, known)
    print(f"#{index} +{ts - t0:8.3f}s {direction} {peer} len={len(payload)}")
    print(hexdump(masked, limit))
    for note in notes:
        print(note)


def main(argv):
    if len(argv) < 3:
        sys.exit(__doc__)
    path, cmd, args = argv[1], argv[2], argv[3:]
    known = secrets()

    if cmd == "flows":
        flows = collections.OrderedDict()
        t0 = None
        for ts, proto, src, sport, dst, dport, payload in packets(path):
            t0 = ts if t0 is None else t0
            if is_local(src) and not is_local(dst):
                key, out = (proto, sport, f"{dst}:{dport}"), True
            elif is_local(dst) and not is_local(src):
                key, out = (proto, dport, f"{src}:{sport}"), False
            else:
                continue
            f = flows.setdefault(key, [ts - t0, ts - t0, 0, 0, 0, 0])
            f[1] = ts - t0
            f[2 if out else 3] += 1
            f[4 if out else 5] += len(payload)
        print("proto lport remote                 first     last    out/in pkts   out/in bytes")
        for (proto, lport, remote), f in flows.items():
            print(f"{proto:5} {lport:5} {remote:22} {f[0]:7.2f}s {f[1]:7.2f}s "
                  f"{f[2]:6}/{f[3]:<6} {f[4]:8}/{f[5]}")
        return

    remote = args[0]
    flow = list(flow_packets(path, remote))
    if not flow:
        sys.exit(f"no packets for {remote}")
    t0 = flow[0][0]

    if cmd == "sizes":
        hist = collections.Counter((d, len(p)) for _, d, _, p in flow)
        for (d, n), count in sorted(hist.items()):
            print(f"{d} len={n:5} x{count}")
    elif cmd == "prefix":
        k = int(args[1]) if len(args) > 1 else 2
        hist = collections.Counter((d, p[:k].hex()) for _, d, _, p in flow)
        for (d, pre), count in sorted(hist.items(), key=lambda kv: (kv[0][0], -kv[1])):
            print(f"{d} {pre} x{count}")
    elif cmd == "head":
        n = int(args[1]) if len(args) > 1 else 4
        seen = collections.Counter()
        for i, (ts, d, peer, p) in enumerate(flow):
            if seen[d] < n:
                seen[d] += 1
                show(i, t0, ts, d, peer, p, known)
    elif cmd == "dump":
        a, b = int(args[1]), int(args[2])
        limit = int(args[3]) if len(args) > 3 else 96
        for i, (ts, d, peer, p) in enumerate(flow[a:b + 1], a):
            show(i, t0, ts, d, peer, p, known, limit)
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv)
