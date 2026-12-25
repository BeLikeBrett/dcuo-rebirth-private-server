#!/usr/bin/env python3
"""Read a shared recording made by the public recorder (dcuo-rebirth-private-server/recorder).

    recording.py FILE.dcuorec.gz        summary: connections, duration, message types

messages(path, flow) returns [(seconds, 'S>C' | 'C>S', plain message)] like session_index.messages.
"""
import collections
import gzip
import json
import os
import struct
import sys

MAGIC = b'dcuo-recording 1'


def read(path):
    """Yield (seconds, connection, direction, plain message). Input is untrusted: sizes are checked."""
    with gzip.open(path, 'rb') as f:
        head = f.readline(300)
        if not head.startswith(MAGIC):
            raise ValueError('not a DCUO Rebirth recording')
        while True:
            row = f.read(10)
            if not row:
                return
            if len(row) != 10:
                raise ValueError('recording is cut off')
            ms, flow, outgoing, size = struct.unpack('>IBBI', row)
            if size > 1 << 26 or outgoing > 1:
                raise ValueError('recording is damaged')
            data = f.read(size)
            if len(data) != size:
                raise ValueError('recording is cut off')
            yield ms / 1000, flow, 'C>S' if outgoing else 'S>C', data


def messages(path, flow):
    return [(t, d, m) for t, f, d, m in read(path) if f == flow]


def connection(path, remote):
    """[(direction, message)] of one connection of a world pack, chosen by the server address it was recorded from."""
    folder, name = os.path.split(path)
    with open(os.path.join(folder, 'connections.json')) as handle:
        flow = json.load(handle)[name.split('.')[0]][remote]
    return [(d, m) for _, d, m in messages(path, flow)]


def main(path):
    flows, kinds, last = collections.Counter(), collections.Counter(), 0
    for t, flow, direction, data in read(path):
        flows[flow] += 1
        kinds[direction + ' ' + data[:4].hex()] += 1
        last = t
    print(f'{last / 60:.1f} minutes, {sum(flows.values())} messages, connections {dict(flows)}')
    for kind, n in kinds.most_common(15):
        print(f'  {kind} x{n}')


if __name__ == '__main__':
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
