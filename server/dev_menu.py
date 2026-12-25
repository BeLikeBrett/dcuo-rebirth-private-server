"""The server's side of the in-game developer menu (F9).

The menu sends one JSON object per line to `serve.py up`, which hands it to the game process. Commands run on
the game's own clock (`DevMenu.tick`), for the player who is in the world, and every one is answered with the
state the menu shows. Nothing here runs unless somebody uses the menu.

    {"do": "state"}                              only look
    {"do": "warp", "place": "metropolis"}        an area of serve.PLACES
    {"do": "goto", "spot": "name"}               a spot saved with {"do": "save", "spot": "name"}; "forget" drops it
    {"do": "god" | "power" | "cooldowns", "on": true}
    {"do": "heal"}
    {"do": "level", "to": 12}
    {"do": "scene", "step": 0}                   restart the current scene, or start it from a later step
"""
import json
import math
import queue
import struct
import time

import as_stream
import owned_character
import player_state
import ship_world
import tutorial_ship

SHIP = tutorial_ship.MAP
SCENES = {SHIP: 'ship', b'PLAYROOMS/MPYR0208/MPYR0208': 'inst_mpyr0208'}
TOGGLES = ('god', 'power', 'cooldowns')


def bits(xyz):
    return struct.unpack('>3I', struct.pack('>3f', *xyz))


def floats(raw):
    return struct.unpack('>3f', struct.pack('>3I', *raw))


