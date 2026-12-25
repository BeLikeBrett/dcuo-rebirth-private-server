"""Authored Brainiac tutorial behavior backed by verified capture evidence.

Static entity definitions still come from the validated tutorial capture.  This
module owns progression state: player attacks near the first blocked doorway
mark the matching debris pieces destroyed, and the interest connection emits
the observed component updates for those specific entities.
"""
from __future__ import annotations

import math
import struct
import time
from dataclasses import dataclass, replace

import interest
import components
import as_stream
import ability
import avatar_components
import avatar_vitals
import quest_tracker
import cast_reply
import impact_fx
from property_variant import Change, Changes

MAP = b'PLAYROOMS/MPYR0334/MPYR0334'
# Maps where authored combat runs: the ship, plus scripted instances (instance_world.register).
COMBAT_MAPS = {MAP}
PHYS_REQUEST = bytes.fromhex('100e0029')
TRANSFORM_INTERFACE = 3
TRANSFORM_OFFSET = 176

# The objective debris blocks the north door. In two live runs
# (live-fulltutorial-20261013a, live-shipexit-20261013b) breaking pieces by
# the west wall did not advance "Clear Debris from Door"; breaking the pile
# at the north door did. The pile has two rows; the front row is what a player
# can reach and hit. Transforms are the standing entities in live-tutorial-20261010c.
DEBRIS = (
    (-42.90, -109.44, 48.76),
    (-40.60, -109.56, 48.76),
    (-38.89, -109.51, 48.76),
)
# The front row of the same barricade. Retail destroys all six capsules at the
# same moment and then removes them (live-shipexit-20261013b, t=231.5 s); only
# DEBRIS carries hit progress, so these follow when that row is complete.
DEBRIS_COMPANIONS = (
    (-41.50, -107.30, 48.76),
    (-38.30, -107.30, 48.76),
    (-44.60, -107.30, 48.76),
)
RECONNECT_REMOVAL_DELAY = 10.0
MATCH_TOLERANCE = 0.20
HIT_RADIUS = 2.65
ACTOR_HIT_RADIUS = 6.0
ACTOR_DAMAGE = 100
# Interim: two defeats reach retail level 2 (500 XP). Retail grants ~1-2 XP per
# kill and the rest on objective completion (+500 door, +1333 sentries); that
# split is not implemented yet.
AUTHORED_XP_PER_ACTOR = 250
# All 647 observed ActivateAbilityRequest messages in the accepted tutorial
# capture use these seven public weapon definitions. Do not turn arbitrary
# activations (including guessed Rage ids) into free tutorial combat damage.
VERIFIED_TUTORIAL_WEAPON_IDS = frozenset((
    519868, 519900, 519884, 2259840, 242259, 242278, 242297,
))
DESTRUCTIBLE_MAX_HEALTH = 2


@dataclass(frozen=True)
class StandingActor:
    ordinal: int
    entity_key: int
    position: tuple[float, float, float]
    current: int
    maximum: int


# Observed interest updates when a piece disappears.  These are component
# payloads, not captured player/session identifiers.

OBJECTIVE_INTERFACE = 54
OBJECTIVES = (
    (1, b"Escape Brainiac's ship"),
    (3, b'Move to Superman and Speak with Him'),
    (4, b'Clear Debris from Door'),
)


def _objective_value(key, text, completed=False):
    if type(key) is not int or not 0 <= key < 1 << 64 or len(text) > 0x1000:
        raise ValueError('invalid tutorial objective')
    prop = quest_tracker.set_objective(key,
        quest_tracker.objective(text, progress=int(completed)))
    # Compatibility helper for existing objective/automation callers; the
    # value is written by the same typed codec as full ship quests.
    return quest_tracker._encode_change(prop['changes'][0])[5:]


def objective_payload(stage, previous=None):
    """Build interface-54 property-1 map changes without captured target ids."""
    if not 0 <= stage < len(OBJECTIVES):
        raise ValueError('unknown tutorial objective stage')
    key, text = OBJECTIVES[stage]
    changes = []
    if previous is not None:
        if not 0 <= previous < len(OBJECTIVES):
            raise ValueError('unknown previous tutorial objective stage')
        old_key, old_text = OBJECTIVES[previous]
        # Retail re-sent the current entry before erasing it on both observed
        # transitions. Preserve that proven map-change shape.
        changes.append(Change(3, _objective_value(old_key, old_text, completed=True)))
        changes.append(Change(4, struct.pack('>Q', old_key)))
    changes.append(Change(3, _objective_value(key, text)))
    return bytes((1, 1)) + Changes(0, tuple(changes)).encode()


