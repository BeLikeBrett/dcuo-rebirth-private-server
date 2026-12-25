"""Ice Reflection, server side.

Retail (live-steam-20261016-0232, the recorded player): while Reflection was up, enemies
hitting the player took ~49 damage per hit (index outgoing: 19 hits, median 49,
levels 7-9). Cooldown 12 s comes from the definition. The window length is
AUTHORED (REFLECT_SECONDS) until measured from the recording's hit timing.
"""
import time

TABLES = {'ice_reflection': '(slot INTEGER PRIMARY KEY, until REAL NOT NULL)'}
REFLECT_DAMAGE = 49
REFLECT_SECONDS = 8.0


def start(store, now=None):
    now = time.time() if now is None else now
    with store.db:
        store.db.execute('INSERT OR REPLACE INTO ice_reflection(slot, until) VALUES (?, ?)',
                         (store._slot(), now + REFLECT_SECONDS))


def active(store, now=None):
    now = time.time() if now is None else now
    row = store.db.execute('SELECT until FROM ice_reflection WHERE slot=?', (store._slot(),)).fetchone()
    return bool(row) and now < row[0]


def reflect(store, npc, xp_per_defeat, now=None):
    """After `npc` hit the player: return REFLECT_DAMAGE to it while Reflection is up."""
    if not active(store, now) or store.tutorial_actor_health(npc.ordinal, npc.maximum).current <= 0:
        return False
    store.apply_tutorial_actor_hits({npc.ordinal: REFLECT_DAMAGE}, {npc.ordinal: npc.maximum}, xp_per_defeat)
    return True