class DevMenu:
    def __init__(self, director, mains, places, log=print, answer=None):
        """mains: the MainScript of each scene. places: serve.PLACES. answer: called with each reply."""
        self.director, self.store, self.places = director, director.store, places
        self.mains = {main.prefix: main for main in mains}
        self.scripts = {prefix: main.script for prefix, main in self.mains.items()}
        self.log = log
        self.answer = answer or (lambda reply: print('DEV ' + json.dumps(reply), flush=True))
        self.waiting = queue.SimpleQueue()
        self.on = dict.fromkeys(TOGGLES, False)
        with self.store.db:
            self.store.db.execute('CREATE TABLE IF NOT EXISTS dev_spot (name TEXT PRIMARY KEY, map BLOB NOT NULL, '
                                  'x REAL, y REAL, z REAL, fx REAL, fy REAL, fz REAL)')

    def put(self, line):
        """Called from another thread with one line of input."""
        try:
            command = json.loads(line)
        except ValueError:
            return
        if isinstance(command, dict):
            self.waiting.put(command)

    # --- on the game's clock ------------------------------------------------------------------------------
    def tick(self, conn):
        """Runs what is waiting and keeps the switches up. Returns messages for the player."""
        if not getattr(conn, 'player_ready', False) and self.waiting.empty():
            return []
        out = []
        while not self.waiting.empty():
            command = self.waiting.get()
            error = None
            try:
                out += self.run(conn, command) or []
            except (KeyError, TypeError, ValueError) as e:
                error = str(e) or type(e).__name__
                self.log(f'    dev menu: {command.get("do")!r} refused: {error}')
            self.answer({**self.state(conn), 'error': error})
        if self.on['god']:
            self.heal()
        if self.on['power']:
            pool = self.store.power()
            if pool.current < pool.maximum:
                self.store.save_power(player_state.ResourcePool(pool.maximum, pool.maximum))
        if self.on['cooldowns']:
            with self.store.db:
                self.store.db.execute('DELETE FROM ability_cooldown WHERE slot=?', (self.store._slot(),))
        return out

    def run(self, conn, command):
        do = command.get('do')
        if do == 'state':
            return []
        self.log(f'    dev menu: {json.dumps(command)}')
        if do in TOGGLES:
            self.on[do] = bool(command['on'])
        elif do == 'heal':
            self.heal()
            pool = self.store.power()
            self.store.save_power(player_state.ResourcePool(pool.maximum, pool.maximum))
        elif do == 'level':
            level = command['to']
            if type(level) is not int or not 1 <= level <= 30:
                raise ValueError('levels go from 1 to 30')
            self.store.set_level(level)
            return self.show_level(conn)
        elif do == 'warp':
            return self.warp(conn, command['place'])
        elif do == 'save':
            name, here = str(command['spot']).strip()[:40], conn.location
            if not name:
                raise ValueError('the spot needs a name')
            with self.store.db:
                self.store.db.execute('INSERT OR REPLACE INTO dev_spot VALUES (?,?,?,?,?,?,?,?)',
                                      (name, here.path, *floats(here.bits), *floats(here.direction)))
        elif do == 'forget':
            with self.store.db:
                self.store.db.execute('DELETE FROM dev_spot WHERE name=?', (command['spot'],))
        elif do == 'goto':
            row = self.store.db.execute('SELECT map,x,y,z,fx,fy,fz FROM dev_spot WHERE name=?', (command['spot'],)).fetchone()
            if row is None:
                raise ValueError('that spot is gone')
            return self.enter(conn, player_state.Location(bytes(row[0]), bits(row[1:4]), bits(row[4:7])))
        elif do == 'scene':
            return self.scene(conn, command.get('step', 0))
        else:
            raise ValueError(f'unknown command {do!r}')
        return []

    def show_level(self, conn):
        """Tells the client about a new level without opening the map again."""
        import avatar_experience
        import avatar_vitals
        key = owned_character.entity_key(self.store.character())
        xp, health = self.store.tutorial_rewards().xp, self.store.vitals()
        conn.owned_xp_sent, conn.owned_health_sent = xp, (health.current, health.maximum)
        return [as_stream.ASInterestData(key, interface, body).encode() for interface, body in (
            (avatar_experience.INTERFACE, avatar_experience.component(xp)),
            (avatar_vitals.LEVEL_INTERFACE, avatar_vitals.level_component(self.store.character().level)),
            (8, avatar_vitals.health_component(health.current, health.maximum)))]

    def heal(self):
        now = self.store.vitals()
        if now.current < now.maximum:
            self.store.save_vitals(player_state.Vitals(now.maximum, now.maximum))

    def enter(self, conn, location):
        """Opens a map for the player, standing at `location`, or at the map's own start (a path)."""
        saved = location if isinstance(location, player_state.Location) else None
        path = saved.path if saved else location
        area = self.director._by_path(path)
        if area is None or area.zone is None:
            raise ValueError('that area is not loaded')
        for name in [n for n in vars(conn) if n.startswith(('ship_', 'tutorial_', 'inst_', 'instance_'))]:
            delattr(conn, name)         # what was already sent for the scene; the new map needs all of it
        conn.avatar_sent = False
        self.director.enter(conn, area, saved.validate() if saved else None)
        return [area.begin.encode()]

    def warp(self, conn, place):
        title, path, position, direction = self.places[place]
        if position is None:
            return self.enter(conn, path.encode())
        length = math.hypot(*direction)
        return self.enter(conn, player_state.Location(path.encode(), bits(position), bits([v / length for v in direction])))

    # --- scenes -------------------------------------------------------------------------------------------
    def scene(self, conn, step):
        """Starts the scene of the current map over, or from a later step with everything before it done."""
        path = conn.location.path
        prefix = SCENES.get(path)
        script = self.scripts.get(prefix)
        if script is None:
            raise ValueError('nothing is scripted here yet')
        if type(step) is not int or not 0 <= step < len(script.steps):
            raise ValueError('there is no such step')
        reset(self.store, prefix, script)
        self.mains[prefix].pending = []
        if hasattr(self.mains[prefix], 'holds'):
            self.mains[prefix].holds.waiting = []
        if step and prefix == 'ship':
            self.store.set_tutorial_debris(7)
            self.store.set_tutorial_stage(min(step, 3))
        if step:
            ship_world.set_step(self.store, step, prefix)
            for earlier in range(step):
                ship_world.activate(self.store, script, earlier)
            # Everyone from the finished steps is gone. The current step's own wave is what's left to fight.
            finished = [n.ordinal for n in script.npcs if n.hostile and n.step < step]
            with self.store.db:
                self.store.db.executemany(f'UPDATE {prefix}_npc SET state=?, died=? WHERE slot=? AND npc=?',
                                          [(ship_world.REMOVED, time.time(), self.store._slot(), n) for n in finished])
        spot = self.spot(prefix, script, step)
        return self.enter(conn, player_state.Location(path, bits(spot), conn.location.direction) if spot else path)

    def spot(self, prefix, script, step):
        """Where the player stood when the step began in the recording, or None for the scene's own start."""
        if not step:
            return None
        if prefix == 'ship':
            rule = ship_world.TRIGGERS.get(step)
            where = next((v for v in (rule or ())[1:] if isinstance(v, tuple) and len(v) == 3 and all(isinstance(n, float) for n in v)), None)
            return where
        return script.steps[step].get('player')

    def state(self, conn):
        store, here = self.store, getattr(conn, 'location', None)
        record = store.character()
        health, power = store.vitals(), store.power()
        prefix = SCENES.get(here.path) if here else None
        script = self.scripts.get(prefix)
        return {
            'name': record.name.decode('utf-8', 'replace'), 'level': record.level,
            'power_name': record.references[1].raw_08.decode('latin-1') if len(record.references) > 1 else '',
            'health': [health.current, health.maximum], 'power': [power.current, power.maximum],
            'map': here.path.decode('latin-1') if here else '',
            'map_title': next((p[0] for p in self.places.values() if here and p[1].encode() == here.path), 'Spot'),
            'at': [round(v, 2) for v in floats(here.bits)] if here else None,
            'on': self.on, 'places': [[key, place[0]] for key, place in self.places.items()],
            'spots': [r[0] for r in store.db.execute('SELECT name FROM dev_spot ORDER BY name')],
            'step': ship_world.current_step(store, prefix) if script else None, 'steps': len(script.steps) if script else 0,
        }


def reset(store, prefix, script):
    """Forgets how far the selected character got in a scene. Level, XP and rewards stay, so nothing pays twice."""
    slot = store._slot()
    gone = [t for t in ship_world.tables(prefix) if not t.endswith('_reward')]
    if prefix == 'ship':
        gone += ['tutorial_progress', 'tutorial_stage', 'tutorial_burning', 'tutorial_cast']
    have = {r[0] for r in store.db.execute("SELECT name FROM sqlite_master WHERE type='table'")}
    with store.db:
        for table in gone:
            if table in have:
                store.db.execute(f'DELETE FROM {table} WHERE slot=?', (slot,))
        store.db.executemany('DELETE FROM tutorial_actor WHERE slot=? AND actor=?', [(slot, n.ordinal) for n in script.npcs])
        if prefix == 'ship':            # the first room's sentries come from the map, not from the script
            store.db.execute('DELETE FROM tutorial_actor WHERE slot=? AND actor<?', (slot, ship_world.PROP_BASE))
