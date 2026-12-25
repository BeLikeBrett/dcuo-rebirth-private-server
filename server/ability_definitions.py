"""Static cache collection10, native serializer140a3f4f0.

Offset names preserve unproved gameplay semantics. The polymorphic predicate
field supports null and runtime type 0xa7 (DDPredicate_HasMovementModeVariation).
This category contains both weapon/NPC attacks and player powers.
"""
from dataclasses import dataclass, field, make_dataclass
import struct
import character as W
import kcodec

@dataclass(frozen=True)
class NullCurve(W.WireModel):
    """Null polymorphic predicate. Historical name retained for callers."""
    marker: int = field(default=0xffffffff, repr=False)

    def encode(self):
        if self.marker != 0xffffffff:
            raise ValueError('invalid null ability predicate')
        return struct.pack('>I', self.marker)
W.SCHEMAS[NullCurve] = (('marker', 'I'),)


@dataclass(frozen=True)
class MovementModeVariationPredicate:
    """Runtime type 0xa7: DDPredicate_HasMovementModeVariation."""
    byte_08: int = field(default=0, repr=False)
    byte_09: int = field(default=0, repr=False)
    word_0c: int = field(default=0xffffffff, repr=False)

    def encode(self):
        try:
            return struct.pack('>IBBI', 0xa7, self.byte_08, self.byte_09, self.word_0c)
        except (struct.error, TypeError, OverflowError):
            raise ValueError('invalid movement-mode predicate') from None


PREDICATE = object()


@dataclass(frozen=True)
class EffectPair(W.WireModel):
    curve_e4: object = field(default=NullCurve(), repr=False)
    reference_00: W.AssetReference = field(default=W.AssetReference(), repr=False)
    words_54: tuple = field(default=(0,0), repr=False)
    reference_58: W.AssetReference = field(default=W.AssetReference(), repr=False)
    raw_ac: bytes = field(default=b'', repr=False)
    raw_c8: bytes = field(default=b'', repr=False)
W.SCHEMAS[EffectPair] = (
    ('curve_e4', PREDICATE), ('reference_00', W.AssetReference),
    ('words_54', W.T('H','H')), ('reference_58', W.AssetReference),
    ('raw_ac', 'string'), ('raw_c8', 'string'),
)

def _write(kind, value):
    if kind is PREDICATE:
        if not isinstance(value, (NullCurve, MovementModeVariationPredicate)):
            raise ValueError('invalid ability predicate')
        return value.encode()
    if kind is EffectPair:
        if not isinstance(value, EffectPair):
            raise ValueError('invalid effect pair')
        return value.encode()
    if isinstance(kind, tuple) and kind[0] == 'vector' and kind[1] is EffectPair:
        if len(value) > kind[2]:
            raise ValueError('effect-pair collection too large')
        return kcodec.unsigned(len(value)) + b''.join(_write(EffectPair, item) for item in value)
    return W._write(kind, value)


def _effect_pair_encode(self):
    return b''.join(_write(kind, getattr(self, name)) for name, kind in W.SCHEMAS[EffectPair])
EffectPair.encode = _effect_pair_encode

SCHEMA = [('identifier','I')]
SCHEMA += [(f'word_{at:02x}','H') for at in (4,6,8,10)]
SCHEMA += [(f'word_{at:02x}','I') for at in (0xc,0x10)]
SCHEMA += [(f'word_{at:02x}','H') for at in (0x14,0x16)]
SCHEMA += [('word_18','I'), ('word_1c','I'), ('raw_20','string'), ('raw_3c','string')]
SCHEMA += [(f'word_{at:02x}','I') for at in range(0x58,0x74,4)]
SCHEMA += [('integer_74','signed'), ('byte_78','B'), ('word_7c','I'), ('byte_80','B'), ('word_82','H'),
 ('vector_84', W.V(W.T('I','I'))), ('word_a4','I'),
 ('integer_a8','signed'), ('integer_ac','signed'), ('integer_b0','signed'),
 ('word_b4','I'), ('integer_b8','signed'), ('word_bc','I'), ('raw_c0','string'),
 ('word_dc','I'), ('word_e0','I'), ('word_e4','I'), ('byte_e8','B'),
 ('map_ec', W.M('I', W.V(W.AssetReference))), ('set_114', W.V('I')),
 ('set_13c', W.V('I')), ('map_164', W.M('I',W.V('I'))),
 ('set_18c',W.V('I')), ('word_1b4','I'), ('pair_1b8',EffectPair),
 ('pairs_2a4',W.V(EffectPair)), ('integer_2c4','signed'),
 ('set_2c8',W.V('I')), ('set_2f0',W.V('I')), ('set_318',W.V('I')),
 ('set_340',W.V('I')), ('strings_368',W.V('string')), ('word_390','I')]
