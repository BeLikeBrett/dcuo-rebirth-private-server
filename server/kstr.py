#!/usr/bin/env python3
"""List the length-prefixed string/blob fields in a decrypted group-36/5a message.

Strings/blobs use a compact unsigned byte length. Some common forms:
    len 0..15      -> one byte  0x10 | len                   then <len> bytes
    len 16..255    -> 0x02, then a 1-byte length             then <len> bytes
    len 256..4095  -> high-nibble tag 2, remaining 12 bits contain the length
    len 4096..65535 -> 0x03, then a 2-byte big-endian length, then <len> bytes
The full codec is in kcodec.py (read from the client's StreamUtil.cpp code).

This scans for that framing and prints the runs whose bytes are printable, so
it finds the real string fields without needing the full per-message schema.
Secrets from captures/data/secrets*.txt are masked.

    kstr.py FILE REMOTE HEXTYPE      e.g. kstr.py cap.pcap 64.37.173.149 10360004
"""
import re
import sys

import pcap
import soe
import kcodec


def strings(p, min_len=2):
    out, i = [], 4
    while i < len(p):
        try:
            L, start = kcodec.read_unsigned(p, i)
        except ValueError:
            i += 1
            continue
        chunk = p[start:start + L]
        if L >= min_len and len(chunk) == L and all(32 <= c < 127 for c in chunk):
            out.append((i, L, chunk))
            i = start + L
        else:
            i += 1
    return out


def main(argv):
    if len(argv) < 4:
        sys.exit(__doc__)
    path, remote, hextype = argv[1], argv[2], bytes.fromhex(argv[3])
    known = pcap.secrets()
    _, _, chans = soe.reassemble(path, remote)
    n = 0
    for _, d, m in soe.merged(chans):
        p = soe.plain(m)
        if not p or p[:4] != hextype:
            continue
        n += 1
        print(f"--- {hextype.hex()} #{n} ({d}) len={len(p)}")
        for off, L, chunk in strings(p):
            masked, _ = pcap.mask(bytes(chunk), known)
            text = masked.decode("latin-1") if masked == chunk else "<masked>"
            print(f"  @{off:#06x} len={L:3} {text!r}")


if __name__ == "__main__":
    main(sys.argv)
