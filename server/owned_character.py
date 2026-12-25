"""Generated character selection, join and avatar bootstrap from the local player DB.

Enable DCUO_OWNED_CHARACTER=1 together with DCUO_PLAYER_DB. Launch-verified
2026-10-09: the retail client selects, spawns, walks and restarts as this
character. This module never imports a captured player record.
"""
from dataclasses import replace
import functools
import json
import os
import struct

import character
import messages
import kcodec
import as_stream
import avatar_components
import components
import facing
import join
import avatar_vitals
import avatar_tables
import cast_components
import paths
import creation
import player_state

# Retail factory-recognized avatar interfaces; zero-property payloads leave
# constructor defaults. These are schema IDs, not harvested personal state.
INTERFACES = (2, 5, 8, 9, 10, 11, 15, 22, 23, 24, 25, 26, 28, 31, 32,
              37, 39, 40, 41, 42, 44, 46, 47, 48, 52, 54, 60, 62, 63,
              64, 66, 67, 68, 71, 72, 73, 76, 79, 80)

# Captured content definitions and ordinary zoning/clock acknowledgements.
# All other player/account/guild/quest/combat pushes are excluded from the
# generated avatar prototype until their local handlers own the state.
CONTENT_REPLIES = frozenset(bytes.fromhex(header) for header in (
    '100e0003', '100e01f5', '100e0105', '100e0102', '100e00ea',
    '100e010d', '100e00ec', '100e00ee', '100e010b',
    '100e0081', '100e0082', '100e0086', '100e002a', '100e00fa',
    '10630001',      # static data: ability/item definitions requested by id
    '100e01d3',      # region initial door states (zone content; door updates need it)
    '100e0172', '100e0125'))   # emote list, canned chat list (game content)

# Interface 2 values without which the avatar has no body height and cannot
# move (live test). Properties 6, 7, 8, 10, 18 and 15 are identical in every
# bootstrap of both recordings (two different characters); 5 and 9 differ per
# body (see BODIES). Their individual meanings are not established.
PHYSICS_TUNING = {6: 16.875, 7: 7.5, 8: 3.0, 10: 1.0}
PHYSICS_MODE, PHYSICS_LIMIT = 9, 200.0
STARTER_POWER = player_state.DEFAULT_POWER
SKIN_SLOT = 19

# The two body builds for which a recording shows a consistent set of public
# content references: animation tree, base-body pieces (slot -> definition id,
# asset path) and the two per-body interface 2 values. Upper/lower/hair ids
# are shared by both builds. 'medium' physics values are authored picks next
# to the recorded 2.0425/0.68; 'large' uses the recorded 2.0475/0.76.
BODIES = {
    'medium': {
        'tree': b'DCANIMTREE.ANIMTREEDEF_PLAYERSTRIKERMEDIUM', 'physics': {5: 2.04, 9: 0.7},
        'assets': {1: (22467, b'DUPPERBODYBASEMALESTR.UPPERBODYBASEMALESTR'),
                   2: (22468, b'DLOWERBODYBASEMALESTR.LOWERBODYBASEMALESTR'),
                   3: (0xa28a, b'DHAIRNORMALMALSTR04.HAIRNORMALMALSTR04'),
                   19: (151359, b'DSKINNORMALSTRIKER.SKINNORMALSTRIKER')}},
    'large': {
        'tree': b'DCANIMTREE.ANIMTREEDEF_PLAYERACROBATLARGE', 'physics': {5: 2.0475, 9: 0.76},
        'assets': {1: (22467, b'DUPPERBODYBASEMALEACR.UPPERBODYBASEMALEACR'),
                   2: (22468, b'DLOWERBODYBASEMALEACR.LOWERBODYBASEMALEACR'),
                   3: (0xa28a, b'DHAIRNORMALMALACR04.HAIRNORMALMALACR04'),
                   19: (0x54ced0, b'DSkin02WhiteAcr.Skin02WhiteAcr')}},
}


def body_of(record):
    return next((b for b in BODIES.values() if b['tree'] == record.raw_1e4), BODIES['medium'])


