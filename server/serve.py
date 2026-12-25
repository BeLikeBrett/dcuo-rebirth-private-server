#!/usr/bin/env python3
"""Runs the DCUO Rebirth private server.

    serve.py up [--players FILE] [--lan] [--hope]    start everything; ends when its input closes or on Ctrl+C
    serve.py characters [--players FILE]             list the characters, as JSON
    serve.py place SLOT PLACE [--players FILE]       move a character: ship, safehouse, lab or metropolis

`up` starts one small process for login, one for the game and one for each area. DCUO_GAME_EXE must name
your own DCGAME.EXE: the message key is read from it, and it is never changed.
"""
import argparse
import asyncio
import json
import os
import signal
import socket
import struct
import subprocess
import sys
import threading

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [HERE, os.path.join(HERE, '..', 'tools')]
import paths   # noqa: E402

LOGIN = ('ship.dcuorec.gz', '69.174.192.125:7778')
GAME = ('ship.dcuorec.gz', '69.174.192.132:11014')
SHIP = 'PLAYROOMS/MPYR0334/MPYR0334'
GAME_PORT, ZONE_PORT, MENU_PORT = 20800, 20900, 20790
# name: (title, map, position, facing). No position: the area's own start.
PLACES = {
    'ship': ("Brainiac's ship", SHIP, None, None),
    'safehouse': ('Little Bohemia police station', 'PLAYROOMS/MPYR0107/MPYR0107', (114.16, 1.0, 3.15), (-1.0, 0.0, 0.0)),
    'lab': ("Gorilla Grodd's Lab", 'PLAYROOMS/MPYR0208/MPYR0208', (349.64, -76.96, 19.66), (-0.86, -0.51, 0.0)),
    'metropolis': ('Metropolis', 'METROPOLIS/MMET101/MMET101', (-1816.74, 455.28, 0.05), (1.0, 0.05, 0.0)),
}


def environment(args, address):
    world = paths.WORLD
    env = {**os.environ, 'DCUO_WORLD': '1', 'DCUO_OWNED_CHARACTER': '1', 'DCUO_COMBAT_ROLLS': '1',
           'DCUO_SHIP_SCRIPT': '1', 'DCUO_CAST_ITEMS_PROBE': '1', 'DCUO_TUTORIAL_MAP': SHIP,
           'DCUO_PLAYER_DB': os.path.abspath(args.players), 'DCUO_STATIC_LIBRARY': os.path.join(world, 'city.dcuorec.gz'),
           'DCUO_LIBRARY_PEER': '64.37.172.79:15336', 'DCUO_EXTRA_ZONES': os.path.join(world, 'zones.json'),
           'DCUO_BIND': '0.0.0.0' if args.lan else '127.0.0.1',
           'DCUO_GAME_HOST': address, 'DCUO_INTEREST_HOST': address, 'PYTHONUNBUFFERED': '1'}
    if args.hope:
        env['DCUO_HOPE_POWER'] = '1'
    return env