def objective_complete_payload():
    """Authored completion of verified first-door objective, with no invented next step."""
    key, text = OBJECTIVES[-1]
    changes = (Change(3, _objective_value(key, text, completed=True)),
               Change(4, struct.pack('>Q', key)))
    return bytes((1, 1)) + Changes(0, changes).encode()


def objective_message(entity_key, stage, previous=None):
    payload = (objective_complete_payload() if stage == len(OBJECTIVES)
               else objective_payload(stage, previous))
    return as_stream.ASInterestData(entity_key, OBJECTIVE_INTERFACE, payload).encode()

# Full destruction as retail sends it for every capsule of the barricade, all six
# at once (live-shipexit-20261013b, t=231.5 s; identical for each piece). The earlier
# (25: ...0003040000, 3: 010601) pair came from a recording where only two pieces
# broke; with it the capsules stayed standing and solid in the client.
DESTROY_COMPONENTS = (
    (25, bytes.fromhex('01030002000000000001050000004502001c11100000000000000000000476d3ffffffffffffffff'
                       '007ef9201102244454455354554947414d454e434b4f3130312f54455354554947414d454e434b4f31303100')),
    (59, bytes.fromhex('010200')),
)
# What retail sends as each piece dies (t=249.8-258.6 s): health 0, then interface 38.
DEATH_COMPONENTS = (
    (8, bytes.fromhex('01030000000000000000')),
    (38, bytes.fromhex('010001')),
)


def verified_spawn(messages_in_order):
    """Recover the retail player's first finite physics position in this map.

    MPYR0334 BeginZone carries a zero transform. The first AS player bootstrap
    and first client InputState agree on the actual ship spawn, so use the
    bootstrap's typed interface-2/property-22 value instead of guessing.
    """
    for direction, wire in messages_in_order:
        if direction != 'S>C' or wire[:4] != as_stream.RELEVANT:
            continue
        try:
            relevant = as_stream.decode(wire)
        except ValueError:
            continue
        for interface_id, payload in relevant.components:
            if interface_id != 2:
                continue
            try:
                component = components.read_component(2, payload)
            except ValueError:
                continue
            for prop in component.properties:
                if prop.index == 22 and isinstance(prop.value, components.ThreeU32):
                    xyz = struct.unpack('>fff', struct.pack('>III', *prop.value.bits))
                    if all(math.isfinite(value) for value in xyz) and any(xyz):
                        return prop.value.bits
    raise ValueError('tutorial capture has no verified player spawn')


def entity_position(command):
    """Return the bootstrap world position for a captured standing entity."""
    for interface_id, payload in command.components:
        if interface_id == TRANSFORM_INTERFACE and len(payload) >= TRANSFORM_OFFSET + 12:
            xyz = struct.unpack_from('>fff', payload, TRANSFORM_OFFSET)
            if all(math.isfinite(value) for value in xyz):
                return xyz
    return None


def entity_vitals(command):
    """Return typed interface-8 current/max health from a standing entity."""
    for interface_id, payload in command.components:
        if interface_id != avatar_vitals.HEALTH_INTERFACE:
            continue
        try:
            component = avatar_components.decode(interface_id, payload)
        except (ValueError, components.SchemaUnknown):
            return None
        values = {prop.index: prop.value for prop in component.properties}
        current = values.get(avatar_vitals.HEALTH_CURRENT_PROPERTY)
        maximum = values.get(avatar_vitals.HEALTH_MAX_PROPERTY)
        if not isinstance(current, avatar_components.FixedU64) or not isinstance(maximum, avatar_components.FixedU64):
            return None
        if not 0 <= current.value <= maximum.value <= 0x7fffffffffffffff or maximum.value == 0:
            return None
        return current.value, maximum.value
    return None


