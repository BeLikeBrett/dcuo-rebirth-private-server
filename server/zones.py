"""Zone transitions generated from the zones present in a capture.

A capture of the main game connection contains, per visited zone, one
BeginZone (map path + spawn transform) and one Zone (interest-server address,
bounds, instance fields). This module keeps those as decoded objects and
answers the client's two zoning requests from them:

    100e00f8 Warp(target id)      -> BeginZone of that destination
    100e0084 zone-details request -> Zone of the pending destination, with the
                                     interest address replaced by a local port

So any destination whose data was captured can be entered any number of times,
in any order. Destinations that were never captured are refused (logged), not
guessed. Zone contents still come from that zone's captured interest stream.
"""
import dataclasses
import os
import struct

import kstr
import login_replay as L
import zone as codec
import exits as exit_codec
import as_stream
import player_state
import owned_character
import tutorial
import facing

WARP_TARGETS = bytes.fromhex("100e00fa")
ZONE_DETAILS = bytes.fromhex("100e0084")
# Requests after which the recording changed zone. A door or teleporter use
# names the object used, so the exact recorded request identifies the exit.
USE_EXIT = (bytes.fromhex("100e00e2"), bytes.fromhex("100e01eb"))
ACCEPT_INSTANCE = bytes.fromhex("102a0021")       # answer to EnterInstanceConfirmationRequest
DONE_LOADING = bytes.fromhex("100e0085")          # client: map finished loading
DONE_LOADING_RESPONSE = bytes.fromhex("100e0086")
DOOR_TABLE = bytes.fromhex("100e01d3")               # CmdTranslatorRegionInitialDoorStates


def pair_done_loading(exchanges):
    """Put a zone's DoneLoadingMapResponse first in its done-loading batch.

    Replies are attributed to the latest client message, so when the client
    sent something else before the response arrived the response sits in an
    unrelated bucket and a later visit to the zone would never receive it.
    """
    occurrences = exchanges.get(DONE_LOADING)
    if not occurrences or any(r[:4] == DONE_LOADING_RESPONSE for r in occurrences[0][1]):
        return exchanges
    for other in exchanges.values():
        for _, replies in other:
            for index, reply in enumerate(replies):
                if reply[:4] == DONE_LOADING_RESPONSE:
                    occurrences[0][1].insert(0, replies.pop(index))
                    return exchanges
    return exchanges


@dataclasses.dataclass
class Area:
    path: bytes                 # map path, e.g. b"GOTHAM/MGOT101/MGOT101"
    begin: codec.BeginZone
    zone: codec.Zone = None
    peer: str = None            # captured interest server, "address:port"
    port: int = 0               # local interest port standing in for peer
    target: int = None          # warp destination id, when known
    scope: L.Scope = None       # the capture epoch recorded while in this zone
    capture: str = None         # recording its interest server reads (None: the main one)
    world_env: dict = None      # extra environment for that interest server


def warp_targets(message):
    """{name: destination id} from a WarpTargetsResponse.

    Layout by observation only (the serializer has not been read): each entry
    is u32 id, 8 bytes, 2 bytes, the byte 0x12, then the display name string.
    """
    out = {}
    for at, _, text in kstr.strings(message):
        if at >= 19 and message[at - 1] == 0x12 and b"/" not in text:
            out[text.decode("latin-1")] = int.from_bytes(message[at - 15:at - 11], "big")
    return out


