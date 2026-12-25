"""Typed JoinResponse and nested client configuration, with neutral offset names.

Recovered from FUN_140d62280/1411797c0/140d66070. No payload logging.
"""
from dataclasses import dataclass, field, replace
import character as wire
from interest import split64

JOIN = bytes.fromhex('100e0005')


def _halves(value):
    encoded = split64(value)
    import kcodec
    high, at = kcodec.read_signed(encoded)
    low, _ = kcodec.read_signed(encoded, at)
    return high, low


def _join_halves(pair):
    return (pair[0] & 0xffffffff) << 32 | pair[1] & 0xffffffff


@dataclass(frozen=True)
class Proxy(wire.WireModel):
    split64_00: tuple[int, int] = field(default=(0, 0), repr=False)
    i32_08: int = field(default=0, repr=False)
    words_10: tuple[int, int, int] = field(default=(0, 0, 0), repr=False)
    words_20: tuple[int, int, int] = field(default=(0, 0, 0), repr=False)
    words_30: tuple[int, ...] = field(default=(0,) * 7, repr=False)
    i32_4c: int = field(default=0, repr=False)
    u8_50: int = field(default=0, repr=False)
    i32_54: int = field(default=0, repr=False)

    @property
    def entity_key(self):
        return _join_halves(self.split64_00)

    def with_entity_key(self, value):
        return replace(self, split64_00=_halves(value))


@dataclass(frozen=True)
class ConfigValue(wire.WireModel):
    u32_2c: int = field(default=0, repr=False)
    u32_30: int = field(default=0, repr=False)
    u64_34: int = field(default=0, repr=False)
    u32_3c: int = field(default=0, repr=False)
    u32_40: int = field(default=0, repr=False)
    strings_44: tuple[bytes, ...] = field(default=(), repr=False)


@dataclass(frozen=True)
class Configuration(wire.WireModel):
    bytes_00: tuple[int, ...] = field(default=(0,) * 4, repr=False)
    u32_04: int = field(default=0, repr=False)
    u8_08: int = field(default=0, repr=False)
    words_0c: tuple[int, ...] = field(default=(0,) * 10, repr=False)
    words_34: tuple[int, int] = field(default=(0, 0), repr=False)
    u32s_3c: tuple[int, ...] = field(default=(), repr=False)
    u8_5c: int = field(default=0, repr=False)
    u32s_60: tuple[int, ...] = field(default=(), repr=False)
    bytes_80: tuple[int, ...] = field(default=(0,) * 4, repr=False)
    u32_84: int = field(default=0, repr=False)
    bytes_88: tuple[int, ...] = field(default=(0,) * 3, repr=False)
    map_8c: tuple[tuple[bytes, ConfigValue], ...] = field(default=(), repr=False)
    u8_b4: int = field(default=0, repr=False)
    u32_b8: int = field(default=0, repr=False)
    bytes_bc: tuple[int, ...] = field(default=(0,) * 19, repr=False)
    words_d0: tuple[tuple[int, int, int], ...] = field(default=(), repr=False)
    u8_f0: int = field(default=0, repr=False)
    set_f4: tuple[int, ...] = field(default=(), repr=False)
    u32_11c: int = field(default=0, repr=False)
    u16_120: int = field(default=0, repr=False)
    u16_122: int = field(default=0, repr=False)
    u8_124: int = field(default=0, repr=False)


@dataclass(frozen=True)
class JoinResponse(wire.WireModel):
    proxy: Proxy = field(default=Proxy(), repr=False)
    split64_100: tuple[int, int] = field(default=(0, 0), repr=False)
    u32_108: int = field(default=0, repr=False)
    configuration: Configuration = field(default=Configuration(), repr=False)
    raw_234: bytes = field(default=b'', repr=False)
    u32_250: int = field(default=0, repr=False)

    @property
    def value_100(self):
        return _join_halves(self.split64_100)

    def with_value_100(self, value):
        return replace(self, split64_100=_halves(value))

    def encode(self):
        _validate(self)
        canonical = replace(self, configuration=replace(self.configuration,
                                                        set_f4=tuple(sorted(self.configuration.set_f4))))
        return JOIN + wire._write_model(canonical)


T, V, M = wire.T, wire.V, wire.M
wire.SCHEMAS.update({
    Proxy: (('split64_00', T('signed', 'signed')), ('i32_08', 'signed'),
            ('words_10', T(*('I',) * 3)), ('words_20', T(*('I',) * 3)),
            ('words_30', T(*('I',) * 7)), ('i32_4c', 'signed'), ('u8_50', 'B'), ('i32_54', 'signed')),
    ConfigValue: (('u32_2c', 'I'), ('u32_30', 'I'), ('u64_34', 'Q'), ('u32_3c', 'I'),
                  ('u32_40', 'I'), ('strings_44', V('string'))),
    Configuration: (('bytes_00', T(*('B',) * 4)), ('u32_04', 'I'), ('u8_08', 'B'),
                    ('words_0c', T(*('I',) * 10)), ('words_34', T('I', 'I')),
                    ('u32s_3c', V('I', 0x400)), ('u8_5c', 'B'), ('u32s_60', V('I', 0x400)),
                    ('bytes_80', T(*('B',) * 4)), ('u32_84', 'I'), ('bytes_88', T(*('B',) * 3)),
                    ('map_8c', M('string', ConfigValue)), ('u8_b4', 'B'), ('u32_b8', 'I'),
                    ('bytes_bc', T(*('B',) * 19)), ('words_d0', V(T('I', 'I', 'I'))),
                    ('u8_f0', 'B'), ('set_f4', V('I')), ('u32_11c', 'I'), ('u16_120', 'H'),
                    ('u16_122', 'H'), ('u8_124', 'B')),
    JoinResponse: (('proxy', Proxy), ('split64_100', T('signed', 'signed')), ('u32_108', 'I'),
                   ('configuration', Configuration), ('raw_234', 'string'), ('u32_250', 'unsigned')),
})


def _validate(value):
    entries = value.configuration.set_f4
    if len(entries) != len(set(entries)):
        raise ValueError('duplicate join configuration set entry')


def read_join_response(data):
    value = wire._read_message(data, JOIN, JoinResponse)
    _validate(value)
    return value