def standing_actors(commands):
    """Extract finite-position, non-destructible combat candidates.

    This classification is deliberately mechanical: the verified tutorial
    bootstrap distinguishes 2/2 destructibles from finite-position 800/800
    actors. It does not assign retail NPC names, factions or AI semantics.
    """
    candidates = []
    for command in commands:
        pos = entity_position(command)
        vitals = entity_vitals(command)
        if pos is None or vitals is None:
            continue
        current, maximum = vitals
        if maximum <= DESTRUCTIBLE_MAX_HEALTH:
            continue
        candidates.append((pos, command.entity_key, current, maximum))
    candidates.sort(key=lambda item: (item[0], item[1]))
    return tuple(StandingActor(i, key, pos, current, maximum)
                 for i, (pos, key, current, maximum) in enumerate(candidates))


def actor_health_frame(actor, current):
    if not 0 <= current <= actor.maximum:
        raise ValueError('invalid tutorial actor health')
    payload = avatar_vitals.health_component(current, actor.maximum)
    return interest.frame((interest.InterestData(
        actor.entity_key, avatar_vitals.HEALTH_INTERFACE, payload),))


def combat_ready(store):
    """Combat is live off the ship (scripted instances) or on it from stage 3."""
    location = store.load()
    if location is not None and location.path != MAP:
        return True
    return store.tutorial_stage() >= 3


def _actor_for_attack(location, activation, actors):
    if location is None or location.path not in COMBAT_MAPS:
        return None
    xyz = _location_xyz(location)
    in_range = [actor for actor in actors if math.dist(xyz, actor.position) <= ACTOR_HIT_RADIUS]
    if not in_range:
        return None
    explicit = [actor for actor in in_range if actor.entity_key == activation.split64_a0]
    if explicit:
        return explicit[0]
    return min(in_range, key=lambda actor: math.dist(xyz, actor.position))


def debris_keys(commands):
    """Return source entity keys in DEBRIS order, refusing ambiguous sources."""
    found = [None] * len(DEBRIS)
    for command in commands:
        pos = entity_position(command)
        if pos is None:
            continue
        matches = [i for i, target in enumerate(DEBRIS)
                   if math.dist(pos, target) <= MATCH_TOLERANCE]
        if len(matches) > 1:
            raise ValueError('ambiguous tutorial debris transform')
        if matches:
            i = matches[0]
            if found[i] is not None and found[i] != command.entity_key:
                raise ValueError('duplicate tutorial debris transform')
            found[i] = command.entity_key
    if any(key is None for key in found):
        raise ValueError('tutorial debris source is incomplete')
    if len(set(found)) != len(found):
        raise ValueError('tutorial debris entities are not unique')
    return tuple(found)


def attack_mask(location, current):
    """Apply one local weapon activation to nearby first-door debris.

    The 2.65-unit radius reproduces the observed first event: from the recorded
    player position, pieces 0 and 1 are in range while piece 2 is not.  The
    exact retail damage/health rule remains unknown; this is an authored server
    mechanic driven by the player's own position and attack.
    """
    if location is None or location.path != MAP:
        return current
    xyz = struct.unpack('>fff', struct.pack('>III', *location.bits))
    mask = current
    for i, target in enumerate(DEBRIS):
        if math.dist(xyz, target) <= HIT_RADIUS:
            mask |= 1 << i
    return mask


def zone_frame(conn):
    """This zone's physics frame (30 per second from the local clock anchor), as ship_world uses.

    A raw monotonic count was millions of frames ahead of the zone clock, and the
    client never applied removals stamped that far in the future."""
    anchor = getattr(conn, 'frame_anchor', None)
    if anchor:
        base, started, _ = anchor
        return base + int((time.monotonic() - started) * 30)
    return 0


def companion_keys(commands):
    """Entity keys of the DEBRIS_COMPANIONS present in a zone's content (missing ones left out)."""
    found = []
    for command in commands:
        pos = entity_position(command)
        if pos is not None and any(math.dist(pos, target) <= MATCH_TOLERANCE + 0.1 for target in DEBRIS_COMPANIONS):
            found.append(command.entity_key)
    return tuple(found)


def destruction_frame(keys, mask):
    commands = []
    for i, entity_key in enumerate(keys):
        if mask & (1 << i):
            commands.extend(interest.InterestData(entity_key, interface_id, payload)
                            for interface_id, payload in DESTROY_COMPONENTS)
    return interest.frame(commands) if commands else None