def starter_appearance(body='medium'):
    """Twenty selection entries; filled ones follow the form every recorded
    visible entry has: +40 repeats the slot, flag bytes 0,1,0,1 (skin 0,1,1,1).
    A body authored with +40 = -1 and flags 0,0,0,1 was not drawn (live test)."""
    assets, entries = BODIES[body]['assets'], []
    for slot in range(20):
        if slot in assets:
            style, asset = assets[slot]
            entries.append(character.AppearanceEntry(
                u32_00=style, i32_40=slot, raw_44=asset,
                bytes_60=(0, 1, int(slot == SKIN_SLOT), 1), i32_68=-1))
        else:
            entries.append(character.AppearanceEntry(
                u32_00=0xffffffff, i32_40=-1, raw_44=b'', bytes_60=(0, 0, 0, 1), i32_68=-1))
    return character.Appearance(entries_00=tuple(entries))


def entity_key(record):
    """Server-assigned avatar key. JoinResponse (twice), Zone +130 and the AS
    bootstrap must all carry the same value. Recorded keys all have 0x000d in
    the top of their high word; a live test showed that form is not required."""
    return (record.u32_00 << 32) | record.u32_04


def join_response(record, location):
    # Observed public player proxy type/flags; semantics are still under
    # native consumer investigation. These constants contain no player IDs.
    proxy = join.Proxy(i32_08=2, words_10=location.bits, words_20=location.direction,
                       words_30=(0,) + (0xbf800000,) * 6, i32_4c=2,
                       i32_54=9).with_entity_key(entity_key(record))
    return join.JoinResponse(proxy=proxy, u32_250=record.u32_00).with_value_100(entity_key(record)).encode()


_ATTRIBUTES = []


def starter_attributes():
    """A new live character's attribute table, harvested once into captures/
    (DCUO_STARTER_ATTRIBUTES overrides the path); None when absent."""
    if not _ATTRIBUTES:
        path = os.environ.get('DCUO_STARTER_ATTRIBUTES', paths.data('captures/dumps/starter-attributes.bin'))
        data = None
        if os.path.exists(path):
            with open(path, 'rb') as source:
                data = source.read()
        _ATTRIBUTES.append(data)
    return _ATTRIBUTES[0]


SIDES = {0x91a: 0x65c2, 0x91b: 0x65c3}      # creation choice -> faction: Heroes, Villains


@functools.lru_cache(maxsize=None)
def everybodys_parts():
    """{interface: component} that is the same for every player (data/avatar-parts.json)."""
    with open(paths.data('data/avatar-parts.json')) as handle:
        return {int(i): bytes.fromhex(part) for i, part in json.load(handle).items()}


def palette_replacement(palette):
    """Interface 5 property 58: map of index -> runtime type 14 (three BEu32),
    equal to the selection record's palette in a recorded character."""
    from property_variant import Change, Changes
    body = struct.pack('>H', len(palette)) + b''.join(
        struct.pack('>QH3I', index, 14, *colour) for index, colour in enumerate(palette))
    return avatar_components.OpaqueChanges('map', Changes(0, (Change(1, body),)))


