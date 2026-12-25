"""Initial-map policy for locally created characters.

The persisted first-play choice selects verified content. This module does
not invent a ship map, quest stages, spawn coordinates or unlock thresholds.
"""


def initial_path(store, tutorial_map=None, skip_map=None):
    """Return an explicitly configured start map, or the legacy login map.

    Legacy characters have no first-play row. New tutorial characters must
    have a configured tutorial content map rather than silently entering the
    map from a skip-tutorial recording. Restoring a saved location is the
    caller's responsibility and takes precedence over this policy.
    """
    if store is None:
        return None
    row = store.db.execute('SELECT tutorial FROM start WHERE slot=?',
                           (store._slot(),)).fetchone()
    if row is None:
        return None
    if row[0]:
        if not tutorial_map:
            raise ValueError('tutorial requested but no verified tutorial map is configured')
        return tutorial_map
    return skip_map
