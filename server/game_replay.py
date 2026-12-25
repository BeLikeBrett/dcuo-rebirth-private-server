#!/usr/bin/env python3
"""Minimal game-server stub: answers the client on the local game port after the
play redirect, by replaying the captured game-connection messages.

Reuses the transport, cipher and replay machinery from login_replay. Point the
login stub's play redirect here (DCUO_GAME_PORT, default 20800).

    server/game_replay.py captures/pcap/login-20261007-2314.pcap [REMOTE_IP] [PORT]

REMOTE_IP defaults to the busiest non-login game peer in the capture.
This is exploratory: the replayed messages carry the captured session's state,
so the client may or may not accept the whole stream — the point is to see how
far world entry gets.
"""
import asyncio
import collections
import json
import ipaddress
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "tools"))
sys.path.insert(0, HERE)

import login_replay as L   # noqa: E402
import pcap                # noqa: E402
import interest            # noqa: E402
import zones               # noqa: E402
import matchmaking as mm    # noqa: E402
import ship_world           # noqa: E402
import instance_world       # noqa: E402
import character as W       # noqa: E402
import world                # noqa: E402
import player_state         # noqa: E402
import owned_character       # noqa: E402
import static_content       # noqa: E402
import holds                 # noqa: E402
import power_queries        # noqa: E402
import ability              # noqa: E402
import as_stream            # noqa: E402
import tutorial_ship        # noqa: E402
import rage_content          # noqa: E402
import rage_combat           # noqa: E402


# Set by serve.py: the areas the developer menu offers, and what feeds it commands.
DEV_PLACES = None
dev_input = None


def game_remote(path):
    """Busiest public non-login UDP source (the main game server).

    Live-sandbox captures also contain synthetic/private transport addresses
    such as 10.0.2.100.  They are plumbing, not replay peers.
    """
    seen = collections.Counter()
    for _, proto, src, sport, _, _, _ in pcap.packets(path):
        try:
            public = ipaddress.ip_address(src).is_global
        except ValueError:
            public = False
        if proto == "udp" and sport not in L.PORTS and public:
            seen[src] += 1
    if not seen:
        raise ValueError('capture has no public game peer')
    return seen.most_common(1)[0][0]


INTEREST_HOST = os.environ.get("DCUO_INTEREST_HOST", "127.0.0.1")
INTEREST_PORT = int(os.environ.get("DCUO_INTEREST_PORT", "20900"))


def ensure_local_zone(reply):
    """Last line of defence: never send a Zone that names a non-local address."""
    if reply[:4] != L.ZONE:
        return reply
    address = L._addr_field(reply)
    if address and reply[address[1]:address[2]].startswith(b"127."):
        return reply
    L.log("    WARNING: Zone with a non-local address reached the send path; redirected")
    return L.zone_redirect(INTEREST_HOST, INTEREST_PORT)(reply)


MM_PROBE = os.environ.get("DCUO_MM_PROBE", os.path.join(HERE, "..", "captures", "mm-probe.json"))


def on_queue_request(conn, request, bucket):
    """Answer a queue request with a queue response and a ticket update.

    EXPERIMENTAL: the schemas are from the client's serializers, but which
    values mean "queued" is not established. Field values can be overridden
    from the JSON file MM_PROBE (re-read on every request) to probe the
    client's reaction without restarting anything.
    """
    queued = mm.decode_queue_request(request)
    probe = {}
    if os.path.exists(MM_PROBE):
        with open(MM_PROBE) as f:
            probe = json.load(f)
    L.log(f"    queue request: scenarios {[hex(v) for v in queued.u32s_4]} runs "
          f"{[hex(v) for v in queued.u32s_2c]} flags {queued.u8s_58}; probe {probe}")
    replies = []
    # The live server answers a queue request with a ticket update only
    # (observed 2026-10-08); the 102a0006 response stays opt-in for probing.
    if probe.get("send_response", False):
        replies.append(mm.queue_response(probe.get("response_u64", 1), probe.get("response_u32", 0)))
    if probe.get("send_ticket", True):
        ticket = mm.Ticket(
            u32_0=probe.get("ticket_u32_0", 1), i32_4=probe.get("ticket_i32_4", 0),
            split64_8=probe.get("ticket_split64_8", 0),
            u32s_10=queued.u32s_4, u32s_38=queued.u32s_2c,
            time_178=probe.get("ticket_time_178", 0), u32_17c=probe.get("ticket_u32_17c", 0),
            u8s_180=tuple(probe.get("ticket_u8s_180", [0] * 9)))
        replies.append(mm.ticket_updated(ticket, probe.get("ticket_u8_228", 0)))
    return replies


