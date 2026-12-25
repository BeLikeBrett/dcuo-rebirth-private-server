"""Oracle communicator lines and hint popups for the tutorial ship.

Bodies are recorded public content (tools/extract_guidance.py, source
live-fulltutorial-20261013a). Stages 1-3 are the objective stages; stage 4
is "sentries defeated". Entries tagged with a power set name the player's
powers in their text and are only sent to characters of that set.
"""
import json
import os

PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'data', 'tutorial-guidance.json')
SENTRIES_DEFEATED = 4
_cache = None


def _entries():
    global _cache
    if _cache is None:
        try:
            with open(PATH) as handle:
                _cache = tuple((row['stage'], row['power'], bytes.fromhex(row['wire'])) for row in json.load(handle))
        except FileNotFoundError:
            _cache = ()
    return _cache


def for_stage(stage, power=None):
    """Messages to send, in recorded order, when `stage` is reached."""
    return [wire for at, only, wire in _entries() if at == stage and only in (None, power)]