class AttackHandler:
    """Main-game handler that persists authored debris progression."""

    def __init__(self, store, log=None, actors=(), first_unlock=None):
        self.store = store
        self.log = log or (lambda *_: None)
        self.actors = actors if getattr(actors, "live", False) else tuple(actors)
        self.first_unlock = first_unlock

    def __call__(self, conn, request, bucket):
        try:
            activation = ability.decode(request)
        except ValueError:
            return None
        if not isinstance(activation, ability.ActivateAbilityRequest):
            return None
        if activation.u32_9c not in VERIFIED_TUTORIAL_WEAPON_IDS:
            return None
        if self.store.vitals().current==0:
            return None
        stage = self.store.tutorial_stage()
        location = self.store.load()
        on_ship = location is not None and location.path == MAP
        if on_ship and stage == 2:
            hits = attack_mask(location, 0)
            before, after, next_stage = self.store.apply_tutorial_debris_hits(hits)
            if after != before:
                self.log(f'    tutorial debris progress {before:#x}->{after:#x}')
            if next_stage == 3 and stage != next_stage:
                self.log('    tutorial first doorway cleared')
            return None
        if (on_ship and stage < 3) or not self.actors:
            return None
        actor = _actor_for_attack(location, activation, self.actors)
        if actor is None:
            return None
        import combat_numbers
        import fire_state
        import player_state
        measured = combat_numbers.weapon(activation.u32_9c, self.store.character().level)
        damage, gain = measured or (ACTOR_DAMAGE, 0)
        damage = min(actor.maximum, fire_state.weapon_damage(self.store, damage, time.time()))
        try:
            before, after, defeated, rewards = self.store.apply_tutorial_actor_hit(
                actor.ordinal, actor.maximum, damage,
                {other.ordinal: other.maximum for other in self.actors}, AUTHORED_XP_PER_ACTOR,
                unlock=self.first_unlock, supercharge_gain=gain)
        except player_state.CasterDefeated:
            return None
        if after != before:
            self.log(f'    tutorial actor {actor.ordinal} health {before}->{after}')
        if defeated:
            self.log(f'    tutorial authored XP total {rewards.xp}')
            if rewards.combat_complete:
                self.log(f'    tutorial authored combat clear; XP total {rewards.xp}')
                if self.first_unlock is not None:
                    self.log('    tutorial authored first power unlock persisted')
        return None  # retain the normal/captured ability response path