def avatar(record, location, vitals, choices=None, tray=(), recorded=None, learned=(), power=None, experience=None, supercharge=(0,10000), points=(0,0)):
    tuning = {**PHYSICS_TUNING, **body_of(record)['physics']}
    ids = {}
    if choices:
        if choices['height_bits']:
            tuning[5] = struct.unpack('>f', struct.pack('>I', choices['height_bits']))[0]
        # Interface 5 fixed words that equal creation-table ids in both
        # recordings: 8 faction, 11 and 18 movement, 12 body, 13/14/21 weapon,
        # 19 mentor origin, 22 the weapon's default style, 23 power.
        ids = {8: choices['faction'], 11: choices['movement'], 12: choices['body'],
               13: choices['weapon'], 14: choices['weapon'], 18: choices['movement'],
               19: choices['origin'], 21: choices['weapon'], 22: choices['weapon_style'],
               23: __import__('hope_power').client_power(choices['power'])}
    physics = components.Component(2, tuple(
        [components.Property(index, components.U32(struct.unpack('>I', struct.pack('>f', value))[0]))
         for index, value in sorted(tuning.items())]
        + [components.Property(13, components.ThreeU16(facing.to_half(location.direction))),
           components.Property(15, components.U8(PHYSICS_MODE)),
           components.Property(18, components.U32(struct.unpack('>I', struct.pack('>f', PHYSICS_LIMIT))[0])),
           components.Property(22, components.ThreeU32(location.bits))])).encode()
    palette, indices = record.appearance.words_20, record.appearance.integers_40

    def colours(slot, entry):
        # In the world each piece carries the palette colours its three
        # indices select (14 of 15 pieces of a recorded character agree).
        if slot < len(indices) and all(0 <= i < len(palette) for i in indices[slot]):
            return tuple(palette[i] for i in indices[slot])
        return (entry.words_10, entry.words_20, entry.words_30)
    appearance = tuple((slot, avatar_components.AppearanceValue(
        entry.u32_00, colours(slot, entry), slot,
        entry.raw_44, (0, 1, int(slot == SKIN_SLOT), 1), entry.u32_64, -1))
        for slot, entry in enumerate(record.appearance.entries_00) if entry.raw_44)
    identity = avatar_components.AvatarComponent(5, tuple(
        components.Property(index, components.U32(value)) for index, value in sorted(ids.items())) + (
        components.Property(34, components.RawString(body_of(record)['tree'])),
        components.Property(37, components.RawString(b'DCANIMTREE.ANIMTREE_COMBAT')),
        components.Property(40, components.RawString(record.name)),
        components.Property(56, avatar_components.appearance_replacement(appearance)),
    ) + ((components.Property(58, palette_replacement(palette)),) if palette else ())).encode()
    # What every player has, and which side they are on: without 39 the game treats you as neither hero nor
    # villain, and mission objects (condition IsCurrentlyHero) can't be used.
    payloads = {**everybodys_parts(), 2: physics, 5: identity}
    if choices and choices['faction'] in SIDES:
        payloads[39] = b'\x01\x00' + struct.pack('>I', SIDES[choices['faction']])
    known = tuple(dict.fromkeys((*STARTER_KNOWN, *learned)))
    payloads[9] = cast_components.known_component((*known, *dict(tray).values()))
    # Bounded live investigation: no captured item values are used here.
    # Empty records establish framing only, not owned equipment semantics.
    if os.environ.get('DCUO_CAST_ITEMS_PROBE') == '1':
        import cast_items
        payloads[22] = cast_items.component((cast_items.StarterItem(),) * 2)
    payloads.update(avatar_vitals.bootstrap_components(record.level, vitals.current, vitals.maximum))
    payloads.update(avatar_tables.bootstrap_components(tray, known, starter_attributes()))
    if len(record.references)>1 and record.references[1].raw_08==b'Rage':
        payloads[28]=rage_content.trait_component(record.level,learned,points)
    if experience is not None:
        import avatar_experience
        xp_fields = avatar_experience.component(experience)
        table = payloads[avatar_experience.INTERFACE]
        payloads[avatar_experience.INTERFACE] = bytes((table[0] + xp_fields[0],)) + table[1:] + xp_fields[1:]
    power_current = STARTER_POWER if power is None else power.current
    power_maximum = STARTER_POWER if power is None else power.maximum
    # Interface 8 as a new live character has it: 0 = 1, 2 = 10000, health in
    # 3/4 and the power pool in 5/6 (698 of 698). Without 5/6 the tray is
    # greyed out and no ability request is sent.
    import progression
    sc=progression.supercharge_component(*supercharge)
    pool=avatar_components.AvatarComponent(8, (
        components.Property(0, components.I32(1)),
        components.Property(3, avatar_components.FixedU64(vitals.current)),
        components.Property(4, avatar_components.FixedU64(vitals.maximum)),
        components.Property(5, avatar_components.FixedU64(power_current)),
        components.Property(6, avatar_components.FixedU64(power_maximum)))).encode()
    payloads[8]=bytes((pool[0]+sc[0],))+pool[1:]+sc[1:]
    keep = os.environ.get('DCUO_AVATAR_KEEP')   # diagnostic: recorded interfaces to pass through
    if keep and recorded is not None:
        source = dict(as_stream.decode(recorded).components)
        payloads.update((int(i), source[int(i)]) for i in keep.split(',') if i and int(i) in source)
        # Temporary, explicit diagnostic retention only. Decode known schemas
        # before selecting fields; never slice guessed personal byte offsets.
        fields = os.environ.get('DCUO_AVATAR_KEEP_FIELDS')
        if fields:
            for selection in fields.split(';'):
                interface, indices = selection.split(':', 1)
                interface = int(interface)
                if interface not in payloads or interface not in {int(i) for i in keep.split(',') if i}:
                    raise ValueError('cast field investigation requires explicit interface retention')
                selected = [int(index) for index in indices.split(',') if index]
                if interface == 32:
                    import loadout_component
                    payloads[interface] = loadout_component.subset(source[interface], selected)
                else:
                    payloads[interface] = cast_components.subset(interface, source[interface], selected)
    return as_stream.ASEntityRelevant(0, entity_key(record),
        tuple((interface, payloads.get(interface, b'\x00')) for interface in INTERFACES), 0).encode()


