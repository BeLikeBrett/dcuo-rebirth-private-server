"""Character creation login messages (group 36), from the client's serializers.

10360009 request (140c6b2f0): common base only.
1036000a CharacterCreateDataResponse (140c6b380): base, u8 +c4, text reference
    +c8 (1411ba3e0), then payload 140d591e0: u8, sixteen counted option
    collections (140d474c0 ... 140d57080) and a preset block (140d58ca0).
1036002b pre-validate name request (140d75200): base, string, BEu32, string.
1036002c pre-validate name response (140c6b110): base, string, signed, string.
10360007 create request (140c6ac50) and 10360008 create response (140c6b000:
    base, u8, character record 140d59350, text reference).

Collection element layouts and all gameplay meanings are not established
here; the collections are carried as opaque element bytes with a count.
"""
from dataclasses import dataclass, field
import re

import character as C
import kcodec
from struct import error as struct_error

CREATE_DATA_REQUEST = bytes.fromhex('10360009')
CREATE_DATA = bytes.fromhex('1036000a')
VALIDATE_NAME_REQUEST = bytes.fromhex('1036002b')
VALIDATE_NAME = bytes.fromhex('1036002c')
CREATE_REQUEST = bytes.fromhex('10360007')
CREATE = bytes.fromhex('10360008')
OPTION_COLLECTIONS = 16


def _base(u64_9c=0, raw_a4=b'', u32_c0=0):
    return b''.join(C._write(kind, value) for (_, kind), value in zip(C.BASE, (u64_9c, raw_a4, u32_c0)))


@dataclass(frozen=True)
class Preset(C.WireModel):
    """140d58ca0, offset-named."""
    u32_00: int = field(default=0, repr=False)
    i32_04: int = field(default=0, repr=False)
    words_08: tuple[int, ...] = field(default=(0,) * 8, repr=False)
    i32_28: int = field(default=0, repr=False)
    words_2c: tuple[int, int, int] = field(default=(0, 0, 0), repr=False)
    i32_38: int = field(default=0, repr=False)
    u32_3c: int = field(default=0, repr=False)
    i32_40: int = field(default=0, repr=False)
    u32_44: int = field(default=0, repr=False)
    u8_48: int = field(default=0, repr=False)
    i32_4c: int = field(default=0, repr=False)
    reference_50: C.AssetReference = field(default=C.AssetReference(), repr=False)
    u32_a4: int = field(default=0, repr=False)
    raw_a8: bytes = field(default=b'', repr=False)
    u8_c4: int = field(default=0, repr=False)
    raw_c8: bytes = field(default=b'', repr=False)
    references_e4: tuple[C.AssetReference, ...] = field(default=(C.AssetReference(),) * 5, repr=False)
    opaque_288: bytes = field(default=kcodec.unsigned(0), repr=False)   # counted collection 140d58880
    u8_2b0: int = field(default=0, repr=False)
    u32_2b4: int = field(default=0, repr=False)

    def encode(self):
        w = C._write
        return b''.join((
            w('I', self.u32_00), w('signed', self.i32_04), b''.join(w('I', v) for v in self.words_08),
            w('signed', self.i32_28), b''.join(w('I', v) for v in self.words_2c),
            w('signed', self.i32_38), w('I', self.u32_3c), w('signed', self.i32_40), w('I', self.u32_44),
            w('B', self.u8_48), w('signed', self.i32_4c), self.reference_50.encode(),
            w('I', self.u32_a4), w('string', self.raw_a8), w('B', self.u8_c4), w('string', self.raw_c8),
            b''.join(r.encode() for r in self.references_e4), self.opaque_288,
            w('B', self.u8_2b0), w('I', self.u32_2b4)))


def create_data(status, collections=None, preset=Preset(), u8_00=0, text=C.AssetReference()):
    """Each collection is (count, element bytes)."""
    collections = collections or ((0, b''),) * OPTION_COLLECTIONS
    if len(collections) != OPTION_COLLECTIONS:
        raise ValueError('creation data needs sixteen option collections')
    return (CREATE_DATA + _base() + C._write('B', status) + text.encode() + C._write('B', u8_00)
            + b''.join(kcodec.unsigned(count) + body for count, body in collections) + preset.encode())


