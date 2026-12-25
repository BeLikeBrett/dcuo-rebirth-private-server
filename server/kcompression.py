"""Zero-run/seven-byte-mask compression from FUN_1411a63b0.

The decompressed length is little-endian, unlike ordinary KStream integers.
This codec handles the observed algorithm, not other compression implementations.
"""
import struct


def decompress(data, *, max_size=16 * 1024 * 1024):
    """Return (decoded bytes, next offset); never log payload contents."""
    if len(data) < 4:
        raise ValueError("missing decompressed length")
    size = int.from_bytes(data[:4], "little")
    if size > max_size:
        raise ValueError("decompressed length exceeds limit")
    out, at = bytearray(), 4
    while len(out) < size:
        if at == len(data):
            raise ValueError("missing compression tag")
        tag = data[at]
        at += 1
        if tag < 0x80:
            if len(out) + tag > size:
                raise ValueError("zero run exceeds decompressed length")
            out.extend(bytes(tag))
        else:
            for bit in range(min(7, size - len(out))):
                value = 0
                if tag & (1 << bit):
                    if at == len(data):
                        raise ValueError("missing masked byte")
                    value = data[at]
                    at += 1
                out.append(value)
    return bytes(out), at


def compress(data):
    """Build a valid stream; encoding choices need not match the retail writer."""
    out = bytearray(struct.pack("<I", len(data)))
    at = 0
    while at < len(data):
        if data[at] == 0:
            end = at
            while end < min(at + 127, len(data)) and data[end] == 0:
                end += 1
            out.append(end - at)
            at = end
        else:
            chunk = data[at:at + 7]
            out.append(0x80 | sum(1 << i for i, value in enumerate(chunk) if value))
            out.extend(value for value in chunk if value)
            at += len(chunk)
    return bytes(out)
