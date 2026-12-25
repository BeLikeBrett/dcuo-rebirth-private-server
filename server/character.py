"""Character selection schemas recovered from the 2026-10-01 retail client.

Object-offset labels deliberately preserve unknown semantics. Full response,
record, appearance, asset references and play request are decoded positionally.
Private identifiers/strings never appear in representations or errors.
"""
from dataclasses import dataclass, field
import struct
import kcodec

LIST = bytes.fromhex('10360004')
PLAY = bytes.fromhex('10360017')
LIMIT = 0x100000


class WireModel:
    def encode(self):
        return _write_model(self)


@dataclass(frozen=True)
class AssetParameter(WireModel):
    key: bytes = field(default=b'', repr=False)
    value: bytes = field(default=b'', repr=False)
    u8_5d: int = field(default=0, repr=False)
    u32_50: int = field(default=0, repr=False)
    i32_54: int = field(default=0, repr=False)
    i32_58: int = field(default=0, repr=False)
    u8_5c: int = field(default=0, repr=False)


@dataclass(frozen=True)
class AssetReference(WireModel):
    u8_00: int = field(default=0, repr=False)
    u8_01: int = field(default=1, repr=False)
    i32_04: int = field(default=2, repr=False)
    raw_08: bytes = field(default=b'', repr=False)
    extended: int = field(default=0, repr=False)
    u64_24: int = field(default=0, repr=False)
    parameters: tuple[AssetParameter, ...] = field(default=(), repr=False)


@dataclass(frozen=True)
class AppearanceEntry(WireModel):
    u32_00: int = field(default=0, repr=False)
    words_10: tuple[int, int, int] = field(default=(0, 0, 0), repr=False)
    words_20: tuple[int, int, int] = field(default=(0, 0, 0), repr=False)
    words_30: tuple[int, int, int] = field(default=(0, 0, 0), repr=False)
    i32_40: int = field(default=0, repr=False)
    raw_44: bytes = field(default=b'', repr=False)
    bytes_60: tuple[int, int, int, int] = field(default=(0, 0, 0, 0), repr=False)
    u32_64: int = field(default=0, repr=False)
    i32_68: int = field(default=0, repr=False)


@dataclass(frozen=True)
class Appearance(WireModel):
    entries_00: tuple[AppearanceEntry, ...] = field(default=(), repr=False)
    words_20: tuple[tuple[int, int, int], ...] = field(default=(), repr=False)
    integers_40: tuple[tuple[int, int, int], ...] = field(default=(), repr=False)
    bytes_60: tuple[int, ...] = field(default=(), repr=False)
    bytes_80: tuple[int, ...] = field(default=(), repr=False)
    integers_a0: tuple[int, ...] = field(default=(), repr=False)
    strings_c0: tuple[tuple[int, bytes], ...] = field(default=(), repr=False)
    words_e0: tuple[tuple[int, tuple[int, ...]], ...] = field(default=(), repr=False)


@dataclass(frozen=True)
class CharacterRecord(WireModel):
    u32_00: int = field(default=0, repr=False)
    u32_04: int = field(default=0, repr=False)
    u32_08: int = field(default=0, repr=False)
    name: bytes = field(default=b'', repr=False)
    references: tuple[AssetReference, ...] = field(default=(AssetReference(),) * 5, repr=False)
    u8_1cc: int = field(default=0, repr=False)
    u8_1cd: int = field(default=0, repr=False)
    level: int = field(default=1, repr=False)
    u64_1d4: int = field(default=0, repr=False)
    u32_1dc: int = field(default=0, repr=False)
    u32_1e0: int = field(default=0, repr=False)
    raw_1e4: bytes = field(default=b'', repr=False)
    appearance: Appearance = field(default=Appearance(), repr=False)
    i32_308: int = field(default=0, repr=False)
    raw_30c: bytes = field(default=b'', repr=False)
    raw_328: bytes = field(default=b'', repr=False)
    u8_344: int = field(default=0, repr=False)
    u8_345: int = field(default=0, repr=False)
    u32_348: int = field(default=0, repr=False)
    u8_34c: int = field(default=0, repr=False)
    u8_34d: int = field(default=0, repr=False)
    u64_350: int = field(default=0, repr=False)
    u32_358: int = field(default=0, repr=False)
    u32_35c: int = field(default=0, repr=False)
    i32_360: int = field(default=0, repr=False)