def suggest_name(taken):
    import random
    syllables = ('ka', 'zor', 'el', 'vex', 'tor', 'mi', 'ra', 'dax', 'no', 'vi', 'thal', 'ix', 'or', 'an', 'qu', 'ro')
    while True:
        name = ''.join(random.choice(syllables) for _ in range(3)).capitalize().encode()
        if name.lower() not in taken and player_state.valid_name(name):
            return name


class Selection:
    """Login-side character selection, deletion and creation from the local DB."""

    def __init__(self, store, log=lambda text: None, creation_data=None, play_redirect=()):
        self.store, self.log, self.creation_data = store, log, creation_data
        self.tables = creation.Tables(creation_data) if creation_data else None
        self.play_redirect = play_redirect   # recorded play response; the server re-addresses it

    def character_list(self):
        self.store.character()   # an empty database gets its first character
        return character.CharacterList(
            i32_c4=1, slot_limit=max(player_state.ADVERTISED_SLOTS, len(self.store.characters()) + 1),
            characters=tuple(record for _, record in self.store.characters())).encode()

    def on_reply(self, conn, reply):
        if reply[:4] == messages.WORLD_LIST_RESPONSE:
            count, at = kcodec.read_unsigned(reply, 4)
            world = messages.read_world(reply, at)[0] if count else messages.World()
            record = self.store.character(world.entry_id)
            return messages.world_list((replace(world, entry_id=record.u32_00, name='Local'),))
        if reply[:4] == character.LIST:
            return self.character_list()
        return reply

    def handlers(self):
        return {character.PLAY: self.on_play,
                creation.DELETE_REQUEST: self.on_delete,
                creation.CREATE_DATA_REQUEST: self.on_create_data,
                creation.VALIDATE_NAME_REQUEST: self.on_validate_name,
                creation.CREATE_REQUEST: self.on_create}

    def _find(self, world, identifier, extra, name):
        return next((slot for slot, record in self.store.characters()
                     if (record.u32_00, record.u32_04, record.u32_08, record.name)
                     == (world, identifier, extra, name)), None)

    def on_play(self, conn, request, bucket):
        try:
            play = character.read_character_play_request(request)
            slot = self._find(play.u32_c4, play.u32_c8, play.u32_cc, play.name)
            if slot is None:
                return []
            self.store.select(slot)
            try:
                self.store.sync_progression()       # characters from before the numbers were known
            except ValueError as error:
                self.log(f'    level numbers left alone: {error}')
            # Last field: -1 on every ordinary Play and on a new character's
            # "just play"; 0 when "Skip Tutorial?" was chosen (live recordings).
            if self.store.mark_played(slot, tutorial=play.i32_ec != 0):
                self.log('    first play of a new character: '
                         + ('tutorial requested' if play.i32_ec != 0 else 'tutorial skipped'))
        except ValueError:
            return []
        if bucket is None:      # a new character's play has no recorded queue step
            return list(self.play_redirect)
        return None  # valid selection: use the existing local game redirect

    def on_delete(self, conn, request, bucket):
        try:
            wanted = creation.read_delete_request(request)
            slot = self._find(wanted.u32_c8, wanted.u32_cc, wanted.u32_d0, wanted.name)
            if slot is None:
                return []
            self.store.delete(slot)
        except ValueError:
            return []
        self.log('    deleted a local character')
        return [creation.delete_response(DELETE_OK, wanted), self.character_list()]

    # Creation. The option tables the wizard displays are harvested content
    # (DCUO_CREATION_DATA, a recorded 1036000a); without them the client plays
    # its intro and then shows no wizard.
    def on_create_data(self, conn, request, bucket):
        if self.creation_data is None:
            self.log('    no creation tables available: the wizard will be empty')
            return [creation.create_data(1)]
        # The live reply carried the request's +c0 value in both numeric
        # header fields and the session id in the string; a reply with a
        # zeroed header left the client on an empty backdrop.
        try:
            echoed = creation.read_base(request)[2]
        except ValueError:
            return []
        session = os.environ.get('DCUO_CREATE_BASE_STRING', 'LOCALTESTSESSION').encode()
        return [creation.with_base(self.creation_data, echoed, session, echoed)]

    def on_validate_name(self, conn, request, bucket):
        try:
            name, _, _ = creation.read_validate_name_request(request)
        except ValueError:
            return []
        taken = {record.name.lower() for _, record in self.store.characters()}
        if not name:    # the dice button: an empty name asks for a suggestion
            return [creation.validate_name_response(b'', NAME_OK, suggest_name(taken))]
        ok = player_state.valid_name(name) and name.lower() not in taken
        return [creation.validate_name_response(name, NAME_OK if ok else NAME_REJECTED)]

    def on_create(self, conn, request, bucket):
        dump = os.environ.get('DCUO_CREATE_DUMP')       # diagnostic: keep the raw request
        if dump:
            fd = os.open(dump, os.O_CREAT | os.O_WRONLY | os.O_TRUNC, 0o600)
            os.write(fd, request)
            os.close(fd)
        try:
            wanted = creation.read_create_request(request)
            if self.tables is None:
                raise ValueError('no creation tables')
            choices, fields = creation.resolve(self.tables, wanted)
            import hope_power
            fields['u32_348'] = hope_power.client_power(choices.power)   # Hope runs on Rage's set
            slot, record = self.store.create_from_request(request, wanted.name, choices, fields)
        except ValueError as error:
            self.log(f'    create request refused: {error}')
            # Answer so the client leaves its "Waiting" spinner (an empty
            # answer left it there for good).
            return [creation.create_response(CREATE_REFUSED, character.CharacterRecord())]
        self.store.select(slot)
        power_name = record.references[1].raw_08 if len(record.references) > 1 else b''
        abilities = STARTER_ABILITIES_BY_POWER_NAME.get(power_name, ())
        self.store.set_tray(slot, enumerate(abilities))
        # starters are learned abilities for every power (an Ice character with
        # only a tray sent no activation at all, 2026-11-26)
        if power_name in (b'Rage', b'Hope', b'Ice'):
            for identifier in abilities:
                self.store.unlock_ability(identifier)
        self.log('    created a local character from a client request')
        # On live the client next shows its boost / "Skip Tutorial?" dialog and
        # sends a play request. Against this server it shows no dialog and
        # waits, so the play redirect follows the create response directly.
        # Direct entry defaults to the user's requested tutorial; diagnostics
        # can explicitly choose skip without overwriting an earlier choice.
        self.store.mark_played(slot, tutorial=os.environ.get('DCUO_NEW_CHARACTER_TUTORIAL', '1') != '0')
        return [creation.create_response(CREATE_OK, record)] + list(self.play_redirect)


