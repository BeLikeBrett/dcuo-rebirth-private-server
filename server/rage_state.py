"""Durable authored Rage statuses. All mutators run under Store's write lock.

Effects/amounts are private rules. Public names/costs/levels do not establish
canonical damage, combos, role bonuses or animation/FX associations.
"""
import math
from dataclasses import dataclass
import rage_content as R

TABLES = {
    'rage_status': '(slot INTEGER NOT NULL, kind TEXT NOT NULL, actor INTEGER NOT NULL, '
                   'expires REAL NOT NULL, next_tick REAL NOT NULL, amount INTEGER NOT NULL, '
                   'ability INTEGER NOT NULL, PRIMARY KEY(slot,kind,actor))',
    'supercharge': '(slot INTEGER PRIMARY KEY, current INTEGER NOT NULL)',
}

class InsufficientSupercharge(ValueError):
    pass


class RageAlreadyActive(ValueError):
    pass


@dataclass(frozen=True)
class IncomingHit:
    current: int
    maximum: int
    applied: int
    absorbed: int
    deferred: int


def _clock(now):
    if isinstance(now, bool) or not isinstance(now, (int, float)) or not math.isfinite(now) or now < 0:
        raise ValueError('invalid Rage clock')


def validate(identifier, now):
    if identifier not in R.BY_ID or isinstance(now,bool) or not isinstance(now,(int,float)) or not math.isfinite(now) or now < 0:
        raise ValueError('invalid Rage cast state')


def active(store, slot, kind, actor, now):
    row = store.db.execute('SELECT amount FROM rage_status WHERE slot=? AND kind=? AND actor=? AND expires>?',
                           (slot,kind,actor,now)).fetchone()
    return row[0] if row else 0


def status(store, slot, kind, actor, expires, amount, ability, next_tick=0):
    store.db.execute('INSERT INTO rage_status VALUES (?,?,?,?,?,?,?) '
                     'ON CONFLICT(slot,kind,actor) DO UPDATE SET expires=excluded.expires, '
                     'next_tick=excluded.next_tick, amount=excluded.amount, ability=excluded.ability',
                     (slot,kind,actor,expires,next_tick,amount,ability))


def before_cast(store, slot, identifier, now):
    power=R.BY_ID[identifier]
    _expire_rage(store,slot,now)
    if power.mode=='rage' and store.db.execute(
            'SELECT 1 FROM rage_status WHERE slot=? AND kind=? AND actor=-1 AND expires>?',
            (slot,'rage',now)).fetchone():
        # Private policy: do not replace a live recovery window and erase its
        # accumulated crash debt by alternating different Rage abilities.
        raise RageAlreadyActive('Rage recovery already active')
    if power.cost_type=='supercharge':
        row=store.db.execute('SELECT current FROM supercharge WHERE slot=?',(slot,)).fetchone()
        current=row[0] if row else 0
        if current < power.cost:
            raise InsufficientSupercharge('insufficient supercharge')
        store.db.execute('INSERT OR REPLACE INTO supercharge VALUES (?,?)',(slot,current-power.cost))


def damage_for(store, slot, identifier, actor, damage, before, maximum, now):
    power=R.BY_ID[identifier]
    if power.plasma_bonus and active(store,slot,'plasma',actor,now):
        damage+=power.plasma_bonus
    if power.mode=='execute' and before*100 < maximum*35:
        damage*=2
    if active(store,slot,'berserk',-1,now) and power.radius <= 7:
        damage*=2
    return damage


def heal(store,slot,amount):
    row=store.db.execute('SELECT current,maximum FROM vitals WHERE slot=?',(slot,)).fetchone()
    if row and row[0]>0 and amount>0:
        store.db.execute('UPDATE vitals SET current=? WHERE slot=?',(min(row[1],row[0]+amount),slot))