@dataclass(frozen=True)
class CharacterList(WireModel):
    u64_9c: int = field(default=0, repr=False)
    raw_a4: bytes = field(default=b'', repr=False)
    u32_c0: int = field(default=0, repr=False)
    i32_c4: int = field(default=0, repr=False)
    slot_limit: int = field(default=3, repr=False)
    u32_cc: int = field(default=0, repr=False)
    u32_d0: int = field(default=0, repr=False)
    u64_d4: int = field(default=0xffffffffffffffff, repr=False)
    u32_dc: int = field(default=0, repr=False)
    u32_e0: int = field(default=0, repr=False)
    map_e4: tuple[tuple[int, int], ...] = field(default=(), repr=False)
    characters: tuple[CharacterRecord, ...] = field(default=(), repr=False)
    u32s_12c: tuple[int, ...] = field(default=(), repr=False)
    u32s_14c: tuple[int, ...] = field(default=(), repr=False)

    def encode(self):
        return LIST + _write_model(self)


@dataclass(frozen=True)
class CharacterPlayRequest(WireModel):
    u64_9c: int = field(default=0, repr=False)
    raw_a4: bytes = field(default=b'', repr=False)
    u32_c0: int = field(default=0, repr=False)
    u32_c4: int = field(default=0, repr=False)
    u32_c8: int = field(default=0, repr=False)
    u32_cc: int = field(default=0, repr=False)
    name: bytes = field(default=b'', repr=False)
    i32_ec: int = field(default=0, repr=False)

    def encode(self):
        return PLAY + _write_model(self)


# fixed tuple, counted vector and counted key/value map descriptors
T = lambda *parts: ('tuple', parts)
V = lambda part, limit=LIMIT: ('vector', part, limit)
M = lambda key, value: ('map', key, value)
BASE = (('u64_9c', 'Q'), ('raw_a4', 'string'), ('u32_c0', 'unsigned'))
SCHEMAS = {
    AssetParameter: (('key', 'string'), ('value', 'string'), ('u8_5d', 'B'),
                     ('u32_50', 'I'), ('i32_54', 'signed'), ('i32_58', 'signed'), ('u8_5c', 'B')),
    AppearanceEntry: (('u32_00', 'I'), ('words_10', T('I', 'I', 'I')),
                      ('words_20', T('I', 'I', 'I')), ('words_30', T('I', 'I', 'I')),
                      ('i32_40', 'signed'), ('raw_44', 'string'), ('bytes_60', T('B', 'B', 'B', 'B')),
                      ('u32_64', 'I'), ('i32_68', 'signed')),
    Appearance: (('entries_00', V(AppearanceEntry)), ('words_20', V(T('I', 'I', 'I'))),
                 ('integers_40', V(T('signed', 'signed', 'signed'))), ('bytes_60', V('B')),
                 ('bytes_80', V('B')), ('integers_a0', V('signed')),
                 ('strings_c0', V(T('I', 'string'))), ('words_e0', M('H', T(*('I',) * 9)))),
    CharacterRecord: (('u32_00', 'unsigned'), ('u32_04', 'I'), ('u32_08', 'unsigned'), ('name', 'string'),
                      ('references', T(*(AssetReference,) * 5)), ('u8_1cc', 'B'), ('u8_1cd', 'B'),
                      ('level', 'unsigned'), ('u64_1d4', 'Q'), ('u32_1dc', 'I'), ('u32_1e0', 'I'),
                      ('raw_1e4', 'string'), ('appearance', Appearance), ('i32_308', 'signed'),
                      ('raw_30c', 'string'), ('raw_328', 'string'), ('u8_344', 'B'), ('u8_345', 'B'),
                      ('u32_348', 'I'), ('u8_34c', 'B'), ('u8_34d', 'B'), ('u64_350', 'Q'),
                      ('u32_358', 'unsigned'), ('u32_35c', 'unsigned'), ('i32_360', 'signed')),
    CharacterList: BASE + (('i32_c4', 'signed'), ('slot_limit', 'I'), ('u32_cc', 'I'), ('u32_d0', 'I'),
                           ('u64_d4', 'Q'), ('u32_dc', 'I'), ('u32_e0', 'I'), ('map_e4', M('I', 'I')),
                           ('characters', V(CharacterRecord)), ('u32s_12c', V('I')), ('u32s_14c', V('I'))),
    CharacterPlayRequest: BASE + (('u32_c4', 'unsigned'), ('u32_c8', 'I'), ('u32_cc', 'unsigned'),
                                  ('name', 'string'), ('i32_ec', 'signed')),
}
ASSET_BASE = (('u8_00', 'B'), ('u8_01', 'B'), ('i32_04', 'signed'), ('raw_08', 'string'), ('extended', 'B'))


