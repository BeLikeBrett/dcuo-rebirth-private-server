"""Holding interact, answered the way the official server does it (data/holds.json, from recordings).

You turn to the person or thing. The ring around its icon runs from one tick of the zone's clock to another
(interface 25), and the camera moves in for as long. When the ring is full the interaction is done: the icon goes,
a person turns to you and speaks, and only then it counts for the mission. Walk away and it is broken off.

The game process answers the request (`Main`), the zone process sends what happens to the target (`Zone`); the
`holds` table is how the second learns about it. Everything else here answers what the client asks about people:
names, subtitles, factions.
"""
import json
import math
import struct
import time

import as_stream
import exits
import interest
import kcodec
import owned_character
import paths

DONE = bytes.fromhex('100e00e6')
FINISHED = 0x61             # -1
UNKNOWN = 1.12              # seconds for what is in no recording: the usual one-second ring
SAME_PLACE = 1.0            # metres
WALKED_AWAY = 1.5
LOOK = 2                    # interface: movement and direction


def load(path='data/holds.json', people=None, map=None):
    """{key: hold}. In our copy of an instance everything has a new key, so with `people` (the script's NPCs and
    things) a hold belongs to whatever stands where the recorded one stood; what kept its recorded key is found by that."""
    with open(paths.data(path)) as handle:
        table = [hold for hold in json.load(handle) if map is None or hold['map'].encode() == map]
    out = {}
    for hold in table:
        near = [n for n in people or () if math.dist(n.spawn, hold['at']) < SAME_PLACE]
        key = min(near, key=lambda n: math.dist(n.spawn, hold['at'])).entity_key if near else None
        out[key if key is not None else hold['key']] = {**hold, 'key': key}
    return out


def fill(template, target, store, tick=0, ticks=0):
    """A recorded message with this player, this target and this moment in the gaps."""
    return bytes.fromhex(template.format(
        target=interest.split64(target).hex(), player=interest.split64(owned_character.entity_key(store.character())).hex(),
        start=f'{tick:08x}', full=f'{tick + ticks:08x}', tick=kcodec.signed(tick).hex()))


def done(target, player):
    return DONE + interest.split64(target) + interest.split64(player) + bytes([FINISHED]) + bytes(4)


def facing(place, target, tick):
    """Look from one place towards another. Directions are three half floats."""
    way = [b - a for a, b in zip(place, target)][:2]
    length = math.hypot(*way) or 1.0
    return b'\x02\x0d' + struct.pack('>3e', way[0] / length, way[1] / length, 0.0) + b'\x11' + kcodec.signed(tick)


def standing(store):
    location = store.load()
    return struct.unpack('>fff', struct.pack('>III', *location.bits)) if location else None


def ensure(store):
    with store.db:
        store.db.execute('CREATE TABLE IF NOT EXISTS holds (slot INTEGER PRIMARY KEY, target TEXT NOT NULL, at REAL NOT NULL, broken REAL)')


class Main:
    """The game process, one per scripted map. `finished(hold)` is called when a ring is full (hold is None for what we don't know)."""

    def __init__(self, store, path, log=None, people=None, finished=None):
        self.store, self.path, self.log = store, path, log or (lambda *_: None)
        self.table = load(people=people, map=path)
        self.finished = finished or (lambda hold: None)
        self.waiting = []           # (when, message or function)
        self.began = None           # (where you stood, target, when it is done)
        ensure(store)

    def find(self, target):
        return self.table.get(target) or self.table.get(target & 0xffffffff)

    def request(self, message, now=None, conn=None):
        """An interact request on this map. Returns what to send right away."""
        now = time.time() if now is None else now
        try:
            target = exits.read_message(message)[0].split64_9c
        except ValueError:
            return []
        player = owned_character.entity_key(self.store.character())
        hold, you = self.find(target), standing(self.store)
        seconds = hold['hold'] if hold else UNKNOWN
        self.began = (you, target, now + seconds)
        self.waiting = [(now + seconds, done(target, player)), (now + seconds, lambda: self.finished(hold))]       # a new hold replaces the last one
        self.log(f'    interact: {hold["who"] or hold["at"] if hold else "nothing we know, target " + hex(target)}')
        if not hold:
            return []
        with self.store.db:
            self.store.db.execute('INSERT OR REPLACE INTO holds VALUES (?,?,?,NULL)', (self.store._slot(), f'{target:x}', now))
        if 'stage' in hold:
            self.waiting.append((now + hold['stage_at'], lambda: self.advance(hold)))
        if not hold['camera']:
            return []
        self.waiting.insert(1, (now + seconds, fill(hold['camera_stop'], target, self.store)))
        out, tick = [], getattr(conn, 'input_tick', None)
        if you and tick is not None:
            out.append(as_stream.ASInterestData(player, LOOK, facing(you, hold['at'], tick)).encode())
        return [*out, fill(hold['camera'], target, self.store)]

    def advance(self, hold):
        if self.store.tutorial_stage() == hold['stage'] - 1:
            self.store.set_tutorial_stage(hold['stage'])
            self.log(f'    talked to {hold["who"]}: objective stage {hold["stage"]}')

    def tick(self, now=None):
        now = time.time() if now is None else now
        if self.began and now < self.began[2]:
            you = standing(self.store)
            if you and self.began[0] and math.dist(you, self.began[0]) > WALKED_AWAY:
                return self.break_off(now)
        due = [what for at, what in self.waiting if at <= now]
        self.waiting = [(at, what) for at, what in self.waiting if at > now]
        out = []
        for what in due:
            if callable(what):
                what()
            else:
                out.append(what)
        return out

    def break_off(self, now):
        _, target, _ = self.began
        self.began, self.waiting = None, []
        with self.store.db:
            self.store.db.execute('UPDATE holds SET broken=? WHERE slot=?', (now, self.store._slot()))
        self.log('    walked away: interaction broken off')
        hold = self.find(target)
        return [done(target, owned_character.entity_key(self.store.character())),
                *([fill(hold['camera_stop'], target, self.store)] if hold and hold['camera'] else [])]


