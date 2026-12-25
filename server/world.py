"""Zone contents served from an entity table instead of a replayed stream.

A recorded interest stream is a session: entities come and go as the recorded
player moves, other players wander through, and everything ends where that
player logged out. Replaying it leaves a stale, half-empty zone. Here the
recording is only a *source*: every entity that was ever made relevant is
harvested once (its first bootstrap), other players' characters are dropped,
and the rest is sent to the client as the zone's standing contents.

What this does not do yet: decide relevance by distance, move anything, or
create entities that were never recorded.
"""
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "tools"))

import entities   # noqa: E402
import interest   # noqa: E402
import messages   # noqa: E402

# Interface 46 is present on exactly the entities that carry a full equipment
# list and a stream of movement updates (24 in the Watchtower hub, 5 on a
# Gotham street): other players' characters. No other class has it.
PLAYER_CHARACTER_INTERFACE = 46
PER_FRAME = 24
PHYS_REQUEST = bytes.fromhex("100e0029")


def localize(command, instance):
    """The bootstrap with its physics clock at zero, re-homed into `instance` unless None."""
    import dataclasses
    import components
    out = []
    for interface_id, payload in command.components:
        if interface_id == 2:
            try:
                comp = components.read_component(2, payload)
                payload = components.Component(2, tuple(
                    components.Property(17, components.I32(0)) if p.index == 17 else p
                    for p in comp.properties)).encode()
            except Exception:
                pass
        out.append((interface_id, payload))
    key = command.entity_key if instance is None else (instance << 32) | (command.entity_key & 0xffffffff)
    return dataclasses.replace(command, entity_key=key, components=tuple(out), u32_d0=0)


def is_player_character(command):
    return any(interface == PLAYER_CHARACTER_INTERFACE for interface, _ in command.components)


PROJECTILE_MARKERS = (b"_PROJECTILE", b"MONKEYBALL")


def is_projectile(command):
    """A recorded entity whose visual (interface 6) is a projectile effect."""
    visual = dict(command.components).get(6, b"")
    return any(marker in visual for marker in PROJECTILE_MARKERS)


class ZoneContent:
    def __init__(self, messages_in_order):
        first, _ = entities.harvest(messages_in_order)
        self.dropped = sum(1 for c in first.values() if is_player_character(c))
        self.entities = [c for c in first.values() if not is_player_character(c)]
        # DCUO_DROP_PROJECTILES=1 (experiment, 2026-11-26): the recording's
        # in-flight projectiles (Ice balls/boulders, Grodd's monkey balls) are
        # transient; replaying them as standing world state is never right.
        if os.environ.get("DCUO_DROP_PROJECTILES") == "1":
            kept = [c for c in self.entities if not is_projectile(c)]
            self.dropped += len(self.entities) - len(kept)
            self.entities = kept
        # DCUO_REHOME_INSTANCE: the entities come from another session than the
        # zone entry (a synthetic zone). Keys carry the zone instance in their
        # top 32 bits and the client ignored foreign ones (tutorial ship), and
        # recorded physics frames run ahead of this server's clock, so both
        # are made local.
        # DCUO_LOCAL_CLOCK=1 does only the clock part.
        if os.environ.get("DCUO_REHOME_INSTANCE") or os.environ.get("DCUO_LOCAL_CLOCK") == "1":
            instance = os.environ.get("DCUO_REHOME_INSTANCE")
            self.entities = [localize(c, int(instance, 0) if instance else None) for c in self.entities]
        # Start this server's own clock at zero. The client ignores clock
        # samples with flag=0 (FUN_140c5f900); retaining a captured initial
        # zero flag forever stalled local instance loading in a launch test.
        self.clock = messages.physics_frame_response(0, 1)

    def frames(self):
        for start in range(0, len(self.entities), PER_FRAME):
            yield interest.frame(self.entities[start:start + PER_FRAME])

    def script(self):
        """What a fresh connection to this zone receives, keyed like a replay script."""
        opening = ([self.clock] if self.clock else []) + list(self.frames())
        return {PHYS_REQUEST: opening}
