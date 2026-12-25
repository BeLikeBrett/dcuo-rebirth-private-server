"""Owned Rage activation: public unlock/cost metadata, authored mechanics.

All primary powers have bounded handlers. Canonical combo input, target physics,
crit/weapon-stat buffs and tank-role formulas are separate unresolved behavior.
"""
import time
import math
import struct
import ability
import player_state
import rage_content as R
import rage_state
import tutorial_ship as T

REVENGE_DAMAGE = 125
REVENGE_RADIUS = 7
VIOLENCE_DAMAGE = 75
VIOLENCE_RADIUS = 7

class Handler:
    def __init__(self, store, actors=(), log=None, clock=None, fallback=None):
        self.store,self.actors=store,(actors if getattr(actors,"live",False) else tuple(actors))
        self.log=log or (lambda *_:None)
        self.clock=clock or time.time
        self.fallback=fallback
        self.definitions={row.identifier:row for row in R.DEFINITIONS}

    def __call__(self,conn,request,bucket):
        try: activation=ability.decode(request)
        except ValueError: activation=None
        if not isinstance(activation,ability.ActivateAbilityRequest) or activation.u32_9c not in R.BY_ID:
            return self.fallback(conn,request,bucket) if self.fallback else None
        identifier=activation.u32_9c
        if identifier not in self.store.learned_abilities() or identifier not in self.store.tray().values():
            self.log('    rejected unowned or unslotted Rage activation')
            return []
        location=self.store.load()
        if location is None or location.path not in T.COMBAT_MAPS or self.store.vitals().current==0:return []
        now=self.clock(); power=R.BY_ID[identifier]; row=self.definitions[identifier]
        if now<self.store.ability_ready_at(identifier):return []
        xyz=T._location_xyz(location)
        living=tuple(a for a in self.actors if self.store.tutorial_actor_health(a.ordinal,a.maximum).current>0)
        if not T.combat_ready(self.store):living=()
        targets=[a for a in living if math.dist(xyz,a.position)<=power.radius] if power.damage else []
        if power.mode in ('single','execute') and targets:
            exact=[a for a in targets if a.entity_key==activation.split64_a0]
            # An explicit invalid target never redirects damage to another NPC.
            if activation.split64_a0 not in (0,0xffffffffffffffff): targets=exact[:1]
            else: targets=[min(targets,key=lambda a:math.dist(xyz,a.position))]
        elif power.mode=='cone':
            direction=struct.unpack('>fff',struct.pack('>III',*location.direction))
            norm=math.sqrt(sum(v*v for v in direction))
            targets=[a for a in targets if math.dist(xyz,a.position)<0.01 or
                sum((a.position[i]-xyz[i])*direction[i] for i in range(3))>=0.5*math.dist(xyz,a.position)*norm]
        target=targets[0].ordinal if targets else -1
        try:
            changes,rewards=self.store.apply_tutorial_actor_hits(
                {a.ordinal:power.damage for a in targets}, {a.ordinal:a.maximum for a in self.actors},
                T.AUTHORED_XP_PER_ACTOR, power_cost=R.POWER_COST[identifier],
                cooldown=(identifier,now+power.cooldown_ms/1000),cast_at=now,
                cast=(identifier,target,activation.u32x3_c0,row.raw_20,b''),rage_cast=identifier)
        except (player_state.InsufficientPower,player_state.AbilityOnCooldown,player_state.CasterDefeated,
                rage_state.InsufficientSupercharge,rage_state.RageAlreadyActive):
            self.log('    rejected Rage state/resource/cooldown')
            return []
        self.log(f'    authored Rage {power.name} accepted hit count {len(changes)}')
        return []


def tick(store,actors,now):
    maxima={a.ordinal:a.maximum for a in actors}
    for pending in rage_state.pending_ticks(store,now):
        _,actor,_,damage,_=pending
        if actor in maxima:
            store.apply_tutorial_actor_hits({actor:damage},maxima,T.AUTHORED_XP_PER_ACTOR,
                                           rage_tick=(pending,now))
    rage_state.expire(store,now)
