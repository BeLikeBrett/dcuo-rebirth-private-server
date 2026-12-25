"""KStream compact 32-bit integers (2026-10-01 client, StreamUtil.cpp).

Unsigned: FUN_141189c00 / FUN_141189d20. Signed: FUN_141189870 /
FUN_1411899a0. The tag counts bytes; a leading payload nibble can share it.
Signed negative tags are the corresponding positive tag plus five.
"""


def _encode(magnitude, negative=False):
    nibbles = max(1, (magnitude.bit_length() + 3) // 4)
    tag = nibbles // 2 + 1 + (5 if negative else 0)
    if nibbles == 8:
        return bytes([tag]) + magnitude.to_bytes(4, "big")
    packed = magnitude | (tag << (4 * nibbles))
    return packed.to_bytes(nibbles // 2 + 1, "big")


def unsigned(value):
    if not 0 <= value <= 0xffffffff:
        raise ValueError("compact u32 out of range")
    return _encode(value)


def signed(value):
    if not -(1 << 31) <= value < (1 << 31):
        raise ValueError("compact i32 out of range")
    return _encode(abs(value), value < 0)


def _read(data, offset, allow_signed):
    if not 0 <= offset < len(data):
        raise ValueError("missing compact integer")
    first = data[offset]
    tag = first >> 4 or first & 15
    value = first & 15 if first >> 4 else 0
    negative = allow_signed and tag > 5
    if negative:
        tag -= 5
    if tag > 5:
        raise ValueError("invalid compact integer tag")
    end = offset + 1 + max(0, tag - 1)
    if end > len(data):
        raise ValueError("truncated compact integer")
    for byte in data[offset + 1:end]:
        value = (value << 8) | byte
    value = -value if negative else value
    low, high = (-(1 << 31), (1 << 31) - 1) if allow_signed else (0, 0xffffffff)
    if not low <= value <= high:
        raise ValueError("compact integer out of range")
    return value, end


def read_unsigned(data, offset=0):
    """Return (value, next offset), without logging potentially sensitive data."""
    return _read(data, offset, False)


def read_signed(data, offset=0):
    return _read(data, offset, True)
