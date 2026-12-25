"""Bounded owned static replies for fully decoded categories10/11 only.

Native1410ef2d0 establishes the response token,32collections and finalu32set.
Unsupported nonempty categories or invalidation sets reject the whole batch.
Capture ingestion stores public definitions, never a response's transienttoken.
Dependency coverage is explicit: capture-derived definitions have unknown
coverage until an authored dependency declaration is supplied.
"""
from collections import Counter
from dataclasses import dataclass,field
import struct
import character as W
import ability_definitions as A
import effect_definitions as E
import power_queries as Q
import traits as T

RESPONSE=bytes.fromhex('10630001')
@dataclass(frozen=True)
class TypeName(W.WireModel):
    """Static categories 13 (movement mode) and 14 (power type): id plus name.

    Layout from the 190-byte public reply in login-20261007-2314.pcap; ingest
    order in native 1410b17c0. The client resolves the Traits title through
    getLocalPowerTypeName -> 140e1d900 against category 14.
    """
    identifier:int=0xffffffff
    name:W.AssetReference=field(default=W.AssetReference(),repr=False)
W.SCHEMAS[TypeName]=(('identifier','I'),('name',W.AssetReference))

MOVEMENT_NAMES,POWER_TYPE_NAMES=13,14
SUPPORTED={4:T.Trait,5:T.Category,10:A.AbilityDefinition,11:E.EffectDefinition,
           MOVEMENT_NAMES:TypeName,POWER_TYPE_NAMES:TypeName}
# Public names observed in that reply; other power types' ids are known from
# native 140f186f0 but their names were not recorded, so they are not invented.
PUBLIC_TYPE_NAMES={MOVEMENT_NAMES:((0x2719e2,b'Flight'),(0x2719e8,b'Super Speed'),(0x2719eb,b'Skimming')),
                   POWER_TYPE_NAMES:((0x915,b'Electricity'),(0xa6b,b'Light'),(0x1af6,b'Atomic'),
                                     (0x1b6b,b'Mental'),(0x1ba017,b'Quantum'),(0x1e670e,b'Rage'))}

@dataclass(frozen=True)
class Batch:
    token:int=field(repr=False)
    abilities:tuple=field(default=(),repr=False)
    effects:tuple=field(default=(),repr=False)
    traits:tuple=field(default=(),repr=False)
    categories:tuple=field(default=(),repr=False)
    movements:tuple=field(default=(),repr=False)
    power_types:tuple=field(default=(),repr=False)
    def encode(self):
        try:prefix=RESPONSE+struct.pack('>Q',self.token)
        except (struct.error,TypeError):raise ValueError('invalid static response token')from None
        collections={4:self.traits,5:self.categories,10:self.abilities,11:self.effects,
                     MOVEMENT_NAMES:self.movements,POWER_TYPE_NAMES:self.power_types}
        for category in range(32):
            rows=collections.get(category,())
            if not rows:
                prefix += W._write('unsigned', 0)
            elif category in (4,5,10):
                prefix += W.kcodec.unsigned(len(rows)) + b''.join(row.encode() for row in rows)
            else:
                prefix += W._write(W.V(SUPPORTED[category]), rows)
        return prefix+W._write(W.V('I'),())

def decode_batch(data):
    if data[:4]!=RESPONSE:raise ValueError('unexpected static response header')
    reader=W._Reader(data,4)
    token=reader.read('Q');found={}
    for category in range(32):
        start=reader.at;count=reader.read('unsigned')
        if not count:continue
        if category not in SUPPORTED:raise ValueError('unsupported nonempty static category')
        if category in (4,5):
            rows,reader.at=T.read_collection(data,category,start)
        elif category in (MOVEMENT_NAMES,POWER_TYPE_NAMES):
            reader.at=start;rows=reader.read(W.V(TypeName))
        else:
            rows,reader.at=(A if category==10 else E).read_collection(data,start)
        if len({row.identifier for row in rows})!=len(rows):
            raise ValueError('duplicate static definition')
        found[category]=rows
    if reader.read(W.V('I')):raise ValueError('unsupported static invalidation set')
    if reader.at!=len(data):raise ValueError('trailing static response bytes')
    return Batch(token,found.get(10,()),found.get(11,()),found.get(4,()),found.get(5,()),
                 found.get(MOVEMENT_NAMES,()),found.get(POWER_TYPE_NAMES,()))