def after_cast(store, slot, identifier, now, changes):
    power=R.BY_ID[identifier]
    damage=sum(before-after for before,after,_ in changes.values())
    for actor,(_,after,_) in changes.items():
        if after<=0:continue
        if power.plasma:
            status(store,slot,'plasma',actor,now+max(6,power.duration),1,identifier)
        if power.tick_damage and power.duration:
            status(store,slot,f'dot:{identifier}',actor,now+power.duration,power.tick_damage,identifier,now+1)
        if power.mode=='pull':
            # Health restoration is implemented; actual target movement/knockdown
            # awaits owned physics. Do not describe this status as rendered pulling.
            status(store,slot,'taunt',actor,now+8,1,identifier)
    if power.mode in ('pull','heal') or identifier==R.BY_NAME['Channel Hate'].identifier:
        heal(store,slot,damage//2 if damage else (100 if power.mode=='heal' else 0))
    if active(store,slot,'recovery',-1,now):
        heal(store,slot,damage//4)
    if power.mode=='shield':
        maximum=store.db.execute('SELECT maximum FROM vitals WHERE slot=?',(slot,)).fetchone()[0]
        status(store,slot,'shield',-1,now+power.duration,max(1,maximum//3),identifier)
    elif power.mode in ('rage','recovery','weapon_buff','critical','berserk'):
        status(store,slot,power.mode,-1,now+power.duration,0 if power.mode=='rage' else 1,identifier)
    if identifier==R.VIOLENCE_ID:
        status(store,slot,'crash_reduction',-1,now+6,1,identifier)
    if damage:
        row=store.db.execute('SELECT current FROM supercharge WHERE slot=?',(slot,)).fetchone()
        charge=min(10000,(row[0] if row else 0)+100)
        store.db.execute('INSERT OR REPLACE INTO supercharge VALUES (?,?)',(slot,charge))


def pending_ticks(store, now):
    return tuple(store.db.execute('SELECT kind,actor,next_tick,amount,ability FROM rage_status '
        'WHERE slot=? AND kind LIKE ? AND next_tick<=? AND next_tick<=expires ORDER BY next_tick',
        (store._slot(),'dot:%',now)))


def claim_tick(store, slot, tick, now):
    kind,actor,expected,_,_=tick
    row=store.db.execute('SELECT next_tick,expires FROM rage_status WHERE slot=? AND kind=? AND actor=?',
                        (slot,kind,actor)).fetchone()
    if not row or row[0]!=expected or expected>row[1] or now<expected:return False
    store.db.execute('UPDATE rage_status SET next_tick=? WHERE slot=? AND kind=? AND actor=?',
                     (expected+1,slot,kind,actor))
    return True


def receive_damage(store, amount, now, *, minimum_health=0, details=False):
    """Shield absorption, damage healing and delayed Rage Crash, owned atomically.

    Ship AI uses this path. Its existing nonlethal policy sets minimum_health=1;
    Rage Crash is settled independently and can still be lethal. Detailed results
    let combat reports use the committed hit rather than the unmitigated amount.
    """
    _clock(now)
    if (type(amount) is not int or not 0<=amount<=1000000
            or type(minimum_health) is not int or minimum_health not in (0,1)
            or type(details) is not bool):
        raise ValueError('invalid incoming damage')
    slot=store._slot()
    with store.db:
        store.db.execute('BEGIN IMMEDIATE')
        _expire_rage(store,slot,now)
        vitals=store.vitals()
        current,maximum=vitals.current,vitals.maximum
        shield=active(store,slot,'shield',-1,now) if current>0 else 0
        absorbed=min(amount,shield)
        if absorbed:
            store.db.execute('UPDATE rage_status SET amount=amount-? WHERE slot=? AND kind=? AND actor=-1',
                             (absorbed,slot,'shield'))
        remaining=amount-absorbed
        rage=store.db.execute('SELECT ability FROM rage_status WHERE slot=? AND kind=? AND actor=-1 AND expires>?',
                              (slot,'rage',now)).fetchone()
        applied,deferred=0,0
        if rage and current>0:
            # Vindictive avoids crash. Other Rage states keep a crash ledger.
            if rage[0]!=R.BY_NAME['Vindictive'].identifier:
                store.db.execute('UPDATE rage_status SET amount=amount+? WHERE slot=? AND kind=? AND actor=-1',
                                  (remaining,slot,'rage'))
                deferred=remaining
        else:
            applied=min(remaining,max(0,current-minimum_health))
            current-=applied
            store.db.execute('INSERT OR REPLACE INTO vitals VALUES (?,?,?)',(slot,current,maximum))
        outcome=IncomingHit(current,maximum,applied,absorbed,deferred)
    return outcome if details else type(vitals)(outcome.current,outcome.maximum)


def _expire_rage(store,slot,now):
    row=store.db.execute('SELECT expires,amount FROM rage_status WHERE slot=? AND kind=? AND actor=-1',
                        (slot,'rage')).fetchone()
    if row and now>=row[0]:
        current=store.db.execute('SELECT current FROM vitals WHERE slot=?',(slot,)).fetchone()[0]
        reduction=active(store,slot,'crash_reduction',-1,row[0]-1e-6)
        store.db.execute('UPDATE vitals SET current=? WHERE slot=?',(max(0,current-row[1]//(2 if reduction else 1)),slot))
        store.db.execute('DELETE FROM rage_status WHERE slot=? AND kind=? AND actor=-1',(slot,'rage'))


def expire(store,now):
    _clock(now)
    slot=store._slot()
    with store.db:
        store.db.execute('BEGIN IMMEDIATE')
        _expire_rage(store,slot,now)
        store.db.execute('DELETE FROM rage_status WHERE slot=? AND expires<? AND '
                         '(next_tick=0 OR next_tick>expires)',(slot,now))
