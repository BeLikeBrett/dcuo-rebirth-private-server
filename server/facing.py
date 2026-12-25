"""Validated avatar forward direction and the retail finite binary16 conversion.

AS InputState.u32x3_b0 is a three-float forward vector, not Euler angles.
The same representation appears in zoning transform.u32x3_20; replicated
physics interface 2/property 13 uses three binary16 components. See
docs/facing-schema.md for the static/capture evidence and remaining limits.
"""
import math
import struct


DEFAULT = (0x3f800000, 0, 0)


def validate(bits):
    """Return unchanged float32 words for a finite, approximately unit vector.

    The 1% squared-length tolerance accommodates spawn placement and binary16
    quantization. It does not normalize, flatten pitch, or invent a direction
    for a zero vector. Errors deliberately exclude private player values.
    """
    if (not isinstance(bits, tuple) or len(bits) != 3
            or any(type(word) is not int or not 0 <= word <= 0xffffffff
                   for word in bits)):
        raise ValueError('invalid player facing')
    values = struct.unpack('>fff', struct.pack('>III', *bits))
    if (not all(math.isfinite(value) for value in values)
            or abs(sum(value * value for value in values) - 1.0) > 0.01):
        raise ValueError('invalid player facing')
    return bits


def _finite_half(word):
    """Mirror FUN_141189630 for an already validated finite float32 word.

    Native conversion rounds a discarded midpoint upward in magnitude, rather
    than ties-to-even. Python's struct binary16 encoder has a different rule.
    """
    sign = (word >> 16) & 0x8000
    exponent = ((word >> 23) & 0xff) - 0x70
    fraction = word & 0x7fffff
    if exponent >= 0x1f:
        return sign | 0x7c00
    if exponent <= 0:
        shift = 14 - exponent
        if shift >= 25:
            return sign
        mantissa = fraction | 0x800000
        return sign | ((mantissa >> shift) + ((mantissa >> (shift - 1)) & 1))
    return (sign | (exponent << 10) | (fraction >> 13)) + ((fraction >> 12) & 1)


def to_half(bits):
    """Encode owned forward direction for physics property 13, retaining zeros."""
    return tuple(_finite_half(word) for word in validate(bits))
