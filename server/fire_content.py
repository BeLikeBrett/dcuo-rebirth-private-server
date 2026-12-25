"""Exact public Fire starter definitions, with no captured player state."""
from pathlib import Path
import json
import ability_definitions as A
import paths

FLASHPOINT_ID = 475657
DETONATE_ID = 707420
ENFLAME_ID = 474555
STARTER_IDS = (FLASHPOINT_ID, DETONATE_ID)
IMPLEMENTED_IDS = (*STARTER_IDS, ENFLAME_ID)


def catalog():
    """Exact public trait definitions; availability does not establish mechanics."""
    path = Path(paths.data('data/fire-ability-definitions.json'))
    rows = []
    for entry in json.loads(path.read_text())['definitions']:
        wire = bytes.fromhex(entry['wire'])
        reader = A.Reader(wire, 0)
        row = reader.read(A.AbilityDefinition)
        if reader.at != len(wire) or row.encode() != wire or row.identifier != entry['id']:
            raise ValueError('invalid public Fire definition export')
        rows.append(row)
    if len(rows) != 26 or len({row.identifier for row in rows}) != len(rows):
        raise ValueError('unexpected public Fire catalog definition set')
    return {row.identifier: row for row in rows}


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
