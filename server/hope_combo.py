"""Authored Hope combo windows, claimed with the damage/cast transaction.

Input IDs are observed native weapon activations, not a new wire protocol.
The three Melee Attack definitions occur in live-tutorial-20261010c; the
501906 hold was measured in private hope-fresh-20261015e (2026-10-15).
"""
from dataclasses import dataclass
import math

import hope_power as H

TABLES = {'hope_combo': '(slot INTEGER PRIMARY KEY, root INTEGER NOT NULL, stage INTEGER NOT NULL, '
          'started REAL NOT NULL, updated REAL NOT NULL, target INTEGER NOT NULL, '
          'last_frame INTEGER NOT NULL)'}
WINDOW, MIN_INTERVAL = 3.5, 0.30
TAP_IDS = frozenset((242259, 242278, 242297))
HOLD_IDS = frozenset((501906,))
MELEE_IDS = TAP_IDS | HOLD_IDS
RANGE_IDS = frozenset((519868, 519900, 519884, 2259840))


class StaleCombo(ValueError):
    pass


@dataclass(frozen=True)
class State:
    root: int
    stage: int
    started: float
    updated: float
    target: int
    last_frame: int


@dataclass(frozen=True)
class Transition:
    """expected=None starts/replaces; otherwise compare every observed field."""
    expected: State | None
    root: int
    now: float
    target: int
    frame: int


def snapshot(store, slot=None):
    row = store.db.execute('SELECT root,stage,started,updated,target,last_frame FROM hope_combo WHERE slot=?',
                           (store._slot() if slot is None else slot,)).fetchone()
    return State(*row) if row else None


def active(state, now):
    return state is not None and state.updated <= now <= state.updated + WINDOW


def newer_frame(frame, previous):
    return 0 < ((frame - previous) & 0xffffffff) < 0x80000000


def cancel(store, expected=None):
    """Only clear the snapshot being cancelled; never erase a newer cast."""
    with store.db:
        store.db.execute('BEGIN IMMEDIATE')
        if expected is None or snapshot(store) == expected:
            store.db.execute('DELETE FROM hope_combo WHERE slot=?', (store._slot(),))


def validate(transition, identifier, now):
    if (not isinstance(transition, Transition) or transition.now != now
            or isinstance(now, bool) or not isinstance(now, (int, float)) or not math.isfinite(now) or now < 0
            or type(transition.frame) is not int or not -(1 << 31) <= transition.frame < (1 << 31)
            or type(transition.target) is not int or transition.target < -1):
        raise ValueError('invalid Hope combo transition')
    if transition.expected is None:
        if transition.root != identifier or identifier not in H.POWER_BY_ID:
            raise ValueError('invalid Hope combo root')
    else:
        state = transition.expected
        sequence = H.COMBO_SEQUENCES.get(state.root, ())
        if (transition.root != state.root or not 0 <= state.stage < len(sequence)
                or sequence[state.stage].identifier != identifier):
            raise ValueError('invalid Hope combo step')


def before_cast(store, slot, transition):
    if not store.db.in_transaction:
        raise RuntimeError('Hope combo requires a cast transaction')
    state = transition.expected
    if state is not None and (snapshot(store,slot) != state or not active(state, transition.now)
            or transition.now - state.updated < MIN_INTERVAL - 1e-9
            or not newer_frame(transition.frame, state.last_frame)):
        raise StaleCombo('Hope combo expired, repeated or changed')


def commit_cast(store, slot, transition):
    if not store.db.in_transaction:
        raise RuntimeError('Hope combo requires a cast transaction')
    expected = transition.expected
    stage = expected.stage + 1 if expected is not None else 0
    sequence = H.COMBO_SEQUENCES.get(transition.root, ())
    if not sequence or stage >= len(sequence):
        store.db.execute('DELETE FROM hope_combo WHERE slot=?', (slot,))
    else:
        store.db.execute('INSERT OR REPLACE INTO hope_combo VALUES (?,?,?,?,?,?,?)',
                         (slot, transition.root, stage, expected.started if expected else transition.now,
                          transition.now, transition.target, transition.frame))
