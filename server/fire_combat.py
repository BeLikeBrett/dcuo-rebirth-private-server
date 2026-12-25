"""Fire casts: who is hit, for how much, and what stays behind (fire_state).

All numbers come from data/fire-numbers.json; each value there says whether it was measured or estimated.
Not simulated: knockdown, pulls, control effects, taunts and the tank role.
"""
import math
import struct
import time

import ability
import combat_numbers
import fire_content
import fire_state
import player_state
import rage_state
import tutorial_ship


class Handler:
    def __init__(self, store, actors=(), log=None, clock=None, fallback=None):
        self.store, self.actors = store, (actors if getattr(actors, "live", False) else tuple(actors))
        self.log = log or (lambda *_: None)
        self.clock = clock or time.time
        self.fallback = fallback

    @staticmethod
    def _targets(power, location, chosen, living):
        """The actors a cast reaches, the main target first."""
        shape = power['shape']
        if shape == 'self':
            return []
        here = tutorial_ship._location_xyz(location)
        if shape in ('target', 'target_area'):
            near = [a for a in living if math.dist(here, a.position) <= power['range']]
            main = next((a for a in near if a.entity_key == chosen), None) or \
                min(near, key=lambda a: math.dist(here, a.position), default=None)
            if main is None or shape == 'target':
                return [main] if main else []
            centre = main.position
        else:
            centre = here
        reached = [a for a in living if math.dist(centre, a.position) <= power['radius']]
        if shape == 'cone':
            facing = struct.unpack('>fff', struct.pack('>III', *location.direction))
            length = math.hypot(*facing)
            reached = [a for a in reached if sum((p - h) * f for p, h, f in zip(a.position, here, facing))
                       >= 0.5 * math.dist(here, a.position) * length]
        return sorted(reached, key=lambda a: math.dist(centre, a.position))[:power['max_targets']]

    def __call__(self, conn, request, bucket):
        try:
            activation = ability.decode(request)
        except ValueError:
            activation = None
        if not isinstance(activation, ability.ActivateAbilityRequest) or activation.u32_9c not in fire_content.numbers():
            return self.fallback(conn, request, bucket) if self.fallback else None
        identifier = activation.u32_9c
        if identifier not in self.store.tray().values() or not tutorial_ship.combat_ready(self.store):
            return []
        location = self.store.load()
        if location is None or location.path not in tutorial_ship.COMBAT_MAPS:
            return []
        power = fire_content.numbers()[identifier]
        living = [a for a in self.actors if self.store.tutorial_actor_health(a.ordinal, a.maximum).current > 0]
        targets = self._targets(power, location, activation.split64_a0, living)
        if not targets and power['shape'] in ('target', 'target_area'):
            return []
        might = combat_numbers.might(self.store.character().level)
        share = combat_numbers.share(len(targets))
        damage = max(1, round(power['hit'] * might * share)) if power.get('hit') else 0
        now = self.clock()
        effect = power['effects']['caster'] or power['effects']['target']
        try:
            changes, rewards = self.store.apply_tutorial_actor_hits(
                {a.ordinal: damage for a in targets} if damage else {},
                {a.ordinal: a.maximum for a in self.actors},
                tutorial_ship.AUTHORED_XP_PER_ACTOR,
                power_cost=power['cost'], cooldown=(identifier, now + power['cooldown_ms'] / 1000), cast_at=now,
                cast=(identifier, targets[0].ordinal if targets else -1, activation.u32x3_c0, effect.encode(), b''),
                fire_cast=(identifier, tuple(a.ordinal for a in targets), might, share))
        except (player_state.InsufficientPower, player_state.AbilityOnCooldown, player_state.CasterDefeated,
                rage_state.InsufficientSupercharge):
            return []
        self.log(f"    Fire {power['name']}: {len(targets)} reached, {len(changes)} hurt; XP total {rewards.xp}")
        return []


def tick(store, now):
    """Fire's healing over time. Its damage over time ticks with Rage's (rage_combat.tick)."""
    fire_state.tick_heals(store, now)
