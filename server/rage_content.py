"""Server-owned Rage starter definitions.

Names/level ordering are public gameplay facts; numeric ids are deliberately local.
FX names are present in the installed DCFXPOWRAG_GENERIC_01 package. Active metadata is explicitly authored for local casts; other native fields
keep constructor defaults. Temporary generic role icons are not canonical Rage icons.
"""
from dataclasses import dataclass, replace
import json
from pathlib import Path
import paths
import ability_definitions as A
import ability_learned as L
import character as W

RAGE_CREATION_POWER_ID = 0x1e670e
# Client UI action records convert a binary32 field to the ability integer
# (141012640 case9). Keep local ids below2**24 so adjacent values stay exact.
REVENGE_ID = 0xf10001
VIOLENCE_ID = 0xf10002
STARTER_IDS = (REVENGE_ID, VIOLENCE_ID)  # preserved legacy starter pair
INITIAL_IDS = (REVENGE_ID,)
FIRST_UNLOCK_ID = VIOLENCE_ID

@dataclass(frozen=True)
class Power:
    identifier: int
    name: str
    level: int
    cost: int
    cooldown_ms: int
    cost_type: str
    mode: str
    damage: int
    radius: float
    asset: str
    duration: float = 0
    tick_damage: int = 0
    plasma: bool = False
    plasma_bonus: int = 0

# Names/levels/costs from the dated public guide dataset. Modes and assets are
# authored associations; amounts/range/ticks are private rules, not retail balance.
_MECHANICS = {
    'Revenge': ('single',125,7,'RAG_REVENGE_01'),
    'Violence': ('aoe',75,7,'RAG_VIOLENCE_AURA',6,20,True),
    'Frenzy': ('single',130,7,'RAG_FRENZY_IMPACT',0,0,False,35),
    'Redirected Rage': ('shield',0,0,'RAG_LANTERN_CAGE',6),
    'Severe Punishment': ('rage',0,0,'RAG_CRASH_PERSISTENT',8),
    'Infuriate': ('critical',0,0,'RAG_STAT_BUFF',12),
    'Without Mercy': ('pull',100,7,'RAG_AOE_PULL_IN01'),
    'Plasma Retch': ('cone',40,12,'RAG_PLASMA_CONE',3,30,True),
    'Rage Blast': ('single',100,25,'RAG_BLAST'),
    'Berserk': ('berserk',0,7,'RAG_OVERCHARGED',8),
    'Relentless Anger': ('rage',30,7,'RAG_RESENTMENT_01',8),
    'Remorseless Recovery': ('recovery',0,0,'RAG_HEAL_IMPACT',12),
    'Bloodlust': ('weapon_buff',0,0,'RAG_STAT_BUFF',12),
    'Frenetic Bombardment': ('single',100,25,'RAG_FRENZIED_BLAST_01',0,0,False,35),
    'Lacerate': ('aoe',80,7,'RAG_DELIRIOUS_SPIN02',3,25,False,30),
    'Vindictive': ('rage',0,0,'RAG_CRASH_PERSISTENT',8),
    'Galling Eruption': ('aoe',60,12,'RAG_BARF_POOL',12,20,True),
    'Eviscerating Chain': ('execute',100,25,'RAG_CHAIN_BEAM_R',0,0,False,30),
    'Ire': ('heal',0,0,'RAG_SELF_BUFF02_INSTANT'),
    'Dreadful Blast': ('single',150,25,'RAG_FRENZIED_BLAST_02',0,0,False,50),
    'Ragebringer': ('pull',80,25,'RAG_BEAM_MULTI_R'),
    'Channel Hate': ('single',50,25,'RAG_BEAM_R',3,30),
    'Outrage': ('aoe',140,7,'RAG_BLADES_BOTH',0,0,False,50),
    'Mangle': ('aoe',200,7,'RAG_MANIA_SPIN01',5,70),
}
_source = json.loads(Path(paths.data('data/rage-public-catalog.json')).read_text())
_icons = json.loads(Path(paths.data('data/rage-icon-map.json')).read_text())['mapping']
POWERS = tuple(Power(REVENGE_ID+i, 'Infuriate' if row['name']=='Infurate' else row['name'],
    row['unlocklevel'], row['cost'], round(row['cooldown']*1000), row['cost_type'],
    *_MECHANICS['Infuriate' if row['name']=='Infurate' else row['name']])
    for i,row in enumerate(_source['abilities']))
BY_ID = {p.identifier:p for p in POWERS}
BY_NAME = {p.name:p for p in POWERS}
POWER_COST = {p.identifier:p.cost if p.cost_type=='power' else 0 for p in POWERS}
COOLDOWN_MS = {p.identifier:p.cooldown_ms for p in POWERS}
ALL_IDS = tuple(BY_ID)
DEFAULT_BAR = tuple(BY_NAME[name].identifier for name in
    ('Revenge','Violence','Without Mercy','Plasma Retch','Rage Blast','Redirected Rage'))

def unlocked(level):
    if type(level) is not int or not 1 <= level <= 30:
        raise ValueError('invalid power unlock level')
    return tuple(p.identifier for p in POWERS if p.level <= level)