def validate_name_response(name, result, text=b''):
    return (VALIDATE_NAME + _base() + C._write('string', name) + C._write('signed', result)
            + C._write('string', text))


def read_validate_name_request(data):
    if data[:4] != VALIDATE_NAME_REQUEST:
        raise ValueError('unexpected creation message header')
    reader = C._Reader(data, 4)
    for _, kind in C.BASE:
        reader.read(kind)
    name, word, other = reader.read('string'), reader.read('I'), reader.read('string')
    if reader.at != len(data):
        raise ValueError('trailing creation message bytes')
    return name, word, other


def create_response(status, record, text=C.AssetReference()):
    return CREATE + _base() + C._write('B', status) + record.encode() + text.encode()


@dataclass(frozen=True)
class CreateRequest:
    """140c6ac50, offset-named. The four vectors have the element forms of the
    selection appearance's ids/word triples/integer triples/bytes."""
    words_c4: tuple[int, ...] = field(repr=False)
    name: bytes = field(repr=False)
    u8_100: int = field(repr=False)
    u32s_104: tuple[int, ...] = field(repr=False)
    words_124: tuple[tuple[int, int, int], ...] = field(repr=False)
    integers_144: tuple[tuple[int, int, int], ...] = field(repr=False)
    bytes_164: tuple[int, ...] = field(repr=False)
    set_184: tuple[int, ...] = field(repr=False)
    set_1ac: tuple[int, ...] = field(repr=False)
    raw_1d4: bytes = field(repr=False)
    u8_1f0: int = field(repr=False)

    def encode(self):
        """Author the ordinary creation request with a local empty base."""
        if len(self.words_c4) != 8:
            raise ValueError('creation request needs eight option words')
        fields = ((self.name, 'string'), (self.u8_100, 'B'),
                  (self.u32s_104, C.V('I')), (self.words_124, C.V(C.T('I', 'I', 'I'))),
                  (self.integers_144, C.V(C.T('signed', 'signed', 'signed'))), (self.bytes_164, C.V('B')),
                  (self.set_184, C.V('I')), (self.set_1ac, C.V('I')),
                  (self.raw_1d4, 'string'), (self.u8_1f0, 'B'))
        return CREATE_REQUEST + _base() + b''.join(C._write('I', word) for word in self.words_c4) + b''.join(
            C._write(kind, value) for value, kind in fields)


def read_create_request(data):
    if data[:4] != CREATE_REQUEST:
        raise ValueError('unexpected creation message header')
    reader = C._Reader(data, 4)
    for _, kind in C.BASE:
        reader.read(kind)
    T, V = C.T, C.V
    value = CreateRequest(
        tuple(reader.read('I') for _ in range(8)), reader.read('string'), reader.read('B'),
        reader.read(V('I')), reader.read(V(T('I', 'I', 'I'))),
        reader.read(V(T('signed', 'signed', 'signed'))), reader.read(V('B')),
        reader.read(V('I')), reader.read(V('I')), reader.read('string'), reader.read('B'))
    if reader.at != len(data):
        raise ValueError('trailing creation message bytes')
    return value


DELETE_REQUEST = bytes.fromhex('10360013')
DELETE = bytes.fromhex('10360014')


@dataclass(frozen=True)
class DeleteRequest:
    """140c6b740. +c8/+cc/+d0/name have the encodings of a play request's
    +c4/+c8/+cc/name (world-like id, character id, unknown, name)."""
    u32_c4: int = field(repr=False)
    u32_c8: int = field(repr=False)
    u32_cc: int = field(repr=False)
    u32_d0: int = field(repr=False)
    name: bytes = field(repr=False)


