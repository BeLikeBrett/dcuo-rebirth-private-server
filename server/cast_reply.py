"""ActivateAbilityOnClient wire schema recovered from the retail serializer.

140d1ff20 serializes the nested record via140d1fa30 then a compact signed
field. Unknown semantics use native offsets. No fields are logged.
"""
from dataclasses import dataclass, field, replace
import character as W

ACTIVATE = bytes.fromhex('100e0010')


@dataclass(frozen=True)
class Activation(W.WireModel):
    split64_00: tuple[int, int] = field(default=(0, 0), repr=False)
    u32_08: int = field(default=0, repr=False)
    split64_0c: tuple[int, int] = field(default=(0, 0), repr=False)
    bytes_14: tuple[int, ...] = field(default=(0,) * 4, repr=False)
    u32_18: int = field(default=0, repr=False)
    integers_1c: tuple[int, ...] = field(default=(0,) * 4, repr=False)
    words_2c: tuple[int, ...] = field(default=(0,) * 5, repr=False)
    i32_40: int = field(default=0, repr=False)
    u32_44: int = field(default=0, repr=False)
    i32_48: int = field(default=0, repr=False)
    u16_4c: int = field(default=0, repr=False)
    u16_4e: int = field(default=0, repr=False)
    u32_50: int = field(default=0, repr=False)
    i32_54: int = field(default=0, repr=False)
    raw_58: bytes = field(default=b'', repr=False)
    raw_74: bytes = field(default=b'', repr=False)
    words_90: tuple[int, int, int] = field(default=(0, 0, 0), repr=False)


@dataclass(frozen=True)
class ActivateOnClient(W.WireModel):
    activation: Activation = field(default=Activation(), repr=False)
    i32_140: int = field(default=0, repr=False)

    def encode(self):
        return ACTIVATE + W._write_model(self)


T = W.T
W.SCHEMAS.update({
    Activation: (('split64_00', T('signed', 'signed')), ('u32_08', 'I'),
                 ('split64_0c', T('signed', 'signed')), ('bytes_14', T(*('B',) * 4)),
                 ('u32_18', 'I'), ('integers_1c', T(*('signed',) * 4)),
                 ('words_2c', T(*('I',) * 5)), ('i32_40', 'signed'),
                 ('u32_44', 'unsigned'), ('i32_48', 'signed'),
                 ('u16_4c', 'H'), ('u16_4e', 'H'), ('u32_50', 'I'), ('i32_54', 'signed'),
                 ('raw_58', 'string'), ('raw_74', 'string'), ('words_90', T('I', 'I', 'I'))),
    ActivateOnClient: (('activation', Activation), ('i32_140', 'signed')),
})


def read_message(data, at=0):
    if data[at:at + 4] != ACTIVATE:
        raise ValueError('unexpected ActivateAbilityOnClient header')
    reader = W._Reader(data, at + 4)
    value = reader.read(ActivateOnClient)
    return value, reader.at


def decode(data):
    value, at = read_message(data, 0)
    if at != len(data):
        raise ValueError('trailing ActivateAbilityOnClient bytes')
    return value


def native_default():
    """Constructor 140d11eb0 defaults for CmdTranslatorActivateAbilityOnClient."""
    activation = Activation(
        split64_00=(-1, -1), u32_08=0xffffffff, split64_0c=(-1, -1),
        bytes_14=(0, 0, 0, 0), u32_18=0xffffffff,
        integers_1c=(-1, -1, -1, -1), words_2c=(0xffffffff,) * 5,
        i32_40=0, u32_44=10, i32_48=0, u16_4c=0, u16_4e=0,
        u32_50=0, i32_54=-1, raw_58=b'', raw_74=b'', words_90=(0, 0, 0))
    return ActivateOnClient(activation, 0)


def _split_tuple(value):
    if type(value) is not int or not 0 <= value < (1 << 64):
        raise ValueError('invalid authored cast entity key')
    halves = (value >> 32, value & 0xffffffff)
    return tuple(x if x < (1 << 31) else x - (1 << 32) for x in halves)


def authored(caster, ability_id, target=0xffffffffffffffff, primary_asset=b'', secondary_asset=b'', vector=(0, 0, 0)):
    if (type(ability_id) is not int or not 0 <= ability_id <= 0xffffffff
            or not isinstance(primary_asset, bytes) or not isinstance(secondary_asset, bytes)
            or len(primary_asset) > 0x1000 or len(secondary_asset) > 0x1000
            or not isinstance(vector, tuple) or len(vector) != 3
            or any(type(v) is not int or not 0 <= v <= 0xffffffff for v in vector)):
        raise ValueError('invalid authored cast notification')
    base = native_default()
    activation = replace(base.activation, split64_00=_split_tuple(caster), u32_08=ability_id,
                         split64_0c=_split_tuple(target), raw_58=primary_asset, raw_74=secondary_asset,
                         words_90=vector)
    return replace(base, activation=activation)


def from_definition(caster, definition, target, category, variant, vector=(0, 0, 0)):
    """Author a general-path playback instruction from public definition fields.

Healthy tutorial correlation establishes keys60/64/68, category=weapon,
variant=movement, integer74, flags10 and integerb0. Mode7c is the definition
mode; byte16=1 deliberately requests authoritative general-path playback.
This builder does not prove a particular power's rendered FX.
"""
    if any(type(v) is not int or not 0 <= v <= 0xffffffff for v in (category, variant)):
        raise ValueError('invalid authored playback source')
    base = authored(caster, definition.identifier, target, definition.raw_20, definition.raw_3c, vector)
    flags = definition.word_10
    if flags >= 1 << 31:
        flags -= 1 << 32
    activation = replace(base.activation,
        bytes_14=(1, 0, 1, 0),
        words_2c=(definition.word_60, definition.word_64, definition.word_68, category, variant),
        i32_40=definition.integer_74, u32_44=definition.word_7c,
        i32_48=flags, i32_54=definition.integer_b0,
        u16_4c=definition.pair_1b8.words_54[0], u16_4e=definition.pair_1b8.words_54[1])
    return replace(base, activation=activation)