class InterestPush:
    """Interest-server tick source for newly destroyed debris pieces."""

    def __init__(self, store, keys, log=None, actors=(), companions=(), people=None):
        self.companions = tuple(companions)
        self.store = store
        self.keys = tuple(keys)
        self.log = log or (lambda *_: None)
        self.actors = actors if getattr(actors, "live", False) else tuple(actors)
        import holds
        self.holds = holds.Zone(store, people, MAP)

    def __call__(self, conn):
        # Wait until the standing-entity bootstrap has been requested once.
        if not getattr(conn, 'replay_served', {}).get(PHYS_REQUEST):
            return ()
        out = self.holds.tick(conn, zone_frame(conn))
        current = self.store.tutorial_debris()
        sent = getattr(conn, 'tutorial_debris_sent', 0)
        pending = current & ~sent
        if pending:
            frame = destruction_frame(self.keys, pending)
            conn.tutorial_debris_sent = sent | pending
            self.log(f'    tutorial interest push debris mask {pending:#x}')
            if frame is not None:
                out.append(frame)
            # Retail ends each destroyed piece with EntityIrrelevant (removal); without
            # it the pieces kept standing in the doorway, most visibly after a reconnect.
            # Freshly destroyed pieces go after their destruction effect. On a (re)connect
            # (nothing sent yet) they wait for the map: removals 0.2 s after the
            # bootstraps were dropped by a still-loading client.
            delay = 3.0 if sent else RECONNECT_REMOVAL_DELAY
            removals = conn.__dict__.setdefault('tutorial_debris_removals', [])
            for index, key in enumerate(self.keys):
                if key and pending & (1 << index):
                    removals.append((time.monotonic() + delay, key))
            full = (1 << len(self.keys)) - 1
            if self.companions and current & full == full:
                companions = destruction_frame(self.companions, (1 << len(self.companions)) - 1)
                if companions is not None:
                    out.append(companions)
                removals.extend((time.monotonic() + delay, key) for key in self.companions)
                self.log(f'    tutorial interest push destroyed {len(self.companions)} companion capsules')
        due = [k for at, k in getattr(conn, 'tutorial_debris_removals', ()) if at <= time.monotonic()]
        if due:
            conn.tutorial_debris_removals = [(at, k) for at, k in conn.tutorial_debris_removals
                                             if at > time.monotonic()]
            import frame_events
            # retail per piece: health 0 (interface 8) and interface 38 = 010001, then the removal
            dying = [interest.InterestData(key, interface_id, payload).encode()
                     for key in due for interface_id, payload in DEATH_COMPONENTS]
            out.append(interest.frame_encoded(tuple(dying) + tuple(
                frame_events.EntityIrrelevant(1, key, 1, zone_frame(conn) & 0xffffffff).encode()
                for key in due)))
            self.log(f'    tutorial interest push removed {len(due)} debris pieces')
        actor_sent = dict(getattr(conn, 'tutorial_actor_health_sent', {}))
        for actor in self.actors:
            health = self.store.tutorial_actor_health(actor.ordinal, actor.maximum)
            previous = actor_sent.get(actor.ordinal, actor.maximum)
            if health.current == previous:
                continue
            out.append(actor_health_frame(actor, health.current))
            actor_sent[actor.ordinal] = health.current
            self.log(f'    tutorial interest push actor {actor.ordinal} health {health.current}')
        conn.tutorial_actor_health_sent = actor_sent
        out.extend(self.cast_frames(conn))
        return tuple(out)

    def cast_frames(self, conn):
        """The player's own power visuals: body move, constructs, aura, idle ring."""
        out = []
        casts = self.store.pop_tutorial_casts()
        import managed_fx
        import hope_power
        target_effects = conn.__dict__.setdefault('hope_target_effects', {})
        for actor_key, until in tuple(target_effects.items()):
            if time.monotonic() >= until:
                out.append(interest.frame_encoded((managed_fx.managed_stop(actor_key).encode(),)))
                del target_effects[actor_key]
        ring_at = conn.__dict__.setdefault('hope_ring_at', time.monotonic() + 5)   # after the avatar loads
        if time.monotonic() >= ring_at and not getattr(conn, 'hope_ring_sent', False) \
                and getattr(conn,'hope_effect_deadline',None) is None \
                and getattr(conn,'owned_fx_deadline',None) is None \
                and hope_power.is_hope(self.store):
            import owned_character
            conn.hope_ring_sent = True     # the managed slot holds it until stopped: always lit
            out.append(interest.frame_encoded((managed_fx.managed_start(
                owned_character.entity_key(self.store.character()), hope_power.RING_FX).encode(),)))
            self.log('    Hope ring glow started')
        hope_deadline = getattr(conn,'hope_effect_deadline',None)
        if hope_deadline is not None and time.monotonic() >= hope_deadline:
            import owned_character
            caster=owned_character.entity_key(self.store.character())
            out.append(interest.frame_encoded((managed_fx.managed_start(caster,hope_power.RING_FX).encode(),)))
            conn.hope_effect_deadline=None
            conn.hope_aura=None
            conn.hope_ring_sent=True
        deadline = getattr(conn,'owned_fx_deadline',None)
        if deadline is not None and time.monotonic() >= deadline:
            import owned_character
            caster=owned_character.entity_key(self.store.character())
            out.append(interest.frame_encoded((managed_fx.managed_stop(caster).encode(),)))
            conn.owned_fx_deadline=None
            self.log('    expired owned Rage tell FX')
        if casts:
            import owned_character
            caster = owned_character.entity_key(self.store.character())
            by_ordinal = {actor.ordinal: actor for actor in self.actors}
            for cast in casts:
                actor = by_ordinal.get(cast.actor)
                if actor is None and hasattr(self.actors, 'npc'):
                    # the killing blow: no longer a target, but still standing there on screen
                    actor = self.actors.npc(cast.actor)
                if actor is None and cast.actor != -1:
                    self.log('    dropped authored cast event for missing tutorial actor')
                    continue
                target = actor.entity_key if actor is not None else 0xffffffffffffffff
                wire = cast_reply.authored(
                    caster, cast.ability, target,
                    cast.primary_asset, cast.secondary_asset, cast.vector).encode()
                import fire_content
                import rage_content
                import hope_power
                definitions = {**fire_content.catalog(), **{row.identifier: row for row in rage_content.DEFINITIONS},
                               **hope_power.BY_ID}
                choices = self.store.choices()
                if cast.ability in definitions and choices is not None:
                    wire = cast_reply.from_definition(caster, definitions[cast.ability], target,
                                                      choices['weapon'], choices['movement'], cast.vector).encode()
                    anchor = getattr(conn, 'frame_anchor', None)
                    if anchor is not None:
                        base, started, _ = anchor
                        frame = ((base + int((time.monotonic() - started) * 30) + (1 << 31)) & 0xffffffff) - (1 << 31)
                        wire = replace(cast_reply.decode(wire), i32_140=frame).encode()
                if cast.ability in hope_power.BY_ID:
                    power = hope_power.PRESENTATION_BY_ID[cast.ability]
                    if power.layers:
                        # Choreographed move: the aura keeps burning under the whole chain (sent
                        # only when it changes) and each layer goes out on its own beat. A newer
                        # move drops what the previous one had not shown yet.
                        now = time.monotonic()
                        frame = [wire]
                        if power.aura and (getattr(conn, 'hope_aura', None) != power.aura
                                           or now >= getattr(conn, 'hope_aura_until', 0)):
                            frame.append(managed_fx.managed_start(caster, power.aura).encode())
                            conn.hope_aura, conn.hope_aura_until = power.aura, now + 3.0   # it burns out after 4 s
                        conn.hope_timeline = []
                        for delay, who, fx in power.layers:
                            if who == 'target' and actor is None:
                                continue
                            layer = (impact_fx.attached(actor.entity_key, fx, caster) if who == 'target'
                                     else impact_fx.attached(caster, fx, target)).encode()
                            if delay:
                                conn.hope_timeline.append((now + delay, layer))
                            else:
                                frame.append(layer)
                        conn.hope_effect_deadline = now + power.effect_seconds
                        conn.hope_pending_effect = conn.owned_fx_deadline = None
                        out.append(interest.frame_encoded(frame))
                        self.log(f'    tutorial interest push Hope {power.name} choreography')
                        continue
                    conn.hope_timeline = conn.hope_aura = None
                    # Let the attack reach its throw/kick beat before starting
                    # the construct. The one pending presentation belongs to
                    # the newest cast, just like the native managed actor slot.
                    effects = [managed_fx.managed_start(caster,power.caster_fx[0]).encode()]
                    effects += [impact_fx.attached(caster,fx,target).encode() for fx in power.caster_fx[1:]]
                    target_keys = ()
                    if actor is not None:
                        # These groups need the managed path used by the
                        # successful isolated probes. Bound persistent groups
                        # (notably the lantern column) to a short hit flash.
                        effects += [managed_fx.managed_start(actor.entity_key, fx).encode() for fx in power.target_fx]
                        target_keys = (actor.entity_key,) if power.target_fx else ()
                    # Healing reaches the client through the vitals push. A heal CombatReport
                    # built from the recorded 'player_power' (Fire) template showed no number
                    # and is a likely source of the orange flames seen in hope-20261014l/m.
                    healed = hope_power.last_heal(self.store) if power.heal_fraction else 0
                    # One native managed slot: the cast replaces the idle ring,
                    # then returns to it after a bounded presentation window.
                    due=time.monotonic()+power.effect_delay
                    conn.hope_effect_deadline=due+power.effect_seconds
                    conn.hope_pending_effect=(due,interest.frame_encoded(effects),target_keys) if power.effect_delay else None
                    if not power.effect_delay:
                        target_effects.update((key, due+0.8) for key in target_keys)
                    conn.owned_fx_deadline=None
                    out.append(interest.frame_encoded([wire] + ([] if power.effect_delay else effects)))
                    self.log(f'    tutorial interest push Hope {power.name} visual (heal {healed})')
                    continue
                if cast.ability in rage_content.BY_ID:
                    power=rage_content.BY_ID[cast.ability]
                    tell = cast.primary_asset
                    effects = [wire, managed_fx.managed_start(caster,tell).encode()]
                    # Native tell slot replaces the prior resource. A single
                    # current deadline cannot retain a stale replacement timer.
                    conn.owned_fx_deadline=time.monotonic()+max(2,power.duration)
                    conn.hope_effect_deadline=None
                    conn.hope_pending_effect=None
                elif cast.ability in fire_content.numbers():
                    fx = fire_content.numbers()[cast.ability]['effects']
                    effects = [wire]
                    if fx['caster']:
                        effects.append(impact_fx.attached(caster, fx['caster'].encode(), target).encode())
                    if fx['target'] and actor is not None:
                        effects.append(impact_fx.attached(actor.entity_key, fx['target'].encode(), caster).encode())
                else:
                    effects = [wire, impact_fx.attached(caster, cast.primary_asset, target).encode()]
                if cast.ability in definitions and cast.ability not in fire_content.numbers() and actor is not None:
                    impacts = definitions[cast.ability].strings_368
                    if impacts:
                        effects.append(impact_fx.attached(actor.entity_key, impacts[0], caster).encode())
                out.append(interest.frame_encoded(effects))
                self.log('    tutorial interest push authored cast visual')
        timeline = getattr(conn, 'hope_timeline', None)
        if timeline:
            now = time.monotonic()
            ready = [layer for due, layer in timeline if due <= now]
            if ready:
                out.append(interest.frame_encoded(ready))
                conn.hope_timeline = [row for row in timeline if row[0] > now]
        pending = getattr(conn, 'hope_pending_effect', None)
        if pending is not None and time.monotonic() >= pending[0]:
            if time.monotonic() < (getattr(conn, 'hope_effect_deadline', None) or 0):
                out.append(pending[1])
                target_effects.update((key,time.monotonic()+0.8) for key in pending[2])
            conn.hope_pending_effect=None
        return tuple(out)


