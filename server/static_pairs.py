"""Recorded answers to small static-content lookups, replayed by id set.

The client resolves content it is told about (a communicator line's portrait
and voice event, a hint popup's layout) with 10630000 requests whose entries
are (token, ids). Retail answers each token with one or more 10630001
batches that start with that token. Most categories are not decoded yet, so
those answers cannot be rebuilt; instead the recorded batch bodies are kept
per id set and re-sent under the new request's token, choosing recorded sets
that cover the requested ids. Only small lookups are
kept (the multi-thousand-id bootstrap requests stay with capture replay).

    python server/static_pairs.py build CAPTURE MAIN_IP:PORT [...]
"""
import gzip
import json
import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.append(os.path.join(HERE, '..', 'tools'))
import paths  # noqa: E402
DEFAULT = paths.data('captures/data/static-pairs.json') + ('.gz' if paths.RELEASED else '')
REQUEST, RESPONSE = bytes.fromhex('10630000'), bytes.fromhex('10630001')
MAX_IDS, MAX_BYTES = 1 << 20, 1 << 30   # keep every recorded answer group


def _key(ids):
    return ','.join(str(i) for i in sorted(set(ids)))


def collect(messages, pairs=None):
    """Recorded answer bodies per requested id set.

    The client reuses small request tokens (one token served 28 requests in a
    single session), and answers can arrive after a newer request has taken
    the same token (requests run up to ~200 messages ahead of their answers).
    Each answer is therefore filed under the eight most recent
    requests with its token: over-inclusion only gives the client extra
    records to cache, while a lost answer leaves an NPC undrawn.
    """
    import power_queries
    pairs = {} if pairs is None else pairs
    pending, found = {}, {}
    for direction, data in messages:
        if direction == 'C>S' and data[:4] == REQUEST:
            try:
                entries = power_queries.read_static_request(data).entries
            except ValueError:
                continue
            for token, ids in entries:
                if len(ids) <= MAX_IDS:
                    pending[token] = (pending.get(token, ()) + (_key(ids),))[-8:]
        elif direction == 'S>C' and data[:4] == RESPONSE and len(data) >= 12:
            token = struct.unpack('>Q', data[4:12])[0]
            for key in pending.get(token, ()):
                bodies = found.setdefault(key, [])
                body = data[12:].hex()
                if body not in bodies:
                    bodies.append(body)
    for key, bodies in found.items():
        if key not in pairs and sum(len(b) for b in bodies) // 2 <= MAX_BYTES:
            pairs[key] = bodies
    return pairs


def handler(path=None, log=lambda text: None):
    """Static-request handler, or None when no library file exists."""
    import power_queries
    path = path or os.environ.get('DCUO_STATIC_PAIRS', DEFAULT)
    if not os.path.exists(path):
        return None
    with (gzip.open(path, 'rt') if path.endswith('.gz') else open(path)) as handle:
        pairs = {key: [bytes.fromhex(b) for b in bodies] for key, bodies in json.load(handle).items()}

    sets = {key: frozenset(int(i) for i in key.split(',')) for key in pairs}
    size = {key: sum(len(b) for b in bodies) for key, bodies in pairs.items()}
    containing = {}
    for key, ids in sets.items():
        for identifier in ids:
            containing.setdefault(identifier, []).append(key)
    for keys in containing.values():
        keys.sort(key=lambda k: size[k])           # prefer the smallest answer group

    def cover(ids):
        """Recorded answer groups that together contain every requested id, or None.

        The client only asks for records it has not cached, so its id sets
        differ from what retail saw requested. Each id's answer is somewhere
        in the group of batches that answered a request containing it; extra
        records in those batches are simply cached by the client.
        """
        exact = _key(ids)
        if exact in pairs:
            return [exact]
        chosen, covered = [], set()
        for identifier in ids:
            if identifier in covered:
                continue
            options = containing.get(identifier)
            if not options:
                return None
            chosen.append(options[0])
            covered |= sets[options[0]]
        return list(dict.fromkeys(chosen))

    def handle(conn, request, bucket):
        try:
            entries = power_queries.read_static_request(request).entries
        except ValueError:
            return None
        replies = []
        for token, ids in entries:
            keys = cover(ids)
            if keys is None:
                log(f'    recorded static lookup miss: {len(entries)} entries, this one {len(ids)} ids')
                return None            # never answer a request partially
            replies.extend(RESPONSE + struct.pack('>Q', token) + body for key in keys for body in pairs[key])
        log(f'    recorded static lookup: {len(replies)} batches')
        return replies
    return handle


if __name__ == '__main__':
    if len(sys.argv) < 4 or sys.argv[1] != 'build' or len(sys.argv) % 2:
        sys.exit(__doc__)
    sys.path[:0] = [HERE, os.path.join(HERE, '..', 'tools')]
    import login_replay as L
    pairs = {}
    for capture, remote in zip(sys.argv[2::2], sys.argv[3::2]):
        collect(L.flow(capture, remote), pairs)
    with open(DEFAULT, 'w') as out:
        json.dump(pairs, out)
    print(len(pairs), 'id sets,', sum(len(b) for v in pairs.values() for b in v) // 2, 'bytes')