@dataclass(frozen=True)
class Resolution:
    replies:tuple=field(default=(),repr=False)
    missing:tuple=field(default=(),repr=False)
    unknown_dependencies:tuple=field(default=(),repr=False)
    complete:bool=False

class Index:
    def __init__(self):
        self.records={category:{}for category in SUPPORTED}
        self.dependencies={}
    def add(self,category,row,dependencies=None):
        """Dependencies are content ids;None preserves unknown coverage.

        An empty tuple explicitly declares an authored independent definition.
        Unknown/captured dependency relationships are never guessed from words.
        """
        if category not in SUPPORTED or type(row)is not SUPPORTED[category]:
            raise ValueError('unsupported static definition category')
        if dependencies is not None:
            dependencies=tuple(sorted(set(dependencies)))
            if any(type(v)is not int or not 0<=v<=0xffffffff for v in dependencies):
                raise ValueError('invalid static dependency')
        # Validate the entire record with its native-supported codec before storing.
        encoded=row.encode()
        reader=(T.Reader if category in (4,5) else A.Reader if category==10 else W._Reader)(encoded,0)
        decoded=reader.read(SUPPORTED[category])
        if reader.at!=len(encoded)or decoded!=row:raise ValueError('incomplete static definition')
        current=self.records[category].get(row.identifier)
        if current is not None and current.encode()!=encoded:
            raise ValueError('conflicting static definition')
        self.records[category][row.identifier]=row
        self.dependencies[(category,row.identifier)]=dependencies
    def add_public_type_names(self):
        for category,rows in PUBLIC_TYPE_NAMES.items():
            for identifier,name in rows:
                if identifier not in self.records[category]:
                    self.add(category,TypeName(identifier,W.AssetReference(raw_08=name)),dependencies=())
    def add_batch(self,batch):
        # Atomic: reject a conflict before committing any row in this batch.
        trial=Index()
        trial.records={k:dict(v)for k,v in self.records.items()}
        trial.dependencies=dict(self.dependencies)
        for category,rows in((4,batch.traits),(5,batch.categories),(10,batch.abilities),(11,batch.effects),
                              (MOVEMENT_NAMES,batch.movements),(POWER_TYPE_NAMES,batch.power_types)):
            for row in rows:trial.add(category,row)
        self.records,self.dependencies=trial.records,trial.dependencies
    def ingest(self,messages):
        """Return aggregate audit counts; unsupported batches remain unstored."""
        counts=Counter()
        for direction,data in messages:
            if direction!='S>C'or data[:4]!=RESPONSE:continue
            try:batch=decode_batch(data);self.add_batch(batch)
            except ValueError:counts['rejected_batches']+=1
            else:
                counts['accepted_batches']+=1
                counts['ability_records']+=len(batch.abilities)
                counts['effect_records']+=len(batch.effects)
        return counts
    def resolve(self,request,*,require_complete=False):
        if isinstance(request,bytes):request=Q.read_static_request(request)
        if type(request)is not Q.StaticRequest:raise ValueError('invalid static request model')
        # Validate duplicate keys, widths and framing even for a constructed model.
        Q.read_static_request(request.encode())
        missing=set();unknown=set();replies=[]
        for token,identifiers in request.entries:
            rows={category:[] for category in SUPPORTED};selected=set(identifiers)
            for identifier in sorted(selected):
                matches=[category for category in SUPPORTED if identifier in self.records[category]]
                if not matches:missing.add(identifier)
                for category in matches:
                    rows[category].append(self.records[category][identifier])
                    deps=self.dependencies[(category,identifier)]
                    if deps is None:unknown.add((category,identifier))
                    else:
                        # Do not silently add non-requested records. Client or caller
                        # must explicitly request declared dependencies as well.
                        missing.update(value for value in deps if value not in selected or
                                       not any(value in self.records[c]for c in SUPPORTED))
            if any(rows.values()):
                replies.append(Batch(token,tuple(rows[10]),tuple(rows[11]),tuple(rows[4]),tuple(rows[5]),
                                     tuple(rows[MOVEMENT_NAMES]),tuple(rows[POWER_TYPE_NAMES])).encode())
        result=Resolution(tuple(replies),tuple(sorted(missing)),tuple(sorted(unknown)),
                          not missing and not unknown)
        if require_complete and not result.complete:
            raise ValueError('unresolved static definitions or dependencies')
        return result
