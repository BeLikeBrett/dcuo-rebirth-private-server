"""Re-word recorded tutorial hint cards (100e0212) for another power set.

The cards are recorded content from a Fire character. Their texts are
length-prefixed strings (compact unsigned length, then bytes); this module
finds the string fields that contain given words and re-encodes them with
correct prefixes. Nothing else in the message changes.
"""
import kcodec

HINT = bytes.fromhex('100e0212')


def _printable(b):
    return 32 <= b < 127 or b in (9, 10, 13)


def string_fields(data):
    """[(prefix start, text start, text end)] for every printable string field."""
    out, at = [], 4
    while at < len(data):
        found = None
        for width in (1, 2, 3):
            try:
                length, start = kcodec.read_unsigned(data, at)
            except (ValueError, IndexError):
                break
            if start - at != width:
                continue
            end = start + length
            if 3 <= length <= 4096 and end <= len(data) and all(_printable(b) for b in data[start:end]):
                found = (at, start, end)
            break
        if found:
            out.append(found)
            at = found[2]
        else:
            at += 1
    return out


def rewrite(data, change):
    """Apply change(text bytes) -> text bytes to every string field."""
    pieces, last = [], 0
    for prefix, start, end in string_fields(data):
        text = data[start:end]
        new = change(text)
        if new == text:
            continue
        pieces.append(data[last:prefix])
        pieces.append(kcodec.unsigned(len(new)) + new)
        last = end
    pieces.append(data[last:])
    return b''.join(pieces)


def for_power(wire, power_set, first, second, first_description):
    """A Fire tutorial card re-worded for `power_set` (names as bytes)."""
    if wire[:4] != HINT:
        return wire

    def change(text):
        text = text.replace(b'to spread scorching flames that damage enemies near your target.',
                            b'- ' + first_description)
        return (text.replace(b'Detonate', first).replace(b'Flashpoint', second)
                .replace(b'>Fire<', b'>' + power_set + b'<'))
    return rewrite(wire, change)
