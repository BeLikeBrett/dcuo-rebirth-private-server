"""Exact public Ice definitions (live-steam-20261016-0232, the recorded player), no player state.

data/ice-ability-definitions.json holds the static definitions of the Ice
abilities the recorded player actually cast, plus the [Ice Armor] passive.
"""
from pathlib import Path
import json
import ability_definitions as A
import paths

SNOWBALL_ID = 64700
REFLECTION_ID = 133427
FROST_SLAM_ID = 610640
RESONATING_GALE_ID = 861013
ICE_BOULDER_STRIKE_ID = 1808620
ICE_ARMOR_ID = 5028508
STARTER_IDS = (FROST_SLAM_ID, ICE_BOULDER_STRIKE_ID)
IMPLEMENTED_IDS = (SNOWBALL_ID, REFLECTION_ID, FROST_SLAM_ID, RESONATING_GALE_ID, ICE_BOULDER_STRIKE_ID)


def catalog():
    path = Path(paths.data('data/ice-ability-definitions.json'))
    rows = []
    for entry in json.loads(path.read_text())['definitions']:
        wire = bytes.fromhex(entry['wire'])
        reader = A.Reader(wire, 0)
        row = reader.read(A.AbilityDefinition)
        if reader.at != len(wire) or row.encode() != wire or row.identifier != entry['id']:
            raise ValueError('invalid public Ice definition export')
        rows.append(row)
    rows = {row.identifier: row for row in rows}
    if set(IMPLEMENTED_IDS) - set(rows):
        raise ValueError('Ice export lacks an implemented ability')
    return rows


def definitions():
    rows = catalog()
    return {identifier: rows[identifier] for identifier in IMPLEMENTED_IDS}


def learned_notification(identifiers):
    import ability_learned as L
    rows = catalog()
    entries = []
    for identifier in identifiers:
        if identifier in rows:
            summary = A.public_summary(rows[identifier])
            entries.append(L.LearnedEntry(raw_08=summary['name'].encode(), raw_54=summary['icon'].encode()))
    return L.AbilityLearned(tuple(entries), 2666).encode() if entries else None