def _location_xyz(location):
    return struct.unpack('>fff', struct.pack('>III', *location.bits))


class MovementHandler:
    """Wrap normal movement persistence with verified early objective triggers."""

    def __init__(self, store, base, log=None):
        self.store = store
        self.base = base
        self.log = log or (lambda *_: None)

    def __call__(self, conn, request, bucket):
        result = self.base(conn, request, bucket)
        if not getattr(conn, 'player_ready', False):
            return result
        location = self.store.load()
        if location is None or location.path != MAP:
            return result
        stage = self.store.tutorial_stage()
        next_stage = stage
        if stage == 0:
            # In the live run this transition happened before active navigation;
            # first accepted player movement is a deterministic local boundary.
            next_stage = 1
        # Stage 2 starts when you have talked to Superman (holds.py).
        if next_stage != stage:
            self.store.set_tutorial_stage(next_stage)
            self.log(f'    tutorial objective stage {stage}->{next_stage}')
        return result


class MainPush:
    """Main-game tick source for the local avatar's objective component."""

    def __init__(self, store, log=None, actors=(), ship=None, instances=()):
        self.store = store
        self.instances = tuple(instances)
        self.log = log or (lambda *_: None)
        self.actors = actors if getattr(actors, "live", False) else tuple(actors)
        self._guided = None
        self.ship = ship
        import holds
        self.holds = holds.Main(store, MAP, self.log, ship and ship.script.npcs, lambda hold: ship and ship.interacted())

    def _guidance(self, stage):
        import tutorial_guidance
        record = self.store.character()
        power = record.references[1].raw_08.decode('latin-1') if len(record.references) > 1 else None
        wires = tutorial_guidance.for_stage(stage, power)
        if wires:
            self.log(f'    tutorial guidance: {len(wires)} messages for stage {stage}')
        return wires

    def __call__(self, conn):
        if not getattr(conn, 'player_ready', False):
            return ()
        held = self.holds.tick()
        location = self.store.load()
        if location is None or location.path not in COMBAT_MAPS:
            return tuple(held)
        import fire_combat
        fire_combat.tick(self.store, time.time())
        self.store.regenerate_health(time.time())
        import rage_combat
        rage_combat.tick(self.store,self.actors,time.time())
        import owned_character
        key = owned_character.entity_key(self.store.character())
        out = held
        health=self.store.vitals()
        health_now=(health.current,health.maximum)
        health_sent=getattr(conn,'owned_health_sent',health_now)
        if health_sent != health_now:
            out.append(as_stream.ASInterestData(key,8,
                avatar_vitals.health_component(*health_now)).encode())
        conn.owned_health_sent=health_now
        sc=self.store.supercharge()
        if getattr(conn,'owned_supercharge_sent',sc)!=sc:
            import progression
            out.append(as_stream.ASInterestData(key,8,progression.supercharge_component(*sc)).encode())
        conn.owned_supercharge_sent=sc
        stage = self.store.tutorial_stage()
        xp = self.store.tutorial_rewards().xp
        xp_sent = getattr(conn, 'owned_xp_sent', None)
        if xp_sent is not None and xp_sent != xp:
            import avatar_experience
            out.append(as_stream.ASInterestData(key, avatar_experience.INTERFACE,
                                               avatar_experience.component(xp)).encode())
            out.append(as_stream.ASInterestData(key, avatar_vitals.LEVEL_INTERFACE,
                                               avatar_vitals.level_component(self.store.character().level)).encode())
            conn.owned_xp_sent = xp
            self.log(f'    authored experience push total {xp}')
        for instance in self.instances:
            out.extend(instance.tick(conn, key))
        if self.ship is not None:
            out.extend(self.ship.tick(conn, key))
        elif location.path == MAP:
            sent = getattr(conn, 'tutorial_stage_sent', None)
            if sent != stage:
                previous = sent if sent is not None and 0 <= sent < len(OBJECTIVES) else None
                out.append(objective_message(key, stage, previous))
                conn.tutorial_stage_sent = stage
                self.log(f'    tutorial objective push stage {stage}')
            # Guidance is sent once per stage reached while this server runs. The
            # first objective push can already be stage 1 (the 0->1 change happens
            # on the first input), so "previously sent" cannot gate it.
            if self._guided is None:
                self._guided = stage if sent is not None else min(stage, 0)
            for reached in range(self._guided + 1, stage + 1):
                out.extend(self._guidance(reached))
            self._guided = max(self._guided, stage)
            complete = self.store.tutorial_rewards().combat_complete
            if complete and getattr(conn, 'tutorial_combat_sent', True) is False:
                import tutorial_guidance
                out.extend(self._guidance(tutorial_guidance.SENTRIES_DEFEATED))
            conn.tutorial_combat_sent = complete

        power = self.store.regenerate_power(time.time())
        power_now = (power.current, power.maximum)
        power_sent = getattr(conn, 'owned_power_sent', None)
        if power_sent is not None and power_sent != power_now:
            out.append(as_stream.ASInterestData(
                key, avatar_vitals.HEALTH_INTERFACE,
                avatar_vitals.power_component(power.current, power.maximum)).encode())
            conn.owned_power_sent = power_now
            self.log(f'    authored power resource push {power.current}/{power.maximum}')

        learned = self.store.learned_abilities()
        known_sent = getattr(conn, 'owned_known_sent', None)
        tray = self.store.tray()
        tray_now = tuple(sorted(tray.items()))
        tray_sent = getattr(conn, 'owned_tray_sent', tray_now)
        if known_sent is not None and (tuple(known_sent) != learned or tray_sent != tray_now):
            import avatar_tables
            import cast_components
            known = tuple(dict.fromkeys((*owned_character.STARTER_KNOWN, *learned)))
            out.append(as_stream.ASInterestData(
                key, 9, cast_components.known_component((*known, *tray.values()))).encode())
            out.append(as_stream.ASInterestData(
                key, 32, avatar_tables.lists_component(tray, known)).encode())
            record=self.store.character()
            if len(record.references)>1 and record.references[1].raw_08==b'Rage':
                import rage_content
                out.append(as_stream.ASInterestData(key,28,
                    rage_content.trait_component(record.level,learned,self.store.skill_points())).encode())
            previous_known = set(known_sent)
            newly_learned = tuple(identifier for identifier in learned if identifier not in previous_known)
            conn.owned_known_sent = learned
            self.log(f'    authored learned-ability state push count {len(learned)}')
            import rage_content
            import hope_power
            notification = rage_content.learned_notification(newly_learned) or \
                hope_power.learned_notification(newly_learned)
            if notification is None:
                import fire_content
                notification = fire_content.learned_notification(newly_learned)
            if notification is None:
                import ice_content
                notification = ice_content.learned_notification(newly_learned)
            if notification is not None:
                out.append(notification)
                self.log('    authored learned-power notification push')
        conn.owned_tray_sent = tray_now
        return tuple(out)
