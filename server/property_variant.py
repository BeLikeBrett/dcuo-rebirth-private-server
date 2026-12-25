"""ReplicatedVector/ReplicatedMap change envelopes from the retail client.

FUN_14119fb00 / FUN_14119b740 read two fixed big-endian u16 fields, then
length-delimited changes. Length includes the change type byte, not its u32
length prefix. Nested values remain opaque: their runtime type selects another
virtual reader. This module does not apply changes to component state.

Sequence semantics require further investigation. The reader compares change
ordinal with a saved u16, can skip earlier changes, and saves the second u16.
Payloads and sequence fields never appear in model representations/errors.
"""
from dataclasses import dataclass, field
import struct


@dataclass(frozen=True)
class Change:
    change_type: int = field(repr=False)
    payload: bytes = field(default=b"", repr=False)

    def encode(self):
        if not 0 <= self.change_type <= 0xff:
            raise ValueError("change type out of range")
        if len(self.payload) > 0xfffffffe:
            raise ValueError("change payload too large")
        return (struct.pack(">IB", len(self.payload) + 1, self.change_type)
                + self.payload)


@dataclass(frozen=True)
class Changes:
    sequence: int = field(repr=False)
    changes: tuple[Change, ...] = field(repr=False)

    def encode(self):
        if not 0 <= self.sequence <= 0xffff or len(self.changes) > 0xffff:
            raise ValueError("change envelope field out of range")
        return (struct.pack(">HH", len(self.changes), self.sequence)
                + b"".join(change.encode() for change in self.changes))

    def validate_operations(self, kind):
        """Check established operation sizes; unknown types remain opaque.

        Vector: 1 replace-all, 2 append, 3 pop-back, 4 erase-index, 5 clear,
        6 replace-index, 7 reset saved sequence. Map: 1 replace-all,
        3 insert/update, 4 erase-key, 5 clear, 6 reset saved sequence.
        Replacement/append/update values are not decoded or type-checked.
        """
        if kind == "vector":
            exact = {3: 0, 4: 2, 5: 0, 7: 0}
            minimum = {1: 2, 2: 2, 6: 4}
        elif kind == "map":
            exact = {4: 8, 5: 0, 6: 0}
            minimum = {1: 2, 3: 10}
        else:
            raise ValueError("unknown replicated collection kind")
        for change in self.changes:
            size = len(change.payload)
            opcode = change.change_type
            if opcode in exact and size != exact[opcode]:
                raise ValueError("invalid fixed-size change payload")
            if opcode in minimum and size < minimum[opcode]:
                raise ValueError("truncated structured change payload")


def read_changes(data, at=0, *, kind=None):
    """Return (Changes, next offset), preserving unknown operation payloads.

    Bounds are checked against the supplied buffer. Callers decoding a property
    within a component should pass its remaining bytes; callers with a known
    property boundary should also verify the returned offset reaches it.
    """
    if not 0 <= at <= len(data) or at + 4 > len(data):
        raise ValueError("missing change envelope header")
    count, sequence = struct.unpack_from(">HH", data, at)
    at += 4
    changes = []
    for _ in range(count):
        if at + 4 > len(data):
            raise ValueError("missing change length")
        length = struct.unpack_from(">I", data, at)[0]
        at += 4
        if length == 0:
            raise ValueError("change length excludes type byte")
        end = at + length
        if end > len(data):
            raise ValueError("truncated change record")
        changes.append(Change(data[at], bytes(data[at + 1:end])))
        at = end
    result = Changes(sequence, tuple(changes))
    if kind is not None:
        result.validate_operations(kind)
    return result, at
