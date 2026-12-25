"""Scripted recorded instances (first: Gorilla Grodd's Lab, PLAYROOMS/MPYR0208).

The tutorial ship's engine (ship_world) generalised to any recorded instance:

  * the script is built from a live recording by tools/ship_script.py with a
    time window, then annotated by tools/instance_script.py (map, table prefix,
    ordinal ranges, hostile health classes, trigger overrides, step XP);
  * the zone (interest) process spawns its NPCs and runs the same simple AI
    (InstanceZonePush), only while the player is on the instance's map;
  * the main process advances objectives from data-driven triggers
    (InstanceMain) and its NPCs join the combat roster.

Both processes find the script through the extra-zone entry's world_env
({"DCUO_INSTANCE_SCRIPT": path}), so the main process knows every instance of
the stack and each interest server knows only its own.

Trigger kinds (step["trigger"]):
  start / immediate         advance at once
  position {at, radius}     the player stands within radius
  interact {at, radius}     interact request near `at`; APPROXIMATION: standing
                            there for DWELL seconds also counts, because the
                            private server does not yet enable the retail
                            interaction prompts
  destroy / area_clear {at, radius}  no living hostile within radius of `at`
  defeat {group}            every hostile of that step's wave is dead
  wave_dead {group, centre?, radius?}
  hostile_dead {health: [..]}  every placed hostile of those health classes is dead
"""
import json
import math
import os
import time

import as_stream
import paths
import ship_world as S
import tutorial_ship

ENV = 'DCUO_INSTANCE_SCRIPT'
INTERACTION_DONE = bytes.fromhex('100e00e6')
# CmdTranslatorInteractionDone, observed on all 39 replies in live-steam-20261016-0232:
# split64 target (the request's first key), split64 player avatar key, u8 result
# (97 on 35 completed interactions; 18 and 27 rarer), 4 bytes (0, twice a float).
# Retail answered 0-3 s after the request (the hold-to-interact channel).
INTERACTION_COMPLETED = 97
INTERACTION_DELAY = 1.5
DWELL = 2.0                 # seconds standing at an interact point (approximation)
INTERACT_WINDOW = 5.0       # an interact request counts this long
DEFAULT_CLEAR_RADIUS = 25.0
OBJECT_NEAR = 15.0          # metres from the recorded player's spot for a mover/door change


CLOSING_RADIUS = 2.0
ESCORT_SPEED = 7.0          # m/s, authored (a walking escort; retail Flash moved ~10-20 m/s)


def closes_door(step):
    """True if a step's recorded door changes include a close (state 00)."""
    return any(bytes.fromhex(d['wire'])[9] == 0 for d in step.get('doors', ())
               if len(bytes.fromhex(d['wire'])) >= 10)


def interaction_done(target_key, player_key, result=INTERACTION_COMPLETED):
    import struct
    from interest import split64
    return INTERACTION_DONE + split64(target_key) + split64(player_key) + bytes([result]) + struct.pack('>I', 0)


def load(path, zone_keys=()):
    with open(paths.resolve(path)) as handle:
        data = json.load(handle)
    for key in ('map', 'prefix', 'npc_base', 'prop_base'):
        if key not in data:
            raise ValueError(f'instance script {path} has no {key!r} (run tools/instance_script.py)')
    if not data['prefix'].isidentifier() or data['prefix'] == 'ship':
        raise ValueError(f'bad instance table prefix {data["prefix"]!r}')
    script = S.Script(data, zone_keys)
    script.map = data['map'].encode()
    script.data = data
    records = [r for r in data['ambient']] + [r for st in data['steps'] for r in st['spawn']]
    by_ordinal = {data['npc_base'] + i: r for i, r in enumerate(records)}
    hostile = set(data.get('hostile_health', ()))
    for npc in script.npcs:
        if npc.prop:
            continue
        record = by_ordinal.get(npc.ordinal)
        if record is not None and 'hostile' in record:
            npc.friendly = not record['hostile']        # per-entity evidence
        if record is not None and record.get('path') and npc.friendly:
            npc.path = tuple(record['path'])
        elif hostile:
            npc.friendly = npc.maximum not in hostile   # older scripts: per health class
    return script