AbilityDefinition = make_dataclass('AbilityDefinition',
 [(name, object, field(repr=False)) for name, _ in SCHEMA],
 bases=(W.WireModel,), frozen=True)
W.SCHEMAS[AbilityDefinition] = tuple(SCHEMA)

def _ability_encode(self):
    return b''.join(_write(kind, getattr(self, name)) for name, kind in SCHEMA)
AbilityDefinition.encode = _ability_encode


class Reader(W._Reader):
    def read(self, kind):
        if kind is PREDICATE:
            type_id = super().read('I')
            if type_id == 0xffffffff:
                return NullCurve()
            if type_id == 0xa7:
                return MovementModeVariationPredicate(
                    super().read('B'), super().read('B'), super().read('I'))
            raise ValueError('unsupported ability predicate type')
        result = super().read(kind)
        if kind is NullCurve and result.marker != 0xffffffff:
            raise ValueError('unsupported nonnull ability predicate')
        return result

def read_collection(data, at):
    r = Reader(data, at)
    rows = r.read(W.V(AbilityDefinition))
    return rows, r.at

def strings(definition):
    def walk(value):
        if isinstance(value,bytes):
            yield value
        elif isinstance(value, W.AssetReference):
            yield value.raw_08
            for parameter in value.parameters:
                yield parameter.key
                yield parameter.value
        elif isinstance(value,EffectPair):
            for name, _ in W.SCHEMAS[EffectPair]:
                yield from walk(getattr(value,name))
        elif isinstance(value,tuple):
            for item in value:
                yield from walk(item)
    for name,_ in SCHEMA:
        yield from walk(getattr(definition,name))

STATIC = bytes.fromhex('10630001')

def collections(messages):
    """Yield exactly decoded category10 responses with all earlier categories empty.

    The caller may count unsupported curves separately. No scan of raw text or
    guessed record boundary is used to claim an identifier's meaning.
    """
    for direction,data in messages:
        if direction != 'S>C' or data[:4] != STATIC:
            continue
        reader = W._Reader(data,12)
        for index in range(11):
            start = reader.at
            count = reader.read('unsigned')
            if count:
                break
        if index != 10 or not count:
            continue
        yield read_collection(data,start)[0]

def public_summary(definition):
    """Named/UI fields established by exact definitions and retail labels."""
    return {
        'id': definition.identifier,
        'name': definition.pair_1b8.reference_00.raw_08.decode('utf8','replace'),
        'description': definition.pair_1b8.reference_58.raw_08.decode('utf8','replace'),
        'icon': definition.pair_1b8.raw_ac.decode('utf8','replace'),
        'cast_asset': definition.raw_20.decode('utf8','replace'),
        'assets': sorted(set(s.decode('ascii') for s in strings(definition)
                            if s.startswith(b'D') and b'.' in s and b' ' not in s
                            and s.isascii())),
    }

def native_default_pair():
    """Constructor140a3d8f0, preserving all AssetReference member defaults.

    The extended wire form explicitly represents the nativeu64/parameter
    members. This is a choice of equivalent codec representation, not a
    constructor-controlled stream-mode flag.
    """
    reference=W.AssetReference(u8_00=0,u8_01=0,i32_04=22,
                               extended=1,u64_24=0xffffffffffffffff)
    return EffectPair(reference_00=reference,words_54=(0xffff,0xffff),
                      reference_58=reference)

def native_default_definition():
    """Default wire fields from native140a39f90;no captured Fire template.

    Defaults establish a fully framed record, not working gameplay semantics.
    Public authored name/icon/effect/behavior fields must be assigned separately.
    """
    values={name:(b''if kind=='string'else ()if isinstance(kind,tuple)else 0)
            for name,kind in SCHEMA}
    values.update(identifier=0xffffffff,integer_74=0,byte_78=1,word_7c=10,
                  word_82=0xffff,word_a4=0xffffffff,integer_a8=9,
                  integer_ac=0,integer_b0=-1,integer_b8=-1,
                  word_bc=0x3f800000,word_dc=0xffffffff,word_e0=0xffffffff,
                  word_1b4=0xffffffff,pair_1b8=native_default_pair(),
                  integer_2c4=-1,word_390=0xbf800000)
    values.update({f'word_{at:02x}':0xffffffff for at in range(0x58,0x74,4)})
    return AbilityDefinition(**values)