def director_for(path, remote):
    return zones.Director(L.flow(path, remote), INTEREST_PORT, INTEREST_HOST, log=L.log,
                          tutorial_map=os.environ.get('DCUO_TUTORIAL_MAP', '').encode() or None,
                          skip_map=os.environ.get('DCUO_SKIP_TUTORIAL_MAP', '').encode() or None)




def owned_ability_status_handler(store, fallback=None):
    """Answer exact observed status=0 only for locally owned/trayed abilities."""
    def handle(conn, request, bucket):
        try:
            message = ability.decode(request)
        except (ValueError, ability.SchemaUnknown):
            return []
        if not isinstance(message, ability.AbilityStatusRequest):
            return fallback(conn, request, bucket) if fallback is not None else None
        owned = set(store.learned_abilities()) | set(store.tray().values())
        if message.u32_9c not in owned:
            return fallback(conn, request, bucket) if fallback is not None else None
        return [ability.AbilityStatusResponse(message.u32_9c, 0).encode()]
    return handle

def starter_static_handler(index, base_ids, recorded_power_ids, authored_power_ids, log=L.log):
    """Replace only the recorded starter-power static fragments for local powers.

    A real startup request contains thousands of ids across independent token
    entries. The power entry is handled without suppressing unrelated recorded
    replies; only category10 fragments wholly inside the old starter profile are
    removed from the first recorded bucket.
    """
    base_ids, recorded_power_ids, authored_power_ids = map(frozenset,
        (base_ids, recorded_power_ids, authored_power_ids))
    allowed = base_ids | authored_power_ids
    recorded_profile = base_ids | recorded_power_ids

    def handle(conn, request, bucket):
        try:
            model = power_queries.read_static_request(request)
        except ValueError:
            return []
        generated = []
        for token, identifiers in model.entries:
            requested = frozenset(identifiers)
            if not requested & authored_power_ids:
                continue
            wanted = requested & allowed
            if not wanted or any(not any(identifier in index.records[c] for c in index.records) for identifier in wanted):
                return None
            resolved=index.resolve(power_queries.StaticRequest(((token,tuple(sorted(wanted))),)))
            generated.extend(resolved.replies)
        if not generated:
            return None
        kept = []
        removed = 0
        for reply in bucket or ():
            if reply[:4] == static_content.RESPONSE:
                try:
                    batch = static_content.decode_batch(reply)
                except ValueError:
                    batch = None
                if batch is not None:
                    ids = frozenset(row.identifier for row in batch.abilities)
                    if ids and ids <= recorded_profile and ids & recorded_profile:
                        removed += 1
                        continue
            kept.append(reply)
        log(f'    authored starter static: {len(generated)} generated entries; '
            f'{removed} recorded power-profile fragments replaced')
        return kept + generated
    return handle


def typed_static_handler(index, log=L.log):
    """Experimental fully indexed requests; other categories retain replay.

    Captured dependency coverage remains unknown and is reported as such.
    Only requests whose complete id set is indexed take this path, so a
    partially supported lookup does not suppress its existing response.
    """
    def handle(conn, request, bucket):
        try:
            result = index.resolve(request)
        except ValueError:
            log('    typed static lookup rejected malformed request')
            return []
        if result.missing or not result.replies:
            return None
        log(f'    typed static lookup: {len(result.replies)} replies; '
            f'{len(result.unknown_dependencies)} definitions with unverified dependencies')
        return result.replies
    return handle


