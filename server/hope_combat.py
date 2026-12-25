"""Owned Hope activation (hope_power): Pacifying Strike, Resolute Assault, Guiding Light.

Damage powers hit one foe within reach (an explicit target, else the nearest hostile,
else the nearest prop); Pacifying Strike applies Hope Mark. Guiding Light heals the
caster. Authored private-server numbers on the tutorial encounter.
"""
import math
import time
import ability
import hope_power as H
import hope_combo as C
from dataclasses import replace
import player_state
import ship_world
import tutorial_ship as T


class Handler:
    def __init__(self, store, actors=(), log=None, clock=None, fallback=None):
        self.store, self.actors = store, (actors if getattr(actors, "live", False) else tuple(actors))
        self.log = log or (lambda *_: None)
        self.clock = clock or time.time
        self.fallback = fallback
        self.buffered = None
        self.impacts = []

    def _here(self, location):
        """The enemies on the player's map. Elsewhere (the open city) powers still play, as practice:
        they hit nobody and cost nothing."""
        return self.actors if location is not None and location.path in T.COMBAT_MAPS else ()

    def _land(self, power, ordinal):
        """The hit of a choreographed move, applied when the picture shows it connecting."""
        location = self.store.load()
        if location is None:
            return
        xyz = T._location_xyz(location)
        alive = [a for a in self._here(location) if self.store.tutorial_actor_health(a.ordinal, a.maximum).current > 0]
        hits = {a.ordinal: power.damage for a in alive if a.ordinal == ordinal
                or (power.area and self._foe(a) and math.dist(xyz, a.position) <= power.area)}
        if hits:
            self.store.apply_tutorial_actor_hits(hits, {a.ordinal: a.maximum for a in self.actors},
                                                 T.AUTHORED_XP_PER_ACTOR)
        self.log(f'    Hope {power.name} landed: {power.damage} on {len(hits)}')

    def flush(self, conn):
        """Main-process tick: land due hits and play a buffered combo input once its beat arrives."""
        now = self.clock()
        due = [row for row in self.impacts if row[0] <= now]
        if due:
            self.impacts = [row for row in self.impacts if row[0] > now]
            for _, power, ordinal in due:
                self._land(power, ordinal)
        if self.buffered is None or self.buffered[2] is not conn or self.clock() < self.buffered[0]:
            return []
        _, state, conn, activation, request, bucket = self.buffered
        self.buffered = None
        if C.snapshot(self.store) != state:
            return []                    # the chain moved on or ended meanwhile
        return self._combo(conn, activation, request, bucket, state) or []

    def _foe(self, actor):
        """An enemy rather than a destructible prop. Instances number theirs differently from the ship."""
        npc = self.actors.npc(actor.ordinal) if hasattr(self.actors, 'npc') else None
        return npc.hostile if npc is not None else actor.ordinal < ship_world.PROP_BASE

    def _target(self, location, activation, reach):
        xyz = T._location_xyz(location)
        living = [a for a in self._here(location) if self.store.tutorial_actor_health(a.ordinal, a.maximum).current > 0]
        if not T.combat_ready(self.store):
            living = []
        in_range = [a for a in living if math.dist(xyz, a.position) <= reach]
        if activation.split64_a0 not in (0, 0xffffffffffffffff):
            explicit = [a for a in in_range if a.entity_key == activation.split64_a0]
            return explicit[0] if explicit else None    # never redirect an explicit miss
        foes = [a for a in in_range if self._foe(a)] or in_range
        return min(foes, key=lambda a: math.dist(xyz, a.position)) if foes else None

    def __call__(self, conn, request, bucket):
        try:
            activation = ability.decode(request)
        except ValueError:
            activation = None
        if not isinstance(activation, ability.ActivateAbilityRequest):
            return self.fallback(conn, request, bucket) if self.fallback else None
        identifier = activation.u32_9c
        state = C.snapshot(self.store)
        if identifier not in H.BY_ID:
            if identifier in C.MELEE_IDS and state is not None:
                return self._combo(conn, activation, request, bucket, state)
            if state is not None and identifier in C.RANGE_IDS:
                C.cancel(self.store, state)
            return self.fallback(conn, request, bucket) if self.fallback else None
        # Internal playback definitions are never directly activatable, even if
        # a caller manually inserted one into known abilities and the tray.
        if identifier not in H.POWER_BY_ID:
            return []
        if identifier not in self.store.learned_abilities() or identifier not in self.store.tray().values():
            self.log('    rejected unowned or unslotted Hope activation')
            return []
        location = self.store.load()
        vitals = self.store.vitals()
        if location is None or vitals.current == 0:
            if state is not None:
                C.cancel(self.store, state)
            return []
        now = self.clock()
        if now < self.store.ability_ready_at(identifier):
            return []
        power, row = H.POWER_BY_ID[identifier], H.BY_ID[identifier]
        target = self._target(location, activation, power.reach) if power.damage else None
        hits = {target.ordinal: power.damage} if target and not power.impact else {}
        try:
            self.store.apply_tutorial_actor_hits(
                hits, {a.ordinal: a.maximum for a in self.actors},
                T.AUTHORED_XP_PER_ACTOR,
                power_cost=row.word_04 if location.path in T.COMBAT_MAPS else 0,
                cooldown=(identifier, now + row.word_18 / 1000), cast_at=now,
                cast=(identifier, target.ordinal if target else -1, activation.u32x3_c0, row.raw_20, b''),
                hope_cast=identifier,
                hope_combo_step=C.Transition(None,identifier,now,target.ordinal if target else -1,
                                             activation.i32_e4))
        except (player_state.InsufficientPower, player_state.AbilityOnCooldown, player_state.CasterDefeated):
            self.log('    rejected Hope resource/cooldown')
            return []
        if power.impact:
            self.impacts.append((now + power.impact, power, target.ordinal if target else -1))
        healed = H.last_heal(self.store)
        marked = target is not None and power.marks and target.ordinal in H.marks(self.store, now)
        self.log(f'    authored Hope {power.name} damage {power.damage if target else 0} heal {healed}'
                 f'{" Hope Mark" if marked else ""}')
        return []

    def _combo(self, conn, activation, request, bucket, state):
        now = self.clock()
        location = self.store.load()
        if (location is None or self.store.vitals().current == 0
                or not T.combat_ready(self.store)):
            C.cancel(self.store,state)
            return []
        if not C.active(state,now):
            C.cancel(self.store,state)
            return self.fallback(conn,request,bucket) if self.fallback else None
        inputs = H.COMBO_INPUTS.get(state.root,())
        kind = 'tap' if activation.u32_9c in C.TAP_IDS else 'hold'
        if now - state.updated < H.beat(state.root, state.stage) - 1e-6:
            # Still inside the move: remember the latest input and play it exactly on the beat,
            # so a chain flows without frame-perfect timing and mashing never breaks it.
            self.buffered = (state.updated + H.beat(state.root, state.stage), state, conn, activation, request, bucket)
            return []
        if (state.stage >= len(inputs) or inputs[state.stage] != kind
                or now-state.updated < C.MIN_INTERVAL-1e-9
                or not C.newer_frame(activation.i32_e4,state.last_frame)):
            C.cancel(self.store,state)
            self.log('    Hope combo cancelled by wrong, early or repeated melee input')
            return []
        power = H.COMBO_SEQUENCES[state.root][state.stage]
        xyz = T._location_xyz(location)
        preferred = next((a for a in self._here(location) if a.ordinal == state.target
                          and self.store.tutorial_actor_health(a.ordinal,a.maximum).current > 0
                          and math.dist(xyz,a.position) <= power.reach),None)
        # Followups prefer the original living enemy, then choose a nearby foe.
        target = preferred or self._target(location,replace(activation,split64_a0=0),power.reach)
        hits = {target.ordinal: power.damage} if target and not power.impact else {}
        transition = C.Transition(state,state.root,now,target.ordinal if target else -1,activation.i32_e4)
        try:
            self.store.apply_tutorial_actor_hits(
                hits,{a.ordinal:a.maximum for a in self.actors},
                T.AUTHORED_XP_PER_ACTOR,cast_at=now,
                cast=(power.identifier,target.ordinal if target else -1,activation.u32x3_c0,power.caster_fx[0],b''),
                hope_cast=power.identifier,hope_combo_step=transition)
        except (C.StaleCombo,player_state.CasterDefeated):
            self.log('    rejected stale Hope combo')
            return []
        if power.impact:
            self.impacts.append((now + power.impact, power, target.ordinal if target else -1))
        self.log(f'    authored Hope combo {power.name} damage {power.damage if target else 0}')
        return []