class Director:
    def __init__(self, messages_in_order, base_port, host="127.0.0.1", log=print, store=None,
                 tutorial_map=None, skip_map=None, extras=True):
        self.host, self.log = host, log
        self.store = store
        self.spawn_overrides = {}
        self.left_out = set()
        self.tutorial_map, self.skip_map = tutorial_map, skip_map
        self.owned_character = False
        self.areas, self.names = [], {}
        # source map -> object/selector model -> destination. Retain selectors:
        # the recording contains an object with several distinct interactions.
        self.exits = {}
        self.instance_accepts = {}
        trigger = None
        instance_accept = None
        pending_target, epoch_start, current = None, 0, None
        epochs = []                               # (area, first index, end index)
        for index, (direction, plain) in enumerate(messages_in_order):
            head = plain[:4]
            if direction == "C>S" and head in USE_EXIT and current is not None:
                trigger = (current.path, exit_codec.decode(plain))
            if direction == "C>S" and head == ACCEPT_INSTANCE and current is not None:
                # A later door interaction must not overwrite an accepted
                # queue entry while the live server is preparing the instance.
                instance_accept = (current.path, plain)
            if direction == "C>S" and head == codec.WARP:
                pending_target, warp_index = codec.decode(plain).u32_9c, index
                trigger = None
                instance_accept = None
            elif direction == "S>C" and head == codec.BEGIN:
                begin = codec.decode(plain)
                if begin.encode() != plain:
                    raise ValueError("BeginZone does not re-encode exactly")
                area = self._by_path(begin.str_9c)
                if area is None:
                    area = Area(begin.str_9c, begin, port=base_port + len(self.areas))
                    self.areas.append(area)
                if current is not None:
                    # A new zone's epoch starts at the warp request that led to it.
                    cut = warp_index if pending_target is not None else index
                    epochs.append((current, epoch_start, cut))
                    epoch_start = cut
                current = area
                if pending_target is not None:
                    area.target, pending_target = pending_target, None
                elif trigger is not None and instance_accept is None:
                    source, decoded = trigger
                    self.exits.setdefault(source, {}).setdefault(decoded, area)
                if instance_accept is not None:
                    source, accepted = instance_accept
                    self.instance_accepts.setdefault(source, {})[accepted] = area
                    instance_accept = None
                trigger = None
            elif direction == "S>C" and head == codec.ZONE:
                details = codec.decode(plain)
                if details.encode() != plain:
                    raise ValueError("Zone does not re-encode exactly")
                area = self._by_path(details.str_bc)
                if area is not None and area.zone is None:
                    area.zone = details
                    area.peer = f"{details.str_a0.decode('latin-1')}:{details.u16_9c}"
            elif direction == "S>C" and head == WARP_TARGETS:
                self.names.update(warp_targets(plain))
        if current is not None:
            epochs.append((current, epoch_start, len(messages_in_order)))
        # Each zone is served from the part of the capture recorded inside it
        # (its first visit): what the server pushed there is only valid there.
        for area, start, end in epochs:
            if area.scope is None:
                area.scope = L.Scope(pair_done_loading(
                    L.exchanges_from(messages_in_order[start:end])))
        if extras and self.areas:
            self._add_extra_zones(base_port)
        # A recorded avatar bootstrap from any zone's done-loading batch. A zone
        # first recorded mid-session (an instance entered by teleport) has none:
        # the retail client kept its avatar. A local client that logs in
        # straight into such a zone still needs one (on_loaded).
        # Prefer the same recording as the zone: a template's recorded
        # components carry its zone's state (a safehouse avatar left the
        # client refusing every attack inside Grodd's Lab, 2026-11-26).
        self.avatar_templates = [
            (area.capture, reply) for area in self.areas if area.scope is not None
            for reply in area.scope.script.get(DONE_LOADING, ()) if reply[:4] == as_stream.RELEVANT]
        self.avatar_template = self.avatar_templates[0][1] if self.avatar_templates else None
        # A zone entered at login has no recorded warp; take its id from the
        # destination whose display name equals the first map-path component.
        for area in self.areas:
            if area.target is None:
                first = area.path.split(b"/")[0].decode("latin-1").lower()
                area.target = next((i for n, i in self.names.items() if n.lower() == first), None)

    def _add_extra_zones(self, base_port):
        """Zones from other recordings (DCUO_EXTRA_ZONES, a JSON file or list).

        Each entry: capture + game_peer + map name a recorded zone entry. Optional:
        "as" serves it under another map path (a synthetic zone, e.g. an open
        world entered from another city's recorded entry), "spawn"/"facing" set
        its start, "bounds" [[min xyz], [max xyz]] its world box, and
        "interest_capture"/"interest_peer"/"world_env" choose what its interest
        server serves (e.g. the entities seen in another session there).
        """
        import json
        spec = os.environ.get("DCUO_EXTRA_ZONES")
        if not spec:
            return
        entries = json.load(open(spec)) if not spec.lstrip().startswith("[") else json.loads(spec)
        bits = lambda xyz: tuple(struct.unpack(">3I", struct.pack(">3f", *xyz)))
        for entry in entries:
            source = Director(L.flow(entry["capture"], entry["game_peer"]), 0, self.host,
                              log=lambda *_: None, extras=False)
            template = source._by_path(entry["map"].encode())
            if template is None or template.zone is None:
                raise ValueError(f"extra zone {entry['map']} has no recorded zone entry")
            path = entry.get("as", entry["map"]).encode()
            if self._by_path(path) is not None:
                continue
            begin = dataclasses.replace(template.begin, str_9c=path)
            zone = dataclasses.replace(template.zone, str_bc=path)
            if "spawn" in entry:
                transform = dataclasses.replace(begin.transform_e0, u32x3_10=bits(entry["spawn"]),
                                                u32x3_20=bits(entry.get("facing", (1.0, 0.0, 0.0))))
                begin = dataclasses.replace(begin, transform_e0=transform)
                zone = dataclasses.replace(zone, transform_100=dataclasses.replace(
                    zone.transform_100, u32x3_10=transform.u32x3_10, u32x3_20=transform.u32x3_20))
            if "bounds" in entry:
                low, high = entry["bounds"]
                zone = dataclasses.replace(zone, u32x3_e0=bits(low), u32x3_f0=bits(high))
            area = Area(path, begin, zone, peer=entry.get("interest_peer", template.peer),
                        port=base_port + len(self.areas), target=template.target, scope=template.scope,
                        capture=entry.get("interest_capture", entry["capture"]),
                        world_env=entry.get("world_env"))
            self.areas.append(area)
            self.log(f"[zones] extra zone {path.decode('latin-1')} from {entry['capture']} "
                     f"({entry['map']}), interest {area.peer} in {area.capture}")

    def set_spawn_override(self, path, bits, direction=facing.DEFAULT):
        if self._by_path(path) is None:
            raise ValueError('spawn override map is unavailable')
        location = player_state.Location(path, tuple(bits), tuple(direction)).validate()
        self.spawn_overrides[path] = location
        return location

    def on_connect(self, conn):
        """Restore the local location when enabled; otherwise use the login zone."""
        saved = self.store.load() if self.store else None
        initial = None if saved else tutorial.initial_path(
            self.store, self.tutorial_map, self.skip_map)
        area = self._by_path(saved.path if saved else initial) if saved or initial else self.areas[0]
        if self.store and (area is None or area.zone is None):
            raise ValueError('saved player map is unavailable in this content set')
        self.enter(conn, area, saved)
        # The connection handshake belongs to the initial epoch; a saved
        # destination epoch may have no handshake replies at all.
        conn.scope = self.areas[0].scope

    def enter(self, conn, area, saved=None):
        conn.area, conn.scope = area, area.scope
        conn.replay_served.clear()        # every visit replays its zone's batches once
        if self.store:
            override = self.spawn_overrides.get(area.path) if saved is None else None
            direction = area.begin.transform_e0.u32x3_20
            if saved is None and override is None:
                try:
                    facing.validate(direction)
                except ValueError:
                    # Some verified BeginZone packets carry a zero direction.
                    # A local persisted avatar requires a unit forward vector.
                    direction = facing.DEFAULT
                    self.log('    zone spawn has no usable facing; using local default')
            conn.location = saved or override or player_state.Location(
                area.path, area.begin.transform_e0.u32x3_10, direction)
            conn.player_ready = False
            self.store.save(conn.location)

    def _by_path(self, path):
        return next((a for a in self.areas if a.path == path), None)

    def label(self, target):
        name = next((n for n, i in self.names.items() if i == target), None)
        return f"{name or 'unknown destination'} ({target:#x})"

    def handlers(self):
        out = {codec.WARP: self.on_warp, ZONE_DETAILS: self.on_details}
        for kind in USE_EXIT + (ACCEPT_INSTANCE,):
            out[kind] = self.on_exit
        if self.store:
            out[as_stream.INPUT] = self.on_movement
            out[DONE_LOADING] = self.on_loaded
        return out

    def on_loaded(self, conn, request, bucket):
        conn.player_ready = True
        if bucket is None:
            return None
        before, after = [], []
        if (self.store and self.owned_character and self.avatar_template
                and not getattr(conn, 'avatar_sent', False)
                and not any(reply[:4] == as_stream.RELEVANT for reply in bucket)):
            capture = getattr(getattr(conn, 'area', None), 'capture', None)
            template = next((reply for source, reply in self.avatar_templates if source == capture),
                            self.avatar_template)
            self.log('    zone batch has no avatar bootstrap; sending the owned avatar first'
                     f' (template from {capture or "the main recording"})')
            before.append(template)
        # The zone's door table: retail sends it right after loading, but the
        # recording may file it under any client message (Grodd's Lab: a movement
        # message, whose replies are never replayed). Door updates need it.
        doors = self._door_table(getattr(conn, 'area', None))
        if doors is not None and not any(reply[:4] == DOOR_TABLE for reply in bucket):
            after.append(doors)
        if before or after:
            return [*before, *bucket, *after]
        return None  # retain the zone's loading acknowledgement and bootstrap

    def _door_table(self, area):
        if area is None or area.scope is None:
            return None
        for occurrences in area.scope.exchanges.values():
            for _, replies in occurrences:
                for reply in replies:
                    if reply[:4] == DOOR_TABLE:
                        return reply
        return None

    def on_movement(self, conn, request, bucket):
        if not conn.player_ready:
            return []  # old-map packets arriving while the new map loads
        try:
            state = as_stream.decode(request)
            location = player_state.Location(conn.area.path, state.u32x3_a0, state.u32x3_b0).validate()
        except ValueError:
            self.log('    rejected malformed/non-finite player movement')
            return []
        conn.location = location
        conn.input_tick = state.u32_9c          # the client's idea of the zone's clock
        self.store.save(location)
        # Never send the captured player's state/queue/combat bucket in reply
        # to this player's movement. Other request handlers own those replies.
        return []

    def on_reply(self, conn, reply, *, generated=False):
        if not self.store:
            return reply
        if self.owned_character:
            # These are player notifications, never captured account-state pushes.
            # Only locally generated messages may cross this boundary.
            if generated and reply[:4] in (bytes.fromhex('100e0019'), bytes.fromhex('100e00f5'),bytes.fromhex('100e0221'),
                                           bytes.fromhex('100e009f'), bytes.fromhex('100e0212'),   # tutorial guidance
                                           bytes.fromhex('100e01d4'),                              # door updates
                                           *(bytes.fromhex(h) for h in ('100e00e6', '100e00fd', '100e00fe', '100e01f7', '100e0111', '100e00da', '100e00dc')),   # holding interact, names, factions (holds.py)
                                           bytes.fromhex('100e0073'), bytes.fromhex('100e00d0'),   # inspect, appearance items
                                           *(bytes.fromhex(h) for h in ('102a0004', '102a0023', '102a0027', '102a002a'))):  # On Duty catalogue
                return reply
            record = self.store.character()
            if reply[:4] == owned_character.join.JOIN:
                return owned_character.join_response(record, conn.location)
            if reply[:4] == as_stream.RELEVANT:
                conn.avatar_sent = True
                learned = self.store.learned_abilities()
                conn.owned_known_sent = learned
                conn.owned_tray_sent = tuple(sorted(self.store.tray().items()))
                health=self.store.vitals()
                conn.owned_health_sent=(health.current,health.maximum)
                conn.owned_supercharge_sent=self.store.supercharge()
                power = self.store.power()
                conn.owned_power_sent = (power.current, power.maximum)
                xp = self.store.tutorial_rewards().xp if conn.location.path == b'PLAYROOMS/MPYR0334/MPYR0334' else None
                conn.owned_xp_sent = xp
                return owned_character.avatar(
                    record, conn.location, self.store.vitals(), self.store.choices(),
                    self.store.tray(), reply, learned=learned, power=power, experience=xp,supercharge=self.store.supercharge(),points=self.store.skill_points())
            if reply[:4] == as_stream.DATA:
                update = as_stream.decode(reply)
                if update.entity_key == owned_character.entity_key(record):
                    return reply  # authored updates for this local avatar
                return None  # no harvested player component updates
            if reply[:4] not in owned_character.CONTENT_REPLIES:
                # Said once per kind: a message of our own that ends up here is a bug that shows nowhere else.
                if (left_out := (reply[:4], generated)) not in self.left_out:
                    self.left_out.add(left_out)
                    self.log(f'    left out {reply[:4].hex()} (' + ('ours or ' if generated else '') + 'from the recording)')
                return None
        if reply[:4] == codec.BEGIN:
            return dataclasses.replace(conn.area.begin, transform_e0=dataclasses.replace(
                conn.area.begin.transform_e0, u32x3_10=conn.location.bits,
                u32x3_20=conn.location.direction)).encode()
        if reply[:4] == as_stream.RELEVANT:
            return player_state.avatar_at(reply, conn.location)
        if reply[:4] == as_stream.DATA and as_stream.decode(reply).interface_id == 2:
            return None  # recorded physics must not restore the old location
        return reply

    def on_exit(self, conn, request, bucket):
        """A door, teleporter or instance accept that led somewhere in the recording."""
        source = conn.area.path
        if request[:4] == ACCEPT_INSTANCE:
            if getattr(conn, "queue_step", 0) != 3:
                return []
            # Queue entry is available from any current map. The confirmed
            # conversation, rather than the recorded player's location,
            # authorizes this transition. Ambiguous associations are refused.
            matches = [dest for links in self.instance_accepts.values()
                       for accepted, dest in links.items() if accepted == request]
            area = matches[0] if matches and all(a is matches[0] for a in matches) else None
        else:
            area = self.exits.get(source, {}).get(exit_codec.decode(request))
        if area is None or area.zone is None:
            return None                 # not a recorded exit: ordinary handling
        self.enter(conn, area)
        if request[:4] == ACCEPT_INSTANCE:
            conn.queue_step = 4
        self.log(f"    exit ({request[:4].hex()}) -> map {area.path.decode('latin-1')}")
        return [area.begin.encode()]

    def on_warp(self, conn, request, bucket):
        target = codec.decode(request).u32_9c
        area = next((a for a in self.areas if a.target == target and a.zone), None)
        if area is None:
            self.log(f"    warp to {self.label(target)}: that zone was never captured; refused")
            return []
        self.enter(conn, area)
        self.log(f"    warp to {self.label(target)}: map {area.path.decode('latin-1')}")
        return [area.begin.encode()]

    def on_details(self, conn, request, bucket):
        area = getattr(conn, "area", None) or self.areas[0]
        if self.store:
            conn.scope = area.scope
        if area.zone is None:
            self.log("    zone details requested for a zone with no captured Zone message")
            return []
        local = dataclasses.replace(area.zone, u16_9c=area.port,
                                    str_a0=self.host.encode("latin-1"))
        if self.store:
            local = dataclasses.replace(local, transform_100=dataclasses.replace(
                local.transform_100, u32x3_10=conn.location.bits, u32x3_20=conn.location.direction))
        if self.owned_character:
            # Zone +130 names the player's avatar; it must agree with the
            # JoinResponse and AS bootstrap or the map never finishes loading.
            local = dataclasses.replace(
                local, split64_130=owned_character.entity_key(self.store.character()))
        # The first batch can carry replies to other requests; keep those.
        others = [r for r in (bucket or ()) if r[:4] != codec.ZONE]
        self.log(f"    zone details: {area.path.decode('latin-1')} -> interest "
                 f"{self.host}:{area.port} (stands in for {area.peer})")
        return others + [local.encode()]