def read_delete_request(data):
    if data[:4] != DELETE_REQUEST:
        raise ValueError('unexpected creation message header')
    reader = C._Reader(data, 4)
    for _, kind in C.BASE:
        reader.read(kind)
    value = DeleteRequest(reader.read('I'), reader.read('unsigned'), reader.read('I'),
                          reader.read('unsigned'), reader.read('string'))
    if reader.at != len(data):
        raise ValueError('trailing creation message bytes')
    return value


def delete_response(status, request, text=C.AssetReference(), raw_128=b''):
    """140c6b940: base, u8, the request's three ids, text reference, string."""
    w = C._write
    return (DELETE + _base() + w('B', status) + w('unsigned', request.u32_c8) + w('I', request.u32_cc)
            + w('unsigned', request.u32_d0) + text.encode() + w('string', raw_128))


def harvest_create_data(messages_in_order):
    """The creation option tables as the live login server sent them: content
    (powers, weapons, body pieces, presets), carried whole until decoded."""
    return next((m for direction, m in messages_in_order
                 if direction == 'S>C' and m[:4] == CREATE_DATA), None)


NO_PURCHASE = 0xffffffff


@dataclass(frozen=True)
class PowerOption:
    """One entry of the first option collection (140d474c0), keyed by power id.

    Live table, 2026-10-09: fifteen powers. u32_150 is 0xffffffff for the six
    powers every account has and a different seven-digit number for each of
    the other nine (inference: the store item that unlocks it)."""
    power_id: int
    raws_14: tuple[bytes, bytes, bytes, bytes] = field(repr=False)
    u32_84: int = field(repr=False)
    name: C.AssetReference = field(repr=False)
    description: C.AssetReference = field(repr=False)
    raw_130: bytes = field(repr=False)
    u32_14c: int = field(repr=False)
    u32_150: int = field(repr=False)

    def encode(self):
        return (C._write('I', self.power_id) + b''.join(C._write('string', v) for v in self.raws_14)
                + C._write('I', self.u32_84) + self.name.encode() + self.description.encode()
                + C._write('string', self.raw_130) + C._write('I', self.u32_14c) + C._write('I', self.u32_150))

    def encode(self):
        w = C._write
        return (w('I', self.power_id) + b''.join(w('string', s) for s in self.raws_14) + w('I', self.u32_84)
                + self.name.encode() + self.description.encode() + w('string', self.raw_130)
                + w('I', self.u32_14c) + w('I', self.u32_150))


def add_power(data, option):
    """Creation data with one more power row (a custom power set in the creator's list).

    raws_14 = (preview animation, hero preview FX, react animation, select FX), u32_84 the
    sort order, raw_130 the villain preview FX, u32_150 the unlock item (0xffffffff: none).
    FX/animation names are `PACKAGE.OBJECT` references the client loads by name."""
    start, powers, end = _powers_span(data)
    if any(p.power_id == option.power_id for p in powers):
        raise ValueError('power id already in the creation data')
    rows = list(powers) + [option]
    return data[:start] + kcodec.unsigned(len(rows)) + b''.join(p.encode() for p in rows) + data[end:]


def _powers_span(data):
    """(start of the power collection, powers, end) inside a 1036000a message."""
    if data[:4] != CREATE_DATA:
        raise ValueError('unexpected creation message header')
    reader = C._Reader(data, 4)
    for _, kind in C.BASE:
        reader.read(kind)
    reader.read('B'), reader.read(C.AssetReference), reader.read('B')
    start = reader.at
    powers = []
    for _ in range(reader.read('unsigned')):
        powers.append(PowerOption(
            reader.read('I'), tuple(reader.read('string') for _ in range(4)), reader.read('I'),
            reader.read(C.AssetReference), reader.read(C.AssetReference), reader.read('string'),
            reader.read('I'), reader.read('I')))
    return start, tuple(powers), reader.at


def read_powers(data):
    return _powers_span(data)[1]


def with_powers(data, powers):
    start, _, end = _powers_span(data)
    return data[:start] + kcodec.unsigned(len(powers)) + b''.join(p.encode() for p in powers) + data[end:]


def unlock_powers(data):
    """Every power selectable: no entry names a purchase."""
    from dataclasses import replace
    return with_powers(data, tuple(replace(p, u32_150=NO_PURCHASE) for p in read_powers(data)))