# The forty ids in a new live character's known-abilities list (interface 32,
# list 4): Fire power, Hand Blast weapon, Flight. Which of them belong to the
# power, the weapon or the movement mode is not worked out yet.
STARTER_KNOWN = (
    0x20ef9, 0x3b253, 0x3b266, 0x3b279, 0x79718, 0x7a892, 0x7eebc, 0x7eecc, 0x7eedc, 0x92bac,
    0xb2d41, 0xbf980, 0xd7184, 0xe1a20, 0x227b80, 0x2dfacc, 0x4cba18, 0x4cba39, 0x500ea5, 0x58e9b7,
    0x67bdbb, 0x6858a3, 0x6d238a, 0x74ddda, 0x7505b9, 0x75c531, 0x76435c, 0x76435d, 0x76435e, 0x76435f,
    0x764360, 0x7644ed, 0x849580, 0x888625, 0xf58, 0xf59, 0x18030, 0x65e2b, 0x742d0, 0xca265)

# Ability ids a new character of each power starts with, in tray order. Fire:
# the two a live skip-tutorial Fire character had in tray positions 0 and 1.
import rage_content
import hope_power
STARTER_ABILITIES_BY_POWER_NAME = {
    b'Fire': (0x74209, 0xacb5c),
    b'Rage': rage_content.INITIAL_IDS,
    b'Hope': hope_power.STARTER_IDS,       # Pacifying Strike; the rest unlock at levels 2-3
    b'Ice': (610640, 1808620),            # Frost Slam, Ice Boulder Strike (ice_content.STARTER_IDS)
}
STARTER_ABILITIES = {0xa6a: STARTER_ABILITIES_BY_POWER_NAME[b'Fire']}  # legacy probe alias

# Observed with the retail client: name result 1 shows the green tick and
# enables Play (0 leaves it disabled); create status 1 is accepted; delete
# status 1 removes the entry. Create status 0 is the refusal (its client
# handling is untested beyond leaving the spinner).
DELETE_OK, CREATE_OK, CREATE_REFUSED, NAME_OK, NAME_REJECTED = 1, 1, 0, 1, 0