class PowerHandlers:
    """The combat code for whichever power the selected character has. Characters can change while the server runs."""

    def __init__(self, store, actors, log, fallback):
        self.store, self.actors, self.log, self.fallback = store, actors, log, fallback
        self.made = {}

    def name(self):
        record = self.store.character()
        return record.references[1].raw_08 if len(record.references) > 1 else b''

    def current(self):
        name = self.name()
        if name not in self.made:
            import fire_combat
            import hope_combat
            import ice_combat
            module = {b'Rage': rage_combat, b'Hope': hope_combat, b'Fire': fire_combat, b'Ice': ice_combat}.get(name)
            self.made[name] = self.fallback if module is None else module.Handler(
                self.store, self.actors, self.log, fallback=self.fallback)
        return self.made[name]

    def activate(self, conn, request, bucket):
        return self.current()(conn, request, bucket)

    def abilities(self, conn, request, bucket):
        """What the Powers screen lists. Hope runs on Rage's power id in the client (hope_power)."""
        name = self.name()
        if name == b'Hope':
            import hope_power
            return [hope_power.power_abilities()] if request == power_queries.POWER_REQUEST else []
        if name == b'Rage':
            return [rage_content.power_abilities()] if request == power_queries.POWER_REQUEST else []
        return None

    def flush(self, conn):
        flush = getattr(self.current(), 'flush', None)
        return flush(conn) if flush else ()


