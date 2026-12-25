#!/usr/bin/env python3
"""Harvest entity bootstraps from a recorded interest stream.

    entities.py CAPTURE PEER            # summary by entity-key class

An interest frame is a run of commands with no lengths, so an undecoded
command type normally ends parsing of that frame. EntityRelevant commands are
self-validating (length-prefixed, compressed, strict layout), so this scans
each frame for their header and keeps every one that decodes completely.
Nothing here prints entity keys or component bytes.
"""
import collections
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [HERE, os.path.join(HERE, "..", "server")]
import interest  # noqa: E402


def relevant_in(frame_message):
    """Every EntityRelevant in one interest frame, in order."""
    body, _ = interest._read_blob(frame_message, 4)
    out, at = [], 0
    while True:
        at = body.find(interest.RELEVANT, at)
        if at < 0:
            return out
        try:
            command, end = interest.read_command(body, at)
        except (ValueError, IndexError):
            at += 1
            continue
        out.append(command)
        at = end


def harvest(messages_in_order):
    """{entity key: first EntityRelevant seen for it} plus the sighting count."""
    first, sightings = collections.OrderedDict(), collections.Counter()
    for direction, plain in messages_in_order:
        if direction == "S>C" and plain[:4] == interest.FRAME:
            for command in relevant_in(plain):
                first.setdefault(command.entity_key, command)
                sightings[command.entity_key] += 1
    return first, sightings


if __name__ == "__main__":
    import login_replay as L
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    first, sightings = harvest(L.flow(sys.argv[1], sys.argv[2]))
    print(f"{len(first)} distinct entities, {sum(sightings.values())} relevance messages")
    groups = collections.defaultdict(list)
    for key, command in first.items():
        groups[(key >> 48, len(command.components))].append(command)
    print("key class (top 16 bits) | interfaces | entities | bootstrap bytes (min..max)")
    for (klass, count), items in sorted(groups.items(), key=lambda kv: -len(kv[1]))[:14]:
        sizes = [sum(len(p) for _, p in c.components) for c in items]
        print(f"   {klass:#06x} | {count:3} | {len(items):4} | {min(sizes)}..{max(sizes)}")