def _write_model(model):
    if isinstance(model, AssetReference):
        data = b''.join(_write(kind, getattr(model, name)) for name, kind in ASSET_BASE)
        if model.extended:
            if len(model.parameters) > 256 or len({p.key for p in model.parameters}) != len(model.parameters):
                raise ValueError('invalid asset parameter map')
            data += _write('Q', model.u64_24) + _write(V(AssetParameter, 256), sorted(model.parameters, key=lambda p: p.key))
        elif model.u64_24 or model.parameters:
            raise ValueError('asset extension fields without flag')
        return data
    return b''.join(_write(kind, getattr(model, name)) for name, kind in SCHEMAS[type(model)])


def _write(kind, value):
    if kind == 'unsigned':
        return kcodec.unsigned(value)
    if kind == 'signed':
        return kcodec.signed(value)
    if kind == 'string':
        if not isinstance(value, bytes) or len(value) > 0x1000:
            raise ValueError('invalid bounded string')
        return kcodec.unsigned(len(value)) + value
    if isinstance(kind, type):
        if not isinstance(value, kind):
            raise ValueError('invalid nested record')
        return _write_model(value)
    if isinstance(kind, tuple):
        if kind[0] == 'tuple':
            if len(value) != len(kind[1]):
                raise ValueError('invalid fixed tuple length')
            return b''.join(_write(t, x) for t, x in zip(kind[1], value))
        limit = kind[2] if kind[0] == 'vector' else LIMIT
        if len(value) > limit:
            raise ValueError('collection too large')
        if kind[0] == 'map':
            if len({x[0] for x in value}) != len(value):
                raise ValueError('duplicate map key')
            value = sorted(value, key=lambda x: x[0])
            item = T(kind[1], kind[2])
        else:
            item = kind[1]
        return kcodec.unsigned(len(value)) + b''.join(_write(item, x) for x in value)
    try:
        return struct.pack('>' + kind, value)
    except (struct.error, TypeError, OverflowError):
        raise ValueError('fixed integer out of range') from None


class _Reader:
    def __init__(self, data, at):
        self.data, self.at = data, at

    def read(self, kind):
        if kind in ('unsigned', 'signed'):
            f = kcodec.read_unsigned if kind == 'unsigned' else kcodec.read_signed
            value, self.at = f(self.data, self.at)
            return value
        if kind == 'string':
            n = self.read('unsigned')
            if n > 0x1000:
                raise ValueError('bounded string too large')
            return self.take(n)
        if isinstance(kind, type):
            if kind is AssetReference:
                values = {name: self.read(t) for name, t in ASSET_BASE}
                if values['extended']:
                    values['u64_24'] = self.read('Q')
                    values['parameters'] = self.read(V(AssetParameter, 256))
                    if len(values['parameters']) > 256 or len({p.key for p in values['parameters']}) != len(values['parameters']):
                        raise ValueError('asset parameter map too large')
                return kind(**values)
            return kind(**{name: self.read(t) for name, t in SCHEMAS[kind]})
        if isinstance(kind, tuple):
            if kind[0] == 'tuple':
                return tuple(self.read(t) for t in kind[1])
            n = self.read('unsigned')
            limit = kind[2] if kind[0] == 'vector' else LIMIT
            if n > limit or n > len(self.data) - self.at:
                raise ValueError('invalid collection count')
            item = T(kind[1], kind[2]) if kind[0] == 'map' else kind[1]
            values = tuple(self.read(item) for _ in range(n))
            if kind[0] == 'map' and len({v[0] for v in values}) != n:
                raise ValueError('duplicate map key')
            return values
        return struct.unpack('>' + kind, self.take(struct.calcsize('>' + kind)))[0]

    def take(self, n):
        end = self.at + n
        if self.at < 0 or end > len(self.data):
            raise ValueError('truncated character data')
        value, self.at = bytes(self.data[self.at:end]), end
        return value


def _read_message(data, header, kind):
    if data[:4] != header:
        raise ValueError('unexpected character message header')
    reader = _Reader(data, 4)
    value = reader.read(kind)
    if reader.at != len(data):
        raise ValueError('trailing character message bytes')
    return value


def read_character_list(data):
    return _read_message(data, LIST, CharacterList)


def read_character_play_request(data):
    return _read_message(data, PLAY, CharacterPlayRequest)
