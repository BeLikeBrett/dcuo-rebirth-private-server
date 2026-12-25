"""What Fire leaves behind: burning targets, damage and healing over time, shield, wards, weapon buff.

Damage over time, healing over time, shield and buffs live in Rage's status table (kinds `dot:`, `hot:`, `shield`,
`fiery_weapon`, `immolation`), which already ticks and expires. Everything here runs inside the store's transaction.
"""
import fire_content
import rage_state

TABLES = {
    'fire_ward': '(slot INTEGER PRIMARY KEY, until REAL NOT NULL, heal INTEGER NOT NULL, hits INTEGER NOT NULL)',
}
WEAPON_BUFF = 'fiery_weapon'


def _maximum_health(store, slot):
    row = store.db.execute('SELECT maximum FROM vitals WHERE slot=?', (slot,)).fetchone()
    return row[0] if row else 0


def burning(store, slot, actor, now):
    return bool(store.db.execute('SELECT 1 FROM tutorial_burning WHERE slot=? AND actor=? AND expires>?',
                                 (slot, actor, now)).fetchone())


def ignite(store, slot, actor, now):
    until = now + fire_content.burning_seconds()
    store.db.execute('INSERT OR REPLACE INTO tutorial_burning VALUES (?,?,?,?)', (slot, actor, until, until + 1))


def before_cast(store, slot, identifier):
    cost = fire_content.numbers()[identifier]['supercharge']
    if cost:
        current = store.supercharge()[0]
        if current < cost:
            raise rage_state.InsufficientSupercharge('insufficient supercharge')
        store.db.execute('INSERT OR REPLACE INTO supercharge VALUES (?,?)', (slot, current - cost))


def damage_for(store, slot, identifier, actor, damage, before, maximum, now):
    power = fire_content.numbers()[identifier]
    if power.get('burning_bonus') and burning(store, slot, actor, now):
        damage += round(damage * power['burning_bonus'])
    if power.get('execute') and before * 100 < maximum * 35:
        damage *= power['execute']
    return damage


def after_cast(store, slot, identifier, now, targets, might, share):
    """`targets`: the living actors this cast reached, whether or not it did direct damage."""
    power = fire_content.numbers()[identifier]
    health = _maximum_health(store, slot)
    burned = any(burning(store, slot, actor, now) for actor in targets)
    for actor in targets:
        if power.get('tick'):
            amount = max(1, round(power['tick'] * might * share))
            if power.get('burning_bonus') and burning(store, slot, actor, now):
                amount += round(amount * power['burning_bonus'])
            rage_state.status(store, slot, f'dot:{identifier}', actor, now + power['ticks'], amount, identifier, now + 1)
        if power.get('burns'):
            ignite(store, slot, actor, now)
    heal = power.get('heal', 0) + (power.get('heal_burning', 0) if burned else 0)
    rage_state.heal(store, slot, round(heal * health))
    if power.get('heal_tick'):
        rage_state.status(store, slot, f'hot:{identifier}', -1, now + power['heal_ticks'],
                          round(power['heal_tick'] * health), identifier, now + 1)
    until = now + power.get('seconds', 0)
    if power.get('shield'):
        rage_state.status(store, slot, 'shield', -1, until, round(power['shield'] * health), identifier)
    if power.get('attacker_tick'):
        rage_state.status(store, slot, 'immolation', -1, until, max(1, round(power['attacker_tick'] * might)), identifier)
    if power.get('ward_hits'):
        store.db.execute('INSERT OR REPLACE INTO fire_ward VALUES (?,?,?,?)',
                         (slot, until, round(power['ward_heal'] * health), power['ward_hits']))
    if power.get('weapon_bonus'):
        rage_state.status(store, slot, WEAPON_BUFF, -1, until, round(power['weapon_bonus'] * 100), identifier)


def weapon_damage(store, damage, now):
    """Weapon damage with Fiery Weapon applied."""
    percent = rage_state.active(store, store._slot(), WEAPON_BUFF, -1, now)
    return damage + round(damage * percent / 100)


def struck(store, npc, now):
    """An enemy hit the player: burn it (Immolation), heal the player (Burning Determination, Eternal Flame)."""
    slot = store._slot()
    with store.db:
        store.db.execute('BEGIN IMMEDIATE')
        amount = rage_state.active(store, slot, 'immolation', -1, now)
        if amount and store.tutorial_actor_health(npc.ordinal, npc.maximum).current > 0:
            identifier = fire_content.IMMOLATION_ID
            rage_state.status(store, slot, f'dot:{identifier}', npc.ordinal,
                              now + fire_content.numbers()[identifier]['ticks'], amount, identifier, now + 1)
            ignite(store, slot, npc.ordinal, now)
        ward = store.db.execute('SELECT heal,hits FROM fire_ward WHERE slot=? AND until>? AND hits>0', (slot, now)).fetchone()
        if ward:
            rage_state.heal(store, slot, ward[0])
            store.db.execute('UPDATE fire_ward SET hits=hits-1 WHERE slot=?', (slot,))


def tick_heals(store, now):
    """Healing over time; each tick is paid once even with two callers."""
    slot = store._slot()
    due = "SELECT kind,next_tick,amount FROM rage_status WHERE slot=? AND kind LIKE 'hot:%' AND next_tick<=? AND next_tick<=expires"
    if not store.db.execute(due, (slot, now)).fetchone():
        return
    with store.db:
        store.db.execute('BEGIN IMMEDIATE')
        for kind, tick, amount in store.db.execute(due, (slot, now)).fetchall():
            store.db.execute('UPDATE rage_status SET next_tick=? WHERE slot=? AND kind=? AND actor=-1', (tick + 1, slot, kind))
            rage_state.heal(store, slot, amount)