# --- decoded option tables ---------------------------------------------------
_A = C.AssetReference
_POWER = ('I', 'string', 'string', 'string', 'string', 'I', _A, _A, 'string', 'I', 'I')
_MOVEMENT = ('I', 'string', 'string', 'string', 'string', 'I', _A, _A, 'I')
_BODY = ('I', 'I', 'I', 'string', 'B', 'I', 'I', 'string', 'string', 'string', 'string', 'I', _A, _A, 'B', 'I')
_FACTION = ('I', 'string', 'string', 'string', 'string', 'I', _A, _A)
_MENTOR = ('I', 'string', 'string', 'string', 'string', 'I', _A, _A, 'I', 'I')
_PERSONALITY = ('I', 'string', 'string', 'string', 'string', 'I', _A, _A, 'signed', 'B', 'string')
_WEAPON = ('I', 'I', 'signed', 'string', 'string', 'string', 'string', 'I', _A, _A, 'string', 'I', 'I')


def _rows(reader, fields):
    return [[reader.read(kind) for kind in fields] for _ in range(reader.read('unsigned'))]


@dataclass(frozen=True)
class Style:
    """One creation style (collection 6, 140d4dba0): the slot it fills, its
    name, and a mesh per body family (0xffffffff = any body)."""
    style_id: int
    slot: int
    name: bytes
    assets: dict = field(repr=False)


class Tables:
    """What a create request's ids refer to, decoded from a recorded 1036000a.

    Collections 1-6 are read in order from their serializers (140d474c0,
    140d488d0, 140d49ce0, 140d4b2b0, 140d4c560, 140d4dba0). Collections 7-9
    (presets) are not decoded; personalities (140d53610) and weapons
    (140d54dd0) are located as the first place after the styles where both
    tables parse completely back to back. gates lists the byte offsets of the
    per-option purchase fields (0xffffffff = none) of powers, movement modes
    and weapons.
    """

    def __init__(self, data, reader=C._Reader):
        start, _, _ = _powers_span(data)
        reader, self.gates, make = reader(data, start), [], reader

        def gated(fields):
            rows = []
            for _ in range(reader.read('unsigned')):
                rows.append([reader.read(kind) for kind in fields])
                self.gates.append(reader.at - 4)
            return rows
        self.powers = {r[0]: r[6].raw_08 for r in gated(_POWER)}
        self.movement = {r[0]: r[6].raw_08 for r in gated(_MOVEMENT)}
        # body id -> (animation tree, gender byte, family id or itself,
        #             upper and lower base-body style ids, BEu32 float bits at +8)
        self.bodies = {r[0]: (r[3], r[4], r[0] if r[15] == NO_PURCHASE else r[15], r[5], r[6], r[2])
                       for r in _rows(reader, _BODY)}
        self.factions = {r[0]: r[6].raw_08 for r in _rows(reader, _FACTION)}
        # mentor id -> (name, origin id, faction id)
        self.mentors = {r[0]: (r[6].raw_08, r[8], r[9]) for r in _rows(reader, _MENTOR)}
        self.styles = {}
        for _ in range(reader.read('unsigned')):
            style_id, entry = reader.read('I'), reader.read(C.AppearanceEntry)
            reader.read('I'), reader.read('B'), [reader.read('signed') for _ in range(3)]
            reader.read('string'), reader.read(_A), reader.read('B'), reader.read('I')
            name = reader.read(_A).raw_08
            reader.read('B')
            assets = dict(reader.read(C.T('I', 'string')) for _ in range(reader.read('unsigned')))
            reader.read('B')
            self.styles[style_id] = Style(style_id, entry.i32_40, name, assets)
        for at in range(reader.at, len(data)):
            try:
                probe = make(data, at)
                personalities = _rows(probe, _PERSONALITY)
                weapons_at = probe.at
                weapons = []
                gates = []
                for _ in range(probe.read('unsigned')):
                    weapons.append([probe.read(kind) for kind in _WEAPON])
                    gates.append(probe.at - 4)
            except (ValueError, struct_error):
                continue
            names = [r[6].raw_08 for r in personalities] + [r[8].raw_08 for r in weapons]
            if (3 <= len(personalities) <= 64 and 3 <= len(weapons) <= 64
                    and all(n and len(n) <= 40 and all(32 <= c < 127 for c in n) for n in names)):
                break
        else:
            raise ValueError('personality and weapon tables not found')
        self.personalities = {r[0]: r[6].raw_08 for r in personalities}
        # weapon id -> (name, default weapon style id, idle animation)
        self.weapons = {r[0]: (r[8].raw_08, r[1], r[10]) for r in weapons}
        self.gates += gates

    def asset(self, style_id, body_id):
        style = self.styles.get(style_id)
        if style is None:
            return None
        family = self.bodies.get(body_id, (None, None, None))[2]
        return style.assets.get(family, style.assets.get(NO_PURCHASE))


