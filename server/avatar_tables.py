"""Authored fixed-size tables a retail client needs before it can finish spawning.

Live bisection (2026-10-09) left exactly two avatar components that cannot
stay at zero properties besides the authored identity/physics/vitals:

- Interface 24 / property 7 (constructor 14109a6f0): a replicated vector of
  runtime type 29 records. Every recorded bootstrap has 80. Factory 1411f9770
  case 0x1d gives the record's defaults: 52 value bytes, zero except eight
  0xff bytes at value offset 0x24.
- Interface 32 (constructor 14109c130) / property 2, a compact signed index,
  and property 4, an object read by 1411fb4c0: array of u32 lists (1412003f0 /
  140b89470), array of records (1412006d0), u32 set (140b90e50), string.
  Recorded objects hold ten lists; lists 3, 5, 7 and 9 have 28 entries with
  0xffffffff for an empty entry, and property 2 named one of those four.

Gameplay meanings of the records, lists and index are not established.
Nothing here is copied from a recording.
"""
import struct

import kcodec
import character as W
import loadout_component as L
from property_variant import Change, Changes

TABLE_INTERFACE, TABLE_PROPERTY, TABLE_RECORD_TYPE, TABLE_RECORDS = 24, 7, 29, 80
DEFAULT_RECORD = bytes(0x24) + b'\xff' * 8 + bytes(8)

LISTS_INTERFACE, LISTS_INDEX_PROPERTY, LISTS_OBJECT_PROPERTY = 32, 2, 4
LIST_COUNT, SLOT_LISTS, SLOTS, EMPTY_SLOT = 10, (3, 5, 7, 9), 28, 0xffffffff


def table_component(records=TABLE_RECORDS):
    """Interface 24 holding only a vector of constructor-default records."""
    if type(records) is not int or not 0 <= records <= 0xffff:
        raise ValueError('table record count out of range')
    body = struct.pack('>H', records) + (
        struct.pack('>H', TABLE_RECORD_TYPE) + DEFAULT_RECORD) * records
    return bytes((1, TABLE_PROPERTY)) + Changes(0, (Change(1, body),)).encode()


TRAY_LIST = 5


def lists_component(tray=(), known=()):
    """Interface 32 as a new live character has it (2026-10-09 recording of a
    skip-tutorial character): property 2 = 5 selects list 5, a 28-entry tray
    of ability ids (0xffffffff = empty); list 4 holds the ids the character
    knows; list 3 is a second 28-entry tray; lists 0-2 are empty.

    tray maps slot position -> ability id."""
    tray = dict(tray)
    if any(type(k) is not int or not 0 <= k < SLOTS or type(v) is not int or not 0 <= v < EMPTY_SLOT
           for k, v in tray.items()) or len(known) > 0x1000:
        raise ValueError('invalid ability tray')
    slots = tuple(tray.get(position, EMPTY_SLOT) for position in range(SLOTS))
    # The level30 Loadouts UI also visits later role/tray indexes. Omitting
    # indexes6..9 is safe only for the starter HUD, not the full editor.
    lists = ((), (), (), (EMPTY_SLOT,) * SLOTS, tuple(known), slots,
             (), (EMPTY_SLOT,) * SLOTS, (), (EMPTY_SLOT,) * SLOTS)
    body = b''.join(kcodec.unsigned(len(l)) + struct.pack('>%dI' % len(l), *l) for l in lists)
    # The set names available list indexes, not content-definition ids.
    # Fresh character: known list4 and active tray5. An empty set suppresses
    # outbound casts even when the tray, item records and power pool exist.
    records=tuple(L.ListRecord(18076,W.AssetReference(raw_08=b'Damage'),
                  (1,int(index==5),0),EMPTY_SLOT) if index in (4,5)
                  else L.ListRecord(EMPTY_SLOT,W.AssetReference(i32_04=22), (0,0,0),EMPTY_SLOT)
                  for index in range(len(lists)))
    obj = (kcodec.unsigned(len(lists)) + body + W._write(W.V(L.ListRecord),records)
           + kcodec.unsigned(2) + struct.pack('>II', 4, TRAY_LIST)
           + kcodec.unsigned(0))
    return (bytes((2, LISTS_INDEX_PROPERTY)) + kcodec.signed(TRAY_LIST)
            + bytes((LISTS_OBJECT_PROPERTY,)) + obj)


def bootstrap_components(tray=(), known=(), attributes=None):
    """attributes: a harvested interface 24 / property 7 value (the vector
    envelope of a new live character) used instead of all-default records;
    with defaults the character has no power pool and cannot use abilities."""
    table = bytes((1, TABLE_PROPERTY)) + attributes if attributes else table_component()
    return {TABLE_INTERFACE: table, LISTS_INTERFACE: lists_component(tray, known)}