class Zone:
    """The zone process: the ring, the icon, what the person or thing does."""

    def __init__(self, store, people=None, map=None):
        self.store, self.table = store, load(people=people, map=map)
        ensure(store)

    def tick(self, conn, tick, now=None):
        now = time.time() if now is None else now
        row = self.store.db.execute('SELECT target, at, broken FROM holds WHERE slot=?', (self.store._slot(),)).fetchone()
        target = int(row[0], 16) if row else 0
        hold = self.table.get(target) or self.table.get(target & 0xffffffff)
        if not hold or now - row[1] > hold['zone'][-1]['at'] + 5:
            return []
        shown = conn.__dict__.setdefault('hold_shown', {})
        if shown.get('at') != row[1]:
            shown.update(at=row[1], steps=0)
        out = []
        while shown['steps'] < len(hold['zone']) and now >= row[1] + hold['zone'][shown['steps']]['at']:
            step = hold['zone'][shown['steps']]
            if row[2] and shown['steps']:
                player = owned_character.entity_key(self.store.character())
                out.append(interest.frame_encoded([done(target, player), *self.ring(hold, target)]))
                shown['steps'] = len(hold['zone'])
                break
            shown['steps'] += 1
            out.append(interest.frame_encoded(fill(command, target, self.store, tick, hold['ticks']) for command in step['commands']))
            you = standing(self.store)
            if hold['who'] and you and shown['steps'] > 1 and any(command.startswith(DONE.hex()) for command in step['commands']):
                out.append(interest.frame_encoded([interest.InterestData(target, LOOK, facing(hold['at'], you, tick)).encode()]))
        return out

    def ring(self, hold, target):
        """The icon as it was, without a ring."""
        for step in hold['zone']:
            for command in step['commands']:
                if '1c1212{start}{full}' in command:
                    yield fill(command.replace('1c1212{start}{full}', '1c1210' + '00' * 8), target, self.store)


class Subtitles:
    """The text under a voice line. The client asks for it by the name of the sound (data/voice-subtitles.json)."""

    def __init__(self, path='data/voice-subtitles.json'):
        with open(paths.data(path)) as handle:
            self.lines = json.load(handle)

    def __call__(self, conn, request, bucket):
        try:
            size, at = kcodec.read_unsigned(request, 4)
        except (ValueError, IndexError):
            return []
        answer = self.lines.get(request[at:at + size].decode('latin-1'))
        return [bytes.fromhex(answer)] if answer else []


class Names:
    """The name over somebody's head. The client asks with an id (data/entity-names.json); no name is an answer too."""

    NOBODY = bytes.fromhex('100e0111' '0000121000' 'ffffffff')

    def __init__(self, path='data/entity-names.json'):
        with open(paths.data(path)) as handle:
            self.names = json.load(handle)

    def __call__(self, conn, request, bucket):
        name = self.names.get(request[-4:].hex())
        return [bytes.fromhex('100e0111' + name) if name else self.NOBODY + request[-4:]]


def fixed_answers(path='data/fixed-answers.json'):
    """{question: handler} for what everybody gets the same answer to: the factions, and who is friend or foe."""
    with open(paths.data(path)) as handle:
        return {bytes.fromhex(ask): (lambda conn, request, bucket, answer=bytes.fromhex(answer): [answer])
                for ask, answer in json.load(handle).items()}