def scripts_for(director, flow_of, log=None):
    """[(area, script)] for every extra zone that names an instance script."""
    import world
    out = []
    for area in director.areas:
        path = (area.world_env or {}).get(ENV)
        if not path:
            continue
        content = world.ZoneContent(flow_of(area))
        script = load(path, zone_keys=[c.entity_key for c in content.entities])
        tutorial_ship.COMBAT_MAPS.add(script.map)
        out.append((area, script))
        if log:
            log(f'[game] instance script {area.path.decode("latin-1")}: {len(script.steps)} steps, '
                f'{sum(1 for n in script.npcs if n.hostile)} hostile / {len(script.npcs)} NPCs')
    return out


class Rosters:
    """Several live rosters as one (combat handlers iterate it per use)."""
    live = True

    def __init__(self, *rosters):
        self.rosters = rosters

    def npc(self, ordinal):
        return next((n for r in self.rosters if hasattr(r, 'npc') and (n := r.npc(ordinal)) is not None), None)

    def __iter__(self):
        for roster in self.rosters:
            yield from roster

    def __len__(self):
        return sum(1 for _ in self)


class InstanceZonePush(S.ZonePush):
    """The ship's spawn/chase/hit/remove tick, only while the player is in this instance."""
    visuals = None              # the ship's cast visuals, shared so powers look the same here

    def __call__(self, conn):
        location = self.store.load()
        if location is None or location.path != self.script.map:
            return ()
        if not conn.__dict__.get('instance_activated'):
            # placed NPCs exist from the first tick (the main process may not have
            # ticked yet when this zone's interest connection starts)
            conn.instance_activated = True
            S.activate(self.store, self.script, 0)
        out = list(super().__call__(conn))
        if self.visuals is None:
            self.visuals = tutorial_ship.InterestPush(self.store, (), self.log, self.actors)
        out.extend(self.visuals.cast_frames(conn))
        escorts = self._escorts(conn)
        if escorts:
            import interest
            out.append(interest.frame(escorts))
        objects = self._object_updates(conn, tutorial_ship._location_xyz(location))
        if objects:
            import interest
            out.append(interest.frame(objects))
        return out

    def _escorts(self, conn):
        """Friendly NPCs that walked in the recording (Flash from his cell to the
        arena, then to the teleporter) go to where they stood at the end of the
        current step, in straight lines at ESCORT_SPEED. Combat zig-zags within a
        step are skipped: only each step's last recorded spot is a goal."""
        sent = conn.__dict__.get('ship_sent', ())
        walkers = [n for n in self.script.npcs if n.path and n.ordinal in sent]
        if not walkers:
            return []
        now = time.monotonic()
        dt = min(0.5, now - conn.__dict__.get('escort_last', now))
        conn.escort_last = now
        step = S.current_step(self.store, self.prefix)
        rows = S.npc_rows(self.store, self.prefix)
        moving = conn.__dict__.setdefault('escort_moving', set())
        frame = self._frame(conn)
        out = []
        for npc in walkers:
            row = rows.get(npc.ordinal)
            reached = [p['at'] for p in npc.path if p['step'] <= step]
            if row is None or row[3] != S.ALIVE or not reached:
                continue
            here, goal = row[:3], reached[-1]
            gap = math.dist(here, goal)
            if gap < 0.3:
                if npc.ordinal in moving:          # stop the client's extrapolation
                    moving.discard(npc.ordinal)
                    out.append(S.physics_update(npc, tuple(goal), (0.0, 0.0, 0.0), frame))
                continue
            move = min(ESCORT_SPEED * dt, gap)
            unit = [(g - h) / gap for g, h in zip(goal, here)]
            at = tuple(h + u * move for h, u in zip(here, unit))
            self._set(npc.ordinal, at, S.ALIVE, 0)
            moving.add(npc.ordinal)
            out.append(S.physics_update(npc, at, tuple(u * ESCORT_SPEED for u in unit), frame))
        return out

    def _object_updates(self, conn, player):
        """Recorded mover/door state changes (tools/instance_script.py object_updates).

        One is due once its step is reached and the player is within OBJECT_NEAR of
        where the recorded player stood (step-driven and proximity doors alike);
        everything from earlier steps is due at once (reconnect catch-up). Per
        entity the recorded order is kept.
        """
        import interest
        updates = self.script.data.get('object_updates', ())
        if not updates:
            return []
        # like the NPC tick: only after the client asked this zone for its clock,
        # plus a settle (door changes sent while the map loads are dropped)
        if not getattr(conn, 'replay_served', {}).get(bytes.fromhex('100e0029')):
            return []
        settle = conn.__dict__.setdefault('instance_objects_at', time.time() + 3.0)
        if time.time() < settle:
            return []
        sent = conn.__dict__.setdefault('instance_objects_sent', set())
        step = S.current_step(self.store, self.prefix)
        blocked, out = set(), []
        for index, update in enumerate(updates):
            if index in sent:
                continue
            key = update['key']
            due = update['step'] < step or (update['step'] == step and
                                            math.dist(player, update['near']) <= OBJECT_NEAR)
            if key in blocked or not due:
                blocked.add(key)
                continue
            sent.add(index)
            out.append(interest.InterestData(key, update['iface'], bytes.fromhex(update['payload'])))
            if len(out) >= 64:
                break
        if out:
            self.log(f'    {self.prefix} object updates sent: {len(out)}')
        return out