def unlock(data):
    """Every power, movement mode and weapon selectable: clear each option's
    purchase field. Field widths are fixed, so the bytes are patched in place."""
    out = bytearray(data)
    for at in Tables(data).gates:
        out[at:at + 4] = b'\xff\xff\xff\xff'
    return bytes(out)



_MARKUP = re.compile(rb'<br>|</?i>')


class _StringSpans(C._Reader):
    """A reader that remembers where each string it read sits: (prefix, end)."""
    def __init__(self, data, at):
        super().__init__(data, at)
        self.spans = []

    def read(self, kind):
        if kind == 'string':
            prefix = self.at
            value = super().read(kind)
            self.spans.append((prefix, self.at))
            return value
        return super().read(kind)


def plain_text(data):
    """The old creator's text boxes are not HTML: they print the option
    descriptions' <br>, <i> and </i> literally. Rewrite the strings of the
    decoded tables that hold them (<br> becomes a line break, the italics
    markers go), re-encoding each length prefix. String positions come from
    parsing the tables (the first reader, and the probe that found the
    personality and weapon tables), and for the undecoded presets from the
    asset-text framing; anything else raises."""
    readers = []

    def reader(*args):
        readers.append(_StringSpans(*args))
        return readers[-1]
    Tables(data, reader)
    spans = set(readers[0].spans + readers[-1].spans)
    # The "Inspired By" presets (collections 7-9) are not decoded; their
    # descriptions are asset texts: 00 00 00 12, length, text, then a NUL.
    for match in _MARKUP.finditer(data):
        if any(prefix < match.start() < end for prefix, end in spans):
            continue
        head = data.rfind(b'\x00\x00\x00\x12', max(0, match.start() - 0x1000), match.start())
        if head < 0:
            raise ValueError('markup outside a recognisable string')
        size, body = kcodec.read_unsigned(data, head + 4)
        end = body + size
        if not (match.end() <= end < len(data) and data[end] == 0
                and all(c >= 32 or c in (9, 10, 13) for c in data[body:end])):
            raise ValueError('markup outside a recognisable string')
        spans.add((head + 4, end))
    out, last = [], 0
    for prefix, end in sorted(spans):
        _, body = kcodec.read_unsigned(data, prefix)
        if not _MARKUP.search(data, body, end):
            continue
        text = _MARKUP.sub(lambda m: b'\n' if m.group() == b'<br>' else b'', data[body:end])
        out += [data[last:prefix], kcodec.unsigned(len(text)), text]
        last = end
    out.append(data[last:])
    return b''.join(out)

@dataclass(frozen=True)
class Choices:
    """A create request resolved against the tables. Each of the request's
    eight ids is recognised by the table it belongs to, not by its position."""
    faction: int = 0
    body: int = 0
    mentor: int = 0
    origin: int = 0
    power: int = 0
    weapon: int = 0
    weapon_style: int = 0
    movement: int = 0
    personality: int = 0
    height_bits: int = 0

    FIELDS = ('faction', 'body', 'mentor', 'origin', 'power', 'weapon', 'weapon_style',
              'movement', 'personality', 'height_bits')


