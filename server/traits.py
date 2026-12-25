"""Bounded native trait/category and interface28 framing.

Trait category4:1410df3c0→140bd8660. Category5:1410df9d0.
Runtime49:1411fdf20→1411b16c0. Unknown nonempty override/action-reference
maps fail closed; authored rows use constructor-empty maps. Gameplay values
are private policy, not recovered retail ownership or balance.
"""
from dataclasses import dataclass,field
import struct
import character as W
from property_variant import Change,Changes,read_changes

EMPTY=object()
PAIR=W.T(W.AssetReference,W.AssetReference,'string')

@dataclass(frozen=True)
class Trait(W.WireModel):
    identifier:int=0xffffffff
    category:int=0xffffffff
    rank_min:int=0
    rank_max:int=1
    point_cost:int=0
    word_14:int=0xffffffff
    word_18:int=0xffffffff
    integer_1c:int=0
    level:int=1
    integer_24:int=0
    word_28:int=0
    overrides:tuple=field(default=(),repr=False)
    abilities:tuple=field(default=(),repr=False)
    integer_74:int=0
    text:tuple=field(default=(W.AssetReference(),W.AssetReference(),b''),repr=False)
    references:tuple=field(default=(),repr=False)
    prerequisites:tuple=field(default=(),repr=False)
    literal:int=1

@dataclass(frozen=True)
class Category(W.WireModel):
    identifier:int=0xffffffff
    integer_04:int=0
    integer_08:int=0
    word_0c:int=0
    group_10:int=0
    name:W.AssetReference=field(default=W.AssetReference(),repr=False)
    description:W.AssetReference=field(default=W.AssetReference(),repr=False)
    raw_bc:bytes=field(default=b'',repr=False)
    raw_d8:bytes=field(default=b'',repr=False)
    raw_f4:bytes=field(default=b'',repr=False)
    overrides:tuple=field(default=(),repr=False)
    predicate:int=0xffffffff

@dataclass(frozen=True)
class TraitState(W.WireModel):
    identifier:int=0xffffffff
    rank:int=0
    word_08:int=0
    prerequisites:tuple=field(default=(),repr=False)
    flags:tuple=field(default=(0,0,1),repr=False)

W.SCHEMAS.update({
 Trait:(('identifier','I'),('category','I'),('rank_min','i'),('rank_max','i'),('point_cost','i'),
        ('word_14','I'),('word_18','I'),('integer_1c','i'),('level','i'),('integer_24','i'),
        ('word_28','I'),('overrides',EMPTY),('abilities',W.V('I')),('integer_74','i'),
        ('text',PAIR),('references',EMPTY),('prerequisites',EMPTY),('literal','B')),
 Category:(('identifier','I'),('integer_04','signed'),('integer_08','signed'),('word_0c','I'),
           ('group_10','H'),('name',W.AssetReference),('description',W.AssetReference),
           ('raw_bc','string'),('raw_d8','string'),('raw_f4','string'),('overrides',EMPTY),('predicate','I')),
 TraitState:(('identifier','I'),('rank','i'),('word_08','I'),('prerequisites',EMPTY),('flags',W.T('B','B','B'))),
})

# Use a local writer, keeping unknown-category support out of the global codec.
def _write(kind,value):
    if kind is EMPTY:
        if value!=():raise ValueError('unsupported nonempty trait collection')
        return W.kcodec.unsigned(0)
    if isinstance(kind,tuple):
        if kind[0]=='tuple':
            return b''.join(_write(k,v) for k,v in zip(kind[1],value))
    return W._write(kind,value)

def _encode(self):
    if isinstance(self,Category) and self.predicate!=0xffffffff:
        raise ValueError('unsupported trait category predicate')
    return b''.join(_write(kind,getattr(self,name)) for name,kind in W.SCHEMAS[type(self)])
Trait.encode=Category.encode=TraitState.encode=_encode

class Reader(W._Reader):
    def read(self,kind):
        if kind is EMPTY:
            if self.read('unsigned'):raise ValueError('unsupported nonempty trait collection')
            return ()
        return super().read(kind)

def read_collection(data,category,at):
    r=Reader(data,at);rows=r.read(W.V(Trait if category==4 else Category));return rows,r.at

def component(states=(),earned=0,spent=0):
    if type(earned) is not int or type(spent) is not int or not 0<=spent<=earned<=0xffffffff:
        raise ValueError('invalid trait point balance')
    states=tuple(states)
    if len(states)>0xffff or len({s.identifier for s in states})!=len(states):raise ValueError('invalid trait states')
    # Proven UI total-minus-spent uses vector element1. Other groups stay0.
    def vector(values):
        body=struct.pack('>H',len(values))+b''.join(struct.pack('>HI',7,v) for v in values)
        return Changes(0,(Change(1,body),)).encode()
    body=struct.pack('>H',len(states))+b''.join(struct.pack('>QH',s.identifier,49)+s.encode() for s in states)
    return bytes((4,2))+vector((0,spent,0,0,0,0,0,0))+bytes((3,))+vector((0,)*8)+bytes((4,))+vector((0,earned,0,0,0,0,0,0))+bytes((5,))+Changes(0,(Change(1,body),)).encode()
