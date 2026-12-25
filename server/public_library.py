"""Recorded public menu content served when the active capture has no answer.

Some menu screens ask for game-wide content (the On Duty catalogue, queue
eligibility) that the tutorial recording never requested. Those replies are
extracted once from a broader recording into an ignored JSON file and served
verbatim. Only the headers listed in PAIRS are ever taken, and each reply is
the first recorded instance.

    python server/public_library.py build captures/pcap/live-watchtower-20261008-0833.pcap
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.append(os.path.join(HERE, '..', 'tools'))
import paths  # noqa: E402
DEFAULT = paths.data('captures/data/public-menu-library.json')

# request header -> reply headers, in the order retail sent them (watchtower
# 2026-10-08: 0003 -> 0004; 0029 -> 002a; 0022, 0026 -> 0023 then 0027).
PAIRS = {
    '102a0003': ('102a0004',),     # On Duty content catalogue
    '102a0029': ('102a002a',),
    '102a0022': ('102a0023',),
    '102a0026': ('102a0027',),
}


def build(capture, out=DEFAULT):
    sys.path[:0] = [HERE, os.path.join(HERE, '..', 'tools')]
    import login_replay as L
    from game_replay import game_remote
    wanted = {reply for replies in PAIRS.values() for reply in replies}
    found = {}
    for direction, data in L.flow(capture, game_remote(capture)):
        header = data[:4].hex()
        if direction == 'S>C' and header in wanted and header not in found:
            found[header] = data.hex()
    with open(out, 'w') as handle:
        json.dump(found, handle)
    return {header: len(body) // 2 for header, body in found.items()}


def handlers(path=None, log=lambda text: None):
    """{request header bytes: handler}; empty when no library file exists."""
    path = path or os.environ.get('DCUO_MENU_LIBRARY', DEFAULT)
    if not os.path.exists(path):
        return {}
    with open(path) as handle:
        library = {header: bytes.fromhex(body) for header, body in json.load(handle).items()}
    out = {}
    for request, replies in PAIRS.items():
        if not all(reply in library for reply in replies):
            continue

        def handle(conn, body, bucket, replies=replies):
            log('    public menu library reply')
            return [library[reply] for reply in replies]
        out[bytes.fromhex(request)] = handle
    return out


if __name__ == '__main__':
    if len(sys.argv) != 3 or sys.argv[1] != 'build':
        sys.exit(__doc__)
    print(build(sys.argv[2]))