def _reference(template, text):
    # Nonempty retail UI strings use the literal form (0,1,type2), rather
    # than the native empty-reference constructor's type22/extended form.
    return W.AssetReference(u8_00=0, u8_01=1, i32_04=2, raw_08=text.encode('utf8'))


def _definition(power):
    identifier, name = power.identifier, power.name
    description = f"{power.name}. Unlocks at level {power.level}. Private server mechanics; costs {power.cost} {power.cost_type}."
    cast_asset = "DCFXPOWRAG_GENERIC_01." + power.asset
    base = A.native_default_definition()
    pair = base.pair_1b8
    pair = replace(pair,
        reference_00=_reference(pair.reference_00, name),
        reference_58=_reference(pair.reference_58, description), words_54=(0, 65436),
        # Installed GFx export symbols matched visually against the Rage guide.
        # Preserve leading zeroes in symbol labels such as00/02/06/08.
        raw_ac=_icons[name]['asset'].encode('ascii'))
    return replace(base, identifier=identifier, raw_20=cast_asset.encode('ascii'), pair_1b8=pair,
                   word_04=POWER_COST[identifier], word_08=power.cost if power.cost_type=='supercharge' else 0,
                   word_18=COOLDOWN_MS[identifier],
                   word_1c=0x40c00000, word_10=52, integer_74=3, word_7c=0, integer_b0=0,
                   word_b4=0x3f800000, integer_b8=0, word_bc=0, set_2f0=(0,),
                   # Shared public active-action selectors, also used by
                   # movement/weapon powers. Role refs match Damage/Tank rows.
                   word_6c=328497, word_70=819689, set_114=(18076, 598365),
                   # Public default animation map key for ABILITYSELFWOLVIE01,
                   # also named in Rage's creation preview. Authored cast pick.
                   word_60=666073)


DEFINITIONS = tuple(_definition(power) for power in POWERS)
REVENGE, VIOLENCE = DEFINITIONS[:2]


def install(index):
    for row in DEFINITIONS:
        index.add(10, row, dependencies=())
    for row in TRAITS:
        index.add(4,row,dependencies=())
    index.add(5,CATEGORY,dependencies=())
    return index


def learned_notification(identifiers):
    """Client UI notification for newly persisted server-owned Rage abilities.

    Consumer 140ef4200 proves raw_08 is the displayed message, raw_54 the icon
    and outer u32_bc the creation power-set id used to select notification source.
    Ability ownership itself remains interface9/32 state.
    """
    by_id = {row.identifier: row for row in DEFINITIONS}
    entries = []
    for identifier in identifiers:
        row = by_id.get(identifier)
        if row is None:
            continue
        summary = A.public_summary(row)
        entries.append(L.LearnedEntry(raw_08=summary['name'].encode('utf8'),
                                      raw_54=summary['icon'].encode('utf8')))
    if not entries:
        return None
    return L.AbilityLearned(tuple(entries), RAGE_CREATION_POWER_ID).encode()

# Separate native trait/category catalog. These are owned definitions, not
# copied personal trait allocations or renamed Fire rows.
import traits as T
TRAIT_IDS=tuple(0xf20001+i for i in range(len(POWERS)))
# The client's static cache holds one record per id (1410b2e00 checks the
# stored type). Reusing the power id here shadowed the category-14 power-type
# name, so getLocalPowerTypeName returned nothing and titles read "undefined".
TRAIT_CATEGORY_ID=0xf30001
TRAITS=tuple(T.Trait(identifier=t,category=TRAIT_CATEGORY_ID,level=p.level,
    abilities=(p.identifier,),text=(W.AssetReference(raw_08=p.name.encode()),
    W.AssetReference(raw_08=(p.name+' - private Rage power').encode()),
    next(row.pair_1b8.raw_ac for row in DEFINITIONS if row.identifier==p.identifier)))
    for t,p in zip(TRAIT_IDS,POWERS))
# All 43 retail categories in the public static library carry u8_01=0 text
# references and the named ones group_10=1; the WireModel default u8_01=1
# rendered the category title as "undefined" (rage-icons-20261012a-traits).
CATEGORY=T.Category(identifier=TRAIT_CATEGORY_ID,integer_04=1,integer_08=1,group_10=1,
    name=W.AssetReference(u8_01=0,raw_08=b'Rage'),
    description=W.AssetReference(u8_01=0,raw_08=b'Rage powers unlock automatically as you level.'),
    raw_bc=b'DUIICONS171.UIICONS171#112',raw_d8=b'Power',raw_f4=b'Power')

def trait_component(level,known,points=(0,0)):
    # Runtime49 rank reflects actual persisted ownership; it is not a blanket
    # grant. Generic unrelated weapon/feat traits are not fabricated here.
    owned=set(known)
    states=tuple(T.TraitState(t,int(p.identifier in owned),0,(),(0,0,1)) for t,p in zip(TRAIT_IDS,POWERS))
    return T.component(states,earned=points[0],spent=points[0]-points[1])

def power_abilities():
    from collections import defaultdict
    import power_queries as Q
    levels=defaultdict(list)
    for power in POWERS:levels[power.level].append(power.identifier)
    return Q.PowerAbilities(tuple((level,tuple(ids)) for level,ids in sorted(levels.items()))).encode()
