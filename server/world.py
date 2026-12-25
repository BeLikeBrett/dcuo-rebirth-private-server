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


PASSING = {14, 30}      # interfaces of what somebody fired or cast: shots, dropped things, force fields


def is_passing(command):
    """Something that was only there for a moment (an ice bolt, Grodd's rage attack), so not part of the place."""
    return any(interface in PASSING for interface, _ in command.components)


class ZoneContent:
    def __init__(self, messages_in_order):
        first, _ = entities.harvest(messages_in_order)
        self.dropped = sum(1 for c in first.values() if is_player_character(c))
        self.entities = [c for c in first.values() if not is_player_character(c) and not is_passing(c)]
        # Recorded people and things carry the official server's clock ("appeared at frame 2437297"). Ours
        # starts at zero, and the client shows nobody whose moment has not come, so everything appears at zero.
        # DCUO_REHOME_INSTANCE: they come from another session than the zone entry (a synthetic zone). Keys
        # carry the zone instance in their top 32 bits and the client ignored foreign ones (tutorial ship).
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