def lan_address():
    """This computer's address on the home network. Nothing is sent: connecting UDP only picks a route."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.connect(('10.255.255.255', 9))
        return s.getsockname()[0]


def up(args):
    sys.stderr = sys.stdout        # one stream for whoever is watching
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        try:
            s.bind(('127.0.0.1', 7775))
        except OSError:
            sys.exit('A server is already running on this computer.')
    os.makedirs(os.path.dirname(os.path.abspath(args.players)), exist_ok=True)
    env = environment(args, lan_address() if args.lan else '127.0.0.1')
    children, stop, code, menu = [], threading.Event(), 0, MenuPort()
    log = open(os.environ['DCUO_LOG'], 'a') if os.environ.get('DCUO_LOG') else None       # everything, for finding out what went wrong

    def start(role, **extra):
        # Only the developer menu writes to the pipe. A child whose pipe closes knows this process is gone, and ends.
        child = subprocess.Popen([sys.executable, os.path.abspath(__file__), role, '--players', args.players],
                                 env={**env, **extra}, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                 stderr=subprocess.STDOUT, text=True, errors='replace')
        ready = threading.Event()

        def read():
            for line in child.stdout:
                if 'listening on' in line:
                    ready.set()
                elif line.startswith('DEV '):
                    menu.reply(line[4:])
                    continue
                print(f'{role} {line.rstrip()}', flush=True)
                if log:
                    print(f'{role} {line.rstrip()}', file=log, flush=True)
            stop.set()
        threading.Thread(target=read, daemon=True).start()
        children.append((child, ready))
        return child

    def quit_with_parent():
        sys.stdin.read()
        stop.set()
    if not sys.stdin.isatty():
        threading.Thread(target=quit_with_parent, daemon=True).start()
    signal.signal(signal.SIGTERM, lambda *_: stop.set())
    try:
        start('login')
        menu.game = start('game')
        for entry in areas():
            start('area', DCUO_REBUILD_INTEREST='1', DCUO_ZONE_MAP=entry['map'], DCUO_AREA=json.dumps(entry), **entry['env'])
        while not stop.is_set() and not all(ready.is_set() for _, ready in children):
            stop.wait(0.05)
        if not stop.is_set():
            menu.open()
            print('READY', flush=True)
        while not stop.wait(1):
            pass
        code = next((c.returncode for c, _ in children if c.poll()), 0)
    except KeyboardInterrupt:
        pass
    for child, _ in children:
        child.terminate()
    sys.exit(code)


class MenuPort:
    """Where the in-game developer menu (F9) connects, on this computer only. One JSON object per line, both ways."""

    def __init__(self):
        self.game, self.listeners, self.lock = None, [], threading.Lock()

    def open(self):
        server = socket.create_server(('127.0.0.1', MENU_PORT))

        def accept():
            while True:
                client = server.accept()[0]
                threading.Thread(target=self.serve, args=(client,), daemon=True).start()
        threading.Thread(target=accept, daemon=True).start()

    def serve(self, client):
        with client, client.makefile('r', encoding='utf-8', errors='replace') as lines:
            try:
                for line in lines:
                    # Anything else, such as a web page trying its luck, is hung up on.
                    if not isinstance(json.loads(line), dict):
                        return
                    with self.lock:
                        if client not in self.listeners:
                            self.listeners.append(client)
                        self.game.stdin.write(line.strip() + '\n')
                        self.game.stdin.flush()
            except (OSError, ValueError):
                return
            finally:
                with self.lock:
                    if client in self.listeners:
                        self.listeners.remove(client)

    def reply(self, line):
        with self.lock:
            for client in list(self.listeners):
                try:
                    client.sendall(line.encode())
                except OSError:
                    self.listeners.remove(client)


def areas():
    """The ship, then every area of zones.json, each with its own port in the order the game process gives them."""
    peers = json.load(open(os.path.join(paths.WORLD, 'connections.json')))
    ship = next(peer for peer, flow in peers['ship'].items() if flow == 2)
    out = [{'map': SHIP, 'capture': GAME[0], 'peer': ship, 'port': ZONE_PORT, 'env': {}}]
    for zone in json.load(open(os.path.join(paths.WORLD, 'zones.json'))):
        out.append({'map': zone['map'], 'capture': zone['capture'], 'peer': zone['interest_peer'],
                    'port': ZONE_PORT + len(out), 'env': zone.get('world_env', {})})
    return out


def role(name):
    menus = []

    def watch():
        for line in sys.stdin:
            for menu in menus:
                menu.put(line)
        os._exit(0)
    threading.Thread(target=watch, daemon=True).start()
    if name == 'login':
        import login_replay
        work = login_replay.main(os.path.join(paths.WORLD, LOGIN[0]), LOGIN[1])
    else:
        import game_replay
        if name == 'game':
            source, port = GAME, GAME_PORT
            game_replay.DEV_PLACES, game_replay.dev_input = PLACES, menus.append
        else:
            area = json.loads(os.environ['DCUO_AREA'])
            source, port = (area['capture'], area['peer']), area['port']
        work = game_replay.main(os.path.join(paths.WORLD, source[0]), source[1], port)
    try:
        asyncio.run(work)
    except KeyboardInterrupt:
        pass


def characters(args):
    import player_state
    import avatar_experience
    if not os.path.exists(args.players):
        return []
    store, out = player_state.Store(args.players), []
    titles = {place[1].encode(): place[0] for place in PLACES.values()}
    for slot, record in store.characters():
        row = store.db.execute('SELECT map FROM location WHERE slot=?', (slot,)).fetchone()
        power = record.references[1].raw_08 if len(record.references) > 1 else b''
        out.append({'slot': slot, 'name': record.name.decode('utf-8', 'replace'), 'level': record.level,
                    'power': power.decode('latin-1'), 'place': titles.get(bytes(row[0]), '') if row else ''})
    return out


def place(args):
    import facing
    import player_state
    import tutorial_ship
    title, path, position, direction = PLACES[args.place]
    store = player_state.Store(args.players)
    if args.slot not in [slot for slot, _ in store.characters()]:
        sys.exit('There is no such character.')
    if position is None:
        with store.db:           # no saved position: the server uses the ship's own start
            store.db.execute('DELETE FROM location WHERE slot=?', (args.slot,))
            store.db.execute('INSERT OR REPLACE INTO start VALUES (?,1)', (args.slot,))
        import ship_world
        import dev_menu
        before = store.selected()
        store.select(args.slot)  # the scene starts over, or Superman has nothing left to say
        dev_menu.reset(store, 'ship', ship_world.load())
        if before is not None:
            store.select(before)
        return
    bits = lambda xyz: struct.unpack('>3I', struct.pack('>3f', *xyz))
    length = sum(v * v for v in direction) ** .5
    spot = player_state.Location(path.encode(), bits(position), bits([v / length for v in direction])).validate()
    with store.db:
        store.db.execute('INSERT OR REPLACE INTO location (slot,map,x,y,z,fx,fy,fz) VALUES (?,?,?,?,?,?,?,?)',
                         (args.slot, spot.path, *spot.bits, *spot.direction))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest='command', required=True)
    for name in ('up', 'characters', 'place', 'login', 'game', 'area'):
        command = commands.add_parser(name)
        if name == 'place':
            command.add_argument('slot', type=int)
            command.add_argument('place', choices=PLACES)
        command.add_argument('--players', default=os.path.join(HERE, 'players.sqlite3'), metavar='FILE')
        if name == 'up':
            command.add_argument('--lan', action='store_true', help='let other computers at home join')
            command.add_argument('--hope', action='store_true', help='offer the unfinished Hope power')
    args = parser.parse_args()
    if args.command == 'up':
        up(args)
    elif args.command == 'characters':
        print(json.dumps(characters(args)))
    elif args.command == 'place':
        place(args)
    else:
        role(args.command)


if __name__ == '__main__':
    main()
