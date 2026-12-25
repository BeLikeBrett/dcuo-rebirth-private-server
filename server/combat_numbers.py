"""Numbers every power shares, from data/combat-numbers.json, plus Might per level."""
import functools
import json

import paths


@functools.cache
def _load():
    with open(paths.data('data/combat-numbers.json')) as handle:
        return json.load(handle)


def get(name):
    return _load()[name]['value']


def might(level):
    import progression
    return progression.profile(level).might


def share(targets):
    """Part of its damage an area hit does to each of `targets`."""
    return min(1.0, get('full_damage_targets') / max(1, targets))


def weapon(identifier, level):
    """(damage, supercharge gain) of one weapon hit, or None when we never measured it."""
    row = _load()['weapon_hits'].get(str(identifier))
    if row is None:
        return None
    return round(row['damage'] * might(level) / might(get('weapon_reference_level'))), row['supercharge']


def power_gain(cost):
    """Supercharge a damaging cast of this power cost builds."""
    gain = get('supercharge_gain')
    return 0 if cost <= 0 else gain['up_to_100_power'] if cost <= 100 else gain['more']