async def main(path, remote, port):
    exchanges = L.load_exchanges(path, remote)
    script = L.script_from(exchanges)
    known = pcap.secrets()
    L.log(f"[game] script from {os.path.basename(path)} ({remote}): "
          + ", ".join(f"{k.hex()}->{len(v)}" for k, v in list(script.items())[:12]) + " …")
    loop = asyncio.get_running_loop()
    director = director_for(path, remote)
    if director.areas and os.environ.get('DCUO_PLAYER_DB'):
        director.store = player_state.Store(os.environ['DCUO_PLAYER_DB'])
        director.owned_character = os.environ.get('DCUO_OWNED_CHARACTER') == '1'
        L.log('[game] experimental local avatar generation enabled' if director.owned_character else
              '[game] local position/facing persistence enabled; avatar identity remains harvested')
    handlers = director.handlers() if director.areas else {}
    if director.store:
        handlers[ability.STATUS_REQUEST] = owned_ability_status_handler(
            director.store, handlers.get(ability.STATUS_REQUEST))
    if director.store and director.owned_character:
        import inspect_response

        def on_inspect(conn, request, bucket, store=director.store):
            # Only the owned character exists locally, so every inspect is a
            # self-inspect. No equipment is owned yet: the item map is empty.
            record = store.character()
            L.log('    generated owned inspect reply')
            return [inspect_response.PlayerInspectResponse(appearance=record.appearance).encode()]
        handlers[inspect_response.REQUEST] = on_inspect

        def on_appearance_items(conn, request, bucket, store=director.store):
            # 100e00cf -> 100e00d0 (serializer 140d2b6d0): appearance, thirteen
            # collections and a u32. All collections empty: no styles are owned
            # yet, which ends the Style screen's loading state without
            # inventing unlocks. Collection element types are not decoded.
            L.log('    generated empty appearance-item reply')
            return [bytes.fromhex('100e00d0') + W._write_model(store.character().appearance)
                    + b'\x10' * 13 + bytes(4)]
        handlers[bytes.fromhex('100e00cf')] = on_appearance_items
    on_tick = None
    instance_mains = []
    if director.store and director.areas:
        # Scripted recorded instances (instance_world): any extra zone whose
        # world_env names DCUO_INSTANCE_SCRIPT.
        for area, script in instance_world.scripts_for(
                director, lambda a: L.flow(a.capture or path, a.peer), L.log):
            instance_main = instance_world.InstanceMain(director.store, script, L.log)
            exit_rule = script.data.get('exit')
            if exit_rule:
                def leave_instance(conn, director=director, target=exit_rule['to'].encode()):
                    area = director._by_path(target)
                    if area is None or area.zone is None:
                        L.log(f'    instance exit: {target!r} is not loaded (DCUO_EXTRA_ZONES)')
                        return []
                    director.enter(conn, area)
                    return [area.begin.encode()]
                instance_main.exit_to = leave_instance
            instance_mains.append(instance_main)
    has_ship = bool(director.store and any(area.path == tutorial_ship.MAP for area in director.areas))
    if has_ship or instance_mains:
        tutorial_actors = ()
        ship_main = None
        if has_ship:
            spawn = tutorial_ship.verified_spawn(L.flow(path, remote))
            director.set_spawn_override(tutorial_ship.MAP, spawn)
            tutorial_area = next(area for area in director.areas if area.path == tutorial_ship.MAP)
            tutorial_entities = world.ZoneContent(L.flow(path, tutorial_area.peer)).entities
            tutorial_actors = tutorial_ship.standing_actors(tutorial_entities)
            L.log('[game] verified tutorial avatar spawn overrides zero BeginZone transform')
            if ship_world.enabled():
                ship_script = ship_world.load(zone_keys=[c.entity_key for c in tutorial_entities])
                ship_world.ensure(director.store)
                tutorial_actors = ship_world.Roster(director.store, ship_script, tutorial_actors)
                tutorial_ship.AUTHORED_XP_PER_ACTOR = ship_world.XP_PER_KILL
                ship_main = ship_world.MainScript(director.store, ship_script, L.log)

                def leave_ship(conn, director=director):
                    area = director._by_path(b'PLAYROOMS/MPYR0107/MPYR0107')
                    if area is None or area.zone is None:
                        L.log('    ship exit: the safehouse zone is not loaded (DCUO_EXTRA_ZONES)')
                        return []
                    director.enter(conn, area)
                    return [area.begin.encode()]
                ship_main.exit_to = leave_ship

                handlers[bytes.fromhex('100e00e2')] = lambda conn, request, bucket: main_push.holds.request(request, conn=conn)
                L.log(f'[game] scripted ship: {len(ship_script.steps)} steps, {len(ship_script.npcs)} NPCs')
        if instance_mains:
            tutorial_actors = instance_world.Rosters(
                tutorial_actors if getattr(tutorial_actors, 'live', False) else tuple(tutorial_actors),
                *(ship_world.Roster(director.store, m.script) for m in instance_mains))
            ship_terminal = handlers.get(bytes.fromhex('100e00e2'))

            def on_interact(conn, request, bucket, first=ship_terminal):
                for instance in instance_mains:
                    if instance.here():
                        return instance.holds.request(request, conn=conn)
                return first(conn, request, bucket) if first else None
            handlers[bytes.fromhex('100e00e2')] = on_interact
        weapon_handler = tutorial_ship.AttackHandler(
            director.store, L.log, tutorial_actors)
        powers = PowerHandlers(director.store, tutorial_actors, L.log, weapon_handler)
        handlers[ability.ACTIVATE_REQUEST] = powers.activate
        handlers[power_queries.POWER_REQUEST] = powers.abilities
        handlers[bytes.fromhex('100e01f6')] = holds.Subtitles()
        handlers[bytes.fromhex('100e0111')] = holds.Names()
        handlers.update(holds.fixed_answers())
        handlers[as_stream.INPUT] = tutorial_ship.MovementHandler(
            director.store, handlers[as_stream.INPUT], L.log)
        main_push = tutorial_ship.MainPush(director.store, L.log, tutorial_actors, ship=ship_main,
                                           instances=instance_mains)
        on_tick = lambda conn: [*powers.flush(conn), *main_push(conn)]
        L.log(f'[game] authored tutorial objective/debris progression and '
              f'{len(tutorial_actors)} standing combat candidates enabled')
    if director.areas:
        index = static_content.Index()
        counts = index.ingest(L.flow(path, remote))
        # comma-separated recordings whose public static data supplements this
        # capture's (an Ice character needs the Ice recording's power definitions)
        libraries = os.environ.get('DCUO_STATIC_LIBRARY', os.path.join(
            os.path.dirname(os.path.dirname(__file__)), 'captures', 'pcap', 'live-skiptut-20261009-0625.pcap'))
        for library in filter(None, libraries.split(',')):
            if not os.path.exists(library) or os.path.abspath(library) == os.path.abspath(path):
                continue
            try:
                library_peer = os.environ.get('DCUO_LIBRARY_PEER') or game_remote(library)
                library_counts = index.ingest(L.flow(library, library_peer))
                counts.update(library_counts)
            except (ValueError, SystemExit):
                L.log(f'[game] supplemental public static library {library} unavailable; continuing')
        index.add_public_type_names()
        rage_content.install(index)
        import hope_power
        hope_power.install(index)
        import fire_content
        for row in fire_content.catalog().values():
            index.add(10, row)
        import ice_content
        for row in ice_content.catalog().values():
            index.add(10, row)
        base_ids = frozenset(owned_character.STARTER_KNOWN) | {102902, 5028449}
        starter_handler = starter_static_handler(
            index, base_ids, owned_character.STARTER_ABILITIES_BY_POWER_NAME[b'Fire'],
            (*rage_content.ALL_IDS,*rage_content.TRAIT_IDS,rage_content.TRAIT_CATEGORY_ID,
             rage_content.RAGE_CREATION_POWER_ID,*fire_content.catalog(),*ice_content.catalog(),
             *hope_power.PRESENTATION_BY_ID))
        if os.environ.get('DCUO_TYPED_STATIC') == '1':
            broad = typed_static_handler(index)
            handlers[power_queries.STATIC_REQUEST] = (
                lambda c, r, b: starter_handler(c, r, b) or broad(c, r, b))
        else:
            handlers[power_queries.STATIC_REQUEST] = starter_handler
        import static_pairs
        recorded_lookup = static_pairs.handler(log=L.log)
        if recorded_lookup is not None:
            first = handlers[power_queries.STATIC_REQUEST]
            handlers[power_queries.STATIC_REQUEST] = (
                lambda c, r, b, first=first: first(c, r, b) or recorded_lookup(c, r, b))
        L.log(f'[game] indexed static definitions: {len(index.records[10])} abilities, '
              f'{len(index.records[11])} effects; authored Rage starter responder enabled; '
              f'{counts["rejected_batches"]} unsupported batches excluded')
    if director.store and director.areas and DEV_PLACES:
        import dev_menu
        mains = [*instance_mains, *([ship_main] if has_ship and ship_main else [])]
        menu = dev_menu.DevMenu(director, mains, DEV_PLACES, L.log)
        dev_input(menu)
        play = on_tick or (lambda conn: ())
        on_tick = lambda conn: [*menu.tick(conn), *play(conn)]
    if director.areas:                 # only the main game connection queues
        handlers[mm.QUEUE_REQUEST] = on_queue_request
        recorded = mm.RecordedQueue(L.flow(path, remote))
        if recorded.usable():
            fallback = handlers[mm.QUEUE_REQUEST]
            handlers.update(recorded.handlers())
            # the recorded scenario replays its conversation; any other gets a generated ticket
            handlers[mm.QUEUE_REQUEST] = lambda c, r, b: recorded.on_queue(c, r, b) or fallback(c, r, b)
            L.log("[game] recorded queue-to-instance conversation available")
    if director.areas:
        import public_library
        for header, handler in public_library.handlers(log=L.log).items():
            handlers.setdefault(header, handler)
    for area in director.areas:
        L.log(f"[game] zone {area.path.decode('latin-1')}: warp id "
              f"{'unknown' if area.target is None else hex(area.target)}, "
              f"interest {area.peer} -> {INTEREST_HOST}:{area.port}")
    if os.environ.get("DCUO_WORLD") == "1" and not director.areas:
        # A zone (interest) peer: serve its harvested entities once, without
        # other players, removals or recorded movement, instead of the stream.
        content = world.ZoneContent(L.flow(path, remote))
        script, exchanges = content.script(), {}
        L.log(f"[game] world mode: {len(content.entities)} entities, "
              f"{content.dropped} player characters dropped")
        # Only the ship's own interest server (the stack's first zone, port 20900) runs
        # the ship; other zones of the same stack (the safehouse) are plain world mode.
        if (os.environ.get('DCUO_PLAYER_DB') and port == INTEREST_PORT
                and os.environ.get('DCUO_TUTORIAL_MAP', '').encode() == tutorial_ship.MAP):
            state = player_state.Store(os.environ['DCUO_PLAYER_DB'])
            keys = tutorial_ship.debris_keys(content.entities)
            actors = tutorial_ship.standing_actors(content.entities)
            if ship_world.enabled():
                ship_script = ship_world.load(zone_keys=[c.entity_key for c in content.entities])
                actors = ship_world.Roster(state, ship_script, actors)
                base_push = tutorial_ship.InterestPush(state, keys, L.log, actors,
                                                      tutorial_ship.companion_keys(content.entities), ship_script.npcs)
                zone_push = ship_world.ZonePush(state, ship_script, L.log, actors)
                on_tick = lambda conn: [*base_push(conn), *zone_push(conn)]
            else:
                on_tick = tutorial_ship.InterestPush(state, keys, L.log, actors,
                                                     tutorial_ship.companion_keys(content.entities))
            L.log(f'[game] authored tutorial debris and {len(actors)} actor health updates enabled')
        elif os.environ.get('DCUO_PLAYER_DB') and os.environ.get(instance_world.ENV):
            state = player_state.Store(os.environ['DCUO_PLAYER_DB'])
            instance = instance_world.load(os.environ[instance_world.ENV],
                                           zone_keys=[c.entity_key for c in content.entities])
            roster = ship_world.Roster(state, instance)
            on_tick = instance_world.InstanceZonePush(state, instance, L.log, roster)
            # The script owns these NPCs (spawn, AI, death); the zone's recorded
            # copies would stand beside them, idle and unkillable.
            before = len(content.entities)
            content.entities = [c for c in content.entities
                                if (c.entity_key & 0xffffffff) not in instance.recorded]
            script = content.script()
            L.log(f'[game] {before - len(content.entities)} recorded NPCs replaced by the instance script')
            L.log(f'[game] instance zone script: {len(instance.npcs)} NPCs '
                  f'({sum(1 for n in instance.npcs if n.hostile)} hostile)')
        elif os.environ.get('DCUO_PLAYER_DB') and os.environ.get('DCUO_ZONE_MAP'):
            # Any other place (the open city): only the player's own power visuals.
            state = player_state.Store(os.environ['DCUO_PLAYER_DB'])
            visuals = tutorial_ship.InterestPush(state, (), L.log)
            zone_map = os.environ['DCUO_ZONE_MAP'].encode()

            def on_tick(conn):
                location = state.load()
                here = location is not None and location.path == zone_map
                return visuals.cast_frames(conn) if here else ()
    rewriters = [ensure_local_zone]
    if os.environ.get("DCUO_REBUILD_INTEREST") == "1":
        # Verify recovered framing/compression while properties remain opaque.
        rewriters.append(interest.rebuild_known_prefix)
        L.log("[game] re-encoding known interest envelopes (captured properties retained)")
    _, proto = await loop.create_datagram_endpoint(
        lambda: L.Server(port, script, known, rewriters=rewriters, exchanges=exchanges,
                         handlers=handlers,
                         on_reply=director.on_reply if director.store else None,
                         on_generated_reply=(lambda c, r: director.on_reply(c, r, generated=True))
                         if director.store else None,
                         on_connect=director.on_connect if director.areas else None,
                         on_tick=on_tick),
        local_addr=(os.environ.get("DCUO_BIND", "127.0.0.1"), port))
    L.log(f"[game] listening on 127.0.0.1:{port}")
    while True:
        await asyncio.sleep(0.1)
        proto.tick()


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    if sys.argv[1] == "--zones":      # peer, local port and map path per captured zone
        cap = sys.argv[2]
        import json
        for area in director_for(cap, sys.argv[3] if len(sys.argv) > 3 else game_remote(cap)).areas:
            # peer port path capture env (capture "-" = the main one; env JSON)
            print(area.peer, area.port, area.path.decode("latin-1"), area.capture or "-",
                  json.dumps(area.world_env or {}, separators=(",", ":")))
        sys.exit(0)
    cap = sys.argv[1]
    remote = sys.argv[2] if len(sys.argv) > 2 else game_remote(cap)
    port = int(sys.argv[3]) if len(sys.argv) > 3 else int(os.environ.get("DCUO_GAME_PORT", "20800"))
    try:
        asyncio.run(main(cap, remote, port))
    except KeyboardInterrupt:
        pass
