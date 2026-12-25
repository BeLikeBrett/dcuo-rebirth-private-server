"""Server-owned Ice combat for any combat map (tutorial ship, scripted instances).

Power cost and cooldown come from the exact public definitions (ice_content).
Damage is the per-hit median the retail server dealt the recorded Ice player
(live-steam-20261016-0232, the recorded player levels 5-9, index "outgoing"); it barely
moved between levels 5 and 9, so no level scaling is applied yet.
Ranges and area radii are AUTHORED (not observed): Snowball/Ice Boulder Strike
single target within RANGED, Frost Slam ("nearby enemies") and Resonating
Gale hit every living target within their radius.
Reflection: enemies hitting the player take ~49 back while it is up (ice_state).
"""
import math
import time
import ability
import ice_content as I
import player_state
import tutorial_ship

DAMAGE = {I.SNOWBALL_ID: 102, I.FROST_SLAM_ID: 160, I.ICE_BOULDER_STRIKE_ID: 163,
          I.RESONATING_GALE_ID: 37, I.REFLECTION_ID: 0}
AREA = {I.FROST_SLAM_ID: 8.0, I.RESONATING_GALE_ID: 10.0}   # authored radii
RANGED = 25.0                                                # authored single-target range
# Ice Boulder Strike's definition names no effect asset (its presentation likely
# comes from a linked definition, not traced yet). AUTHORED stand-in: the boulder
# effect from Snowball's definition.
FALLBACK_ASSET = {I.ICE_BOULDER_STRIKE_ID: b'DCFXPOWICE_GENERIC_01.ICE_BOULDER'}


class Handler:
    def __init__(self, store, actors=(), log=None, clock=None, fallback=None):
        self.store, self.actors = store, (actors if getattr(actors, "live", False) else tuple(actors))
        self.log = log or (lambda *_: None)
        self.clock = clock or time.time
        self.fallback = fallback
        self.definitions = I.definitions()

    def _targets(self, identifier, activation, xyz, living):
        if identifier in AREA:
            return [a for a in living if math.dist(xyz, a.position) <= AREA[identifier]]
        if identifier == I.REFLECTION_ID:
            return []
        in_range = [a for a in living if math.dist(xyz, a.position) <= RANGED]
        explicit = [a for a in in_range if a.entity_key == activation.split64_a0]
        if explicit:
            return explicit[:1]
        return sorted(in_range, key=lambda a: math.dist(xyz, a.position))[:1]

    def __call__(self, conn, request, bucket):
        try:
            activation = ability.decode(request)
        except ValueError:
            activation = None
        if not isinstance(activation, ability.ActivateAbilityRequest) or activation.u32_9c not in self.definitions:
            return self.fallback(conn, request, bucket) if self.fallback else None
        identifier = activation.u32_9c
        if identifier not in self.store.tray().values() or not tutorial_ship.combat_ready(self.store):
            return []
        location = self.store.load()
        if location is None or location.path not in tutorial_ship.COMBAT_MAPS:
            return []
        xyz = tutorial_ship._location_xyz(location)
        living = tuple(a for a in self.actors
                       if self.store.tutorial_actor_health(a.ordinal, a.maximum).current > 0)
        targets = self._targets(identifier, activation, xyz, living)
        if not targets and identifier not in AREA and identifier != I.REFLECTION_ID:
            return []
        row = self.definitions[identifier]
        now = self.clock()
        first = targets[0] if targets else None
        try:
            changes, rewards = self.store.apply_tutorial_actor_hits(
                {a.ordinal: DAMAGE[identifier] for a in targets if DAMAGE[identifier]},
                {a.ordinal: a.maximum for a in self.actors},
                tutorial_ship.AUTHORED_XP_PER_ACTOR,
                power_cost=row.word_04, cooldown=(identifier, now + row.word_18 / 1000), cast_at=now,
                cast=(identifier, first.ordinal if first is not None else -1, activation.u32x3_c0,
                      row.raw_20 or FALLBACK_ASSET[identifier], row.raw_3c))
        except (player_state.InsufficientPower, player_state.AbilityOnCooldown, player_state.CasterDefeated):
            return []
        if identifier == I.REFLECTION_ID:
            import ice_state
            ice_state.start(self.store, now)
        self.log(f'    authored Ice {identifier} hit count {len(changes)}; XP total {rewards.xp}')
        return []
