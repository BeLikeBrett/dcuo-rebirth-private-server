"""Server-owned Fire starter combat on the authored tutorial encounter slice.

Costs/cooldowns and rendering fields come from exact public ability definitions.
Damage and bounded AoE are authored mechanics pending full retail correlation.
"""
import math
import time
import ability
import fire_content
import player_state
import tutorial_ship

DAMAGE = {fire_content.FLASHPOINT_ID: 125, fire_content.DETONATE_ID: 100, fire_content.ENFLAME_ID: 80}
AOE_IDS = (fire_content.FLASHPOINT_ID, fire_content.ENFLAME_ID)


class Handler:
    def __init__(self, store, actors=(), log=None, clock=None, fallback=None):
        self.store, self.actors = store, (actors if getattr(actors, "live", False) else tuple(actors))
        self.log = log or (lambda *_: None)
        self.clock = clock or time.time
        self.fallback = fallback
        self.definitions = fire_content.definitions()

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
        living = tuple(other for other in self.actors
                       if self.store.tutorial_actor_health(other.ordinal, other.maximum).current > 0)
        if identifier in AOE_IDS:
            xyz = tutorial_ship._location_xyz(location)
            targets = [other for other in living
                       if math.dist(xyz, other.position) <= tutorial_ship.ACTOR_HIT_RADIUS]
            actor = targets[0] if targets else None
        else:
            actor = tutorial_ship._actor_for_attack(location, activation, living)
            if actor is None:
                return []
            targets = [actor]
        row = self.definitions[identifier]
        now = self.clock()
        try:
            changes, rewards = self.store.apply_tutorial_actor_hits(
                {other.ordinal: DAMAGE[identifier] for other in targets},
                {other.ordinal: other.maximum for other in self.actors},
                tutorial_ship.AUTHORED_XP_PER_ACTOR,
                power_cost=row.word_04, cooldown=(identifier, now + row.word_18 / 1000), cast_at=now,
                cast=(identifier, actor.ordinal if actor is not None else -1, activation.u32x3_c0, row.raw_20, row.raw_3c),
                burning_until=now + 6 if identifier == fire_content.ENFLAME_ID else None,
                burning_bonus=50 if identifier == fire_content.DETONATE_ID else 0)
        except (player_state.InsufficientPower, player_state.AbilityOnCooldown, player_state.CasterDefeated):
            return []
        self.log(f'    authored Fire hit count {len(changes)}; XP total {rewards.xp}')
        return []


def tick_burning(store, actors, now):
    """Authored six one-second ticks, durable across reconnects and two callers."""
    maxima = {actor.ordinal: actor.maximum for actor in actors}
    for actor, expected in store.pending_burning_ticks(now):
        if actor in maxima:
            store.apply_tutorial_actor_hits({actor: 20}, maxima, tutorial_ship.AUTHORED_XP_PER_ACTOR,
                                           burning_tick=(actor, expected, now))