class InstanceMain(S.MainScript):
    """Advance an instance's objectives from its data-driven triggers."""

    def __init__(self, store, script, log=None):
        super().__init__(store, script, log)
        self.exit_to = None

    def interaction(self, request):
        """An interact request on this instance's map: count it and answer it."""
        import exits
        import owned_character
        location = self.store.load()
        if location is None or location.path != self.script.map:
            return False
        try:
            message, _ = exits.read_message(request)
        except ValueError:
            return False
        self.interacted()
        player = owned_character.entity_key(self.store.character())
        self.pending.append((time.time() + INTERACTION_DELAY,
                             interaction_done(message.split64_9c, player)))
        self.log(f'    {self.prefix} interaction answered after {INTERACTION_DELAY}s')
        return True

    def rule(self, step):
        override = self.script.data.get('trigger_overrides', {}).get(str(step))
        rule = override or self.script.steps[step].get('trigger') or {'kind': 'position'}
        if rule.get('kind') == 'position' and not override and closes_door(self.script.steps[step]):
            # A step that shuts a door behind the player must fire only where the
            # recorded player stood (past the door): with the recorded 6 m radius the
            # Grodd console-room door shut in front of the player (ship: same lesson).
            rule = dict(rule, radius=min(rule.get('radius', 6.0), CLOSING_RADIUS))
        return rule

    def _alive(self, npc, rows):
        row = rows.get(npc.ordinal)
        if row is None:
            return False                      # never spawned: not blocking
        return row[3] == S.ALIVE and S.health(self.store, npc) > 0

    def _trigger(self, step, player):
        rule = self.rule(step)
        kind = rule.get('kind')
        rows = S.npc_rows(self.store, self.prefix)
        at = tuple(rule['at']) if 'at' in rule else None
        if kind in ('start', 'immediate'):
            return True
        if kind == 'position':
            return at is None or math.dist(player, at) <= rule.get('radius', 6.0)
        if kind == 'interact':
            near = at is None or math.dist(player, at) <= rule.get('radius', 4.0) + 2.0
            row = self.store.db.execute(f'SELECT at FROM {self.prefix}_interact WHERE slot=?',
                                        (self.store._slot(),)).fetchone()
            if near and row and time.time() - row[0] < INTERACT_WINDOW:
                return True
            since = self._dwell.get(step)
            # 'dwell_at'/'dwell_radius': the no-request fallback can sit elsewhere
            # than the request range (talk to an NPC from afar, or stand beside it)
            dwell_at = rule.get('dwell_at', at)
            if dwell_at is not None and 'dwell_radius' in rule:
                near = math.dist(player, dwell_at) <= rule['dwell_radius']
            if not near:
                self._dwell.pop(step, None)
                return False
            self._dwell.setdefault(step, time.time())
            return since is not None and time.time() - since >= DWELL
        if kind in ('destroy', 'area_clear'):
            radius = rule.get('radius', DEFAULT_CLEAR_RADIUS)
            if kind == 'destroy':
                radius = max(radius, DEFAULT_CLEAR_RADIUS)
            centre = at or player
            if math.dist(player[:2], centre[:2]) > radius + 10:
                return False
            return not any(npc.hostile and self._alive(npc, rows)
                           and math.dist(rows[npc.ordinal][:2], centre[:2]) <= radius
                           for npc in self.script.npcs)
        if kind in ('defeat', 'wave_dead'):
            centre, radius = rule.get('centre'), rule.get('radius')
            wave = [n for n in self.script.npcs if n.step == rule['group'] and n.hostile
                    and (centre is None or math.dist(n.spawn[:2], centre[:2]) <= radius)]
            return all(not self._alive(n, rows) and n.ordinal in rows for n in wave)
        if kind == 'hostile_dead':
            wanted = set(rule['health'])
            group = [n for n in self.script.npcs if n.maximum in wanted and n.hostile]
            return bool(group) and all(n.ordinal in rows and not self._alive(n, rows) for n in group)
        return False

    @property
    def _dwell(self):
        return self.__dict__.setdefault('_dwell_since', {})

    def tick(self, conn, entity_key):
        location = self.store.load()
        if location is None or location.path != self.script.map:
            return []
        player = tutorial_ship._location_xyz(location)
        step = S.current_step(self.store, self.prefix)
        if step == 0 and not conn.__dict__.get(f'{self.prefix}_started'):
            conn.__dict__[f'{self.prefix}_started'] = True
            S.activate(self.store, self.script, 0)
        nxt = step + 1
        if nxt < len(self.script.steps) and self._trigger(nxt, player):
            S.set_step(self.store, nxt, self.prefix)
            step = nxt
            self.log(f'    {self.prefix} step {step}: {self.rule(step).get("kind")}')
        out = []
        attr = f'{self.prefix}_step_sent'
        sent = conn.__dict__.get(attr, -1)
        ready_key = f'{self.prefix}_ready_at'
        ready_at = conn.__dict__.get(ready_key)
        if ready_at is None and getattr(conn, 'player_ready', False):
            ready_at = conn.__dict__[ready_key] = time.time() + 3.0
        if sent < step and (sent >= 0 or (ready_at is not None and time.time() >= ready_at)):
            for s in range(sent + 1, step + 1):
                for delay, wire in self.script.doors(s):
                    self.pending.append((time.time() + (delay if sent >= 0 else 0.0), wire))
                S.activate(self.store, self.script, s)
                if sent >= 0:
                    out.append(as_stream.ASInterestData(entity_key, 54, self.script.objective(s)).encode())
                if self._step_xp(s) and self._reward(s):
                    self.log(f'    {self.prefix} objective XP +{self._step_xp(s)}')
            if sent < 0:
                out.append(as_stream.ASInterestData(entity_key, 54,
                                                    self.script.objective_snapshot(step)).encode())
            conn.__dict__[attr] = step
        if conn.__dict__.get(attr, -1) >= step:
            out.extend(self._guidance(step))
        due = [w for at, w in self.pending if at <= time.time()]
        self.pending = [(at, w) for at, w in self.pending if at > time.time()]
        out.extend(due)
        exit_rule = self.script.data.get('exit')
        if (exit_rule and step >= len(self.script.steps) - 1 and self.exit_to is not None
                and not conn.__dict__.get(f'{self.prefix}_left')):
            if math.dist(player, exit_rule['at']) <= exit_rule.get('radius', 6.0):
                since = conn.__dict__.get(f'{self.prefix}_exit_since') or time.time()
                conn.__dict__[f'{self.prefix}_exit_since'] = since
                if time.time() - since >= DWELL:
                    out.extend(self.exit_to(conn))
                    conn.__dict__[f'{self.prefix}_left'] = True
                    self.log(f'    left {self.prefix}: zone change')
            else:
                conn.__dict__[f'{self.prefix}_exit_since'] = None
        return out

    def _step_xp(self, step):
        return int(self.script.steps[step].get('xp') or 0)

    def _reward(self, step):
        amount = self._step_xp(step)
        slot = self.store._slot()
        with self.store.db:
            self.store.db.execute('BEGIN IMMEDIATE')
            cur = self.store.db.execute(f'INSERT OR IGNORE INTO {self.prefix}_reward VALUES (?,?)', (slot, step))
            if cur.rowcount and amount:
                self.store._credit_tutorial_xp(slot, amount)
        return cur.rowcount == 1
