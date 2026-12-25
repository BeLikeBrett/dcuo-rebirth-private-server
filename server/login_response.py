"""Neutral LoginResponse prefix schema with its final configuration retained opaque.

Offset names reflect serializer 140c68930. The response retains account/session
metadata privately; no defaults constitute a working authentication response.
Nested codecs share character.py's bounded positional wire primitives.
"""
from dataclasses import field, make_dataclass

import character as C

LOGIN = bytes.fromhex('10360002')
T, V, M = C.T, C.V, C.M


class _Model:
    def encode(self):
        data = b''.join(self._wire[index] if self._wire
                       and getattr(self, name) == self._original[index]
                       else _write(kind, getattr(self, name))
                       for index, (name, kind) in enumerate(SCHEMAS[type(self)]))
        return LOGIN + data if isinstance(self, LoginResponse) else data


SCHEMAS = {}


def _model(name, schema):
    model = make_dataclass(name, [(key, object, field(repr=False)) for key, _ in schema]
                           + [('_wire', tuple, field(default=(), repr=False, compare=False)),
                              ('_original', tuple, field(default=(), repr=False, compare=False))],
                           bases=(_Model,), frozen=True)
    model.__module__ = __name__
    SCHEMAS[model] = tuple(schema)
    return model


LoginResponse = _model('LoginResponse', [
    ('u16_9c', 'H'), ('u32_a0', 'I'), ('u32_a4', 'I'), ('u32_a8', 'I'),
    ('compact_ac', 'signed'), ('str_b0', 'string'), ('str_cc', 'string'),
    ('compact_e8', 'signed'), ('set_ec', V('I')), ('map_114', M('I', 'I')),
    ('map_13c', M('I', 'I')),
    *[(f'str_{offset:x}', 'string') for offset in (0x164, 0x180, 0x19c, 0x1b8)],
    ('u8_1d4', 'B'), ('str_1d8', 'string'), ('map_1f4', M('I', 'string')),
    ('str_21c', 'string'), ('u8_238', 'B'), ('u32_23c', 'I'), ('u8_240', 'B'),
    *[(f'u32_{offset:x}', 'I') for offset in (0x244, 0x248, 0x24c)],
    *[(f'str_{offset:x}', 'string') for offset in (0x250, 0x26c, 0x288)],
    ('u8_2a4', 'B'), ('str_2a8', 'string'), ('u32_2c4', 'I'), ('set_2c8', V('I')),
    ('u16_2f0', 'H'), ('u8_2f2', 'B'), ('u8_2f3', 'B'), ('u8_2f4', 'B'),
    ('u16_2f6', 'H'), ('str_2f8', 'string'),
    *[(f'u8_{offset:x}', 'B') for offset in (0x314, 0x315, 0x316)],
    ('set_318', V('I')), ('u8_340', 'B'), ('u32_344', 'I'), ('u32_348', 'I'),
    ('u64_34c', 'Q'), ('u64_354', 'Q'), ('u8_35c', 'B'), ('compact_360', 'signed'),
    ('u8_364', 'B'), ('u8_365', 'B'), ('u64_368', 'Q'), ('bytes_374', V('B')),
    ('vector_394', V('I')), ('vector_3b4', V('I')), ('vector_3d4', V('I')),
    ('u32_3f4', 'I'), ('map_3f8', M('I', 'string')), ('configuration_420', 'opaque_tail')])


def _write(kind, value):
    if kind == 'opaque_tail':
        if not isinstance(value, bytes):
            raise ValueError('invalid opaque login configuration')
        return value
    return C._write(kind, value)


class _Reader(C._Reader):
    def read(self, kind):
        if kind == 'opaque_tail':
            return self.take(len(self.data) - self.at)
        if isinstance(kind, type) and kind in SCHEMAS:
            values, wire = {}, []
            for name, t in SCHEMAS[kind]:
                begin = self.at
                values[name] = self.read(t)
                wire.append(bytes(self.data[begin:self.at]))
            return kind(**values, _wire=tuple(wire), _original=tuple(values.values()))
        return super().read(kind)


def encode(message):
    if not isinstance(message, LoginResponse):
        raise ValueError('expected login response')
    return message.encode()


def decode(data):
    if data[:4] != LOGIN:
        raise ValueError('unexpected login response header')
    reader = _Reader(data, 4)
    message = reader.read(LoginResponse)
    if reader.at != len(data):
        raise ValueError('trailing login response bytes')
    return message