def resolve(tables, request):
    """(Choices, CharacterRecord fields) for a CreateRequest.

    The fields reproduce the record the live server returned for the same
    request (2026-10-09 recordings) except for ids it assigns itself: +1e0 the
    body's float bits, +30c the weapon's idle animation, +348 the power id,
    +360 = -1, flags +344/+345 = 0 until the character has been played (the
    client then offers its boost / skip-tutorial dialog).

    Observed request layout (retail client, 2026-10-09): words_c4 is preset
    (0xffffffff for none), body, faction, personality, mentor, power, the
    weapon's default style, movement; u32s_104 is one style id per slot;
    words_124 an eight-colour RGB palette; integers_144 three palette indices
    per slot; bytes_164 one flag per slot. Each id is recognised by the table
    that holds it rather than by position. labels are the five
    selection-screen texts in record order (team, power, weapon, movement,
    mentor). Raises ValueError for ids the tables lack."""
    weapon_of_style = {row[1]: weapon for weapon, row in tables.weapons.items()}
    found = {}
    for value in request.words_c4:
        for name in ('factions', 'bodies', 'mentors', 'powers', 'movement', 'personalities'):
            if value in getattr(tables, name):
                found[name] = value
        if value in weapon_of_style:
            found['weapons'] = weapon_of_style[value]
    missing = {'factions', 'bodies', 'mentors', 'powers', 'weapons', 'movement'} - set(found)
    if missing:
        raise ValueError('create request lacks a known ' + ', '.join(sorted(missing)))
    tree, _, _, upper, lower, height = tables.bodies[found['bodies']]
    mentor, origin, _ = tables.mentors[found['mentors']]
    weapon, weapon_style, idle = tables.weapons[found['weapons']]
    choices = Choices(found['factions'], found['bodies'], found['mentors'], origin, found['powers'],
                      found['weapons'], weapon_style, found['movement'],
                      found.get('personalities', 0), height)
    labels = (tables.factions[choices.faction], tables.powers[choices.power], weapon,
              tables.movement[choices.movement], mentor)
    by_slot = {}
    for style_id in (upper, lower) + tuple(request.u32s_104):
        style = tables.styles.get(style_id)
        asset = tables.asset(style_id, choices.body)
        if style is not None and asset and 0 <= style.slot < 20:
            by_slot[style.slot] = (style_id, asset)
    entries = []
    for slot in range(20):
        if slot in by_slot:
            entries.append(C.AppearanceEntry(
                u32_00=by_slot[slot][0], i32_40=slot, raw_44=by_slot[slot][1],
                bytes_60=(0, 0, int(slot == 19), 1)))
        else:
            entries.append(C.AppearanceEntry(
                u32_00=0xffffffff, i32_40=-1, raw_44=b'', bytes_60=(0, 0, 0, 1)))
    # Palette, per-slot palette indices and flags sit beside the entries in
    # the request's own element forms.
    appearance = C.Appearance(
        entries_00=tuple(entries), words_20=tuple(request.words_124),
        integers_40=tuple(request.integers_144), bytes_60=tuple(request.bytes_164),
        bytes_80=(0,) * 20, integers_a0=(0,) * 20, strings_c0=((0xffffffff, b''),) * 3)
    fields = dict(references=tuple(C.AssetReference(raw_08=label) for label in labels),
                  u8_1cd=1, raw_1e4=tree, u32_1e0=height, raw_30c=idle, u32_348=choices.power,
                  i32_360=-1, appearance=appearance)
    return choices, fields


def unchanged(data):
    return data


def read_base(message):
    """The three common header fields of any login-family message."""
    reader = C._Reader(message, 4)
    return tuple(reader.read(kind) for _, kind in C.BASE)


def with_base(message, u64_9c, raw_a4, u32_c0):
    """Replace a message's common header fields."""
    reader = C._Reader(message, 4)
    for _, kind in C.BASE:
        reader.read(kind)
    return message[:4] + _base(u64_9c, raw_a4, u32_c0) + message[reader.at:]
