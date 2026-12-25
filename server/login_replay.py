#!/usr/bin/env python3
"""Login server stub, replay-driven. Listens on 127.0.0.1:7775-7778 (UDP).

    server/login_replay.py captures/pcap/login-20261007-2314.pcap [REMOTE_IP]

The transport and the cipher are implemented for real. World-list and game
connect replies are generated from recovered schemas. For other replies, this replays the
messages Daybreak's login server sent after the same message type in the
given capture of my own login. The capture's session id is swapped for the
one the local client presents.

The play response's destination is rewritten to loopback. Commerce tokens
are never replayed (see BLOCKED).

Logs contain message types and lengths only. Unknown binary fields can be
account ids or tickets, so even abbreviated payloads are kept out of logs.
"""
import asyncio
import collections
import datetime
import os
import re
import struct
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "tools"))
import paths  # noqa: E402

import client_version  # noqa: E402
import dccrypt  # noqa: E402
import pcap     # noqa: E402
import recording  # noqa: E402
import soe      # noqa: E402
import udplib   # noqa: E402
import messages  # noqa: E402
import kcodec    # noqa: E402

PORTS = (7775, 7776, 7777, 7778)
LOG = os.path.join(HERE, "..", "server.log")
IDS = paths.data('data/message-ids.txt')
CLIENT_LOG = b"\x10\x86"                      # client log upload; never a trigger
BLOCKED = {bytes.fromhex("105a0006")}         # commerce token request
# The capture includes the user's final logout. Grouping replies by request
# type can attach those shutdown controls to an unrelated earlier request.
# They describe the recorded session ending, never the current local session.
CAPTURE_SHUTDOWN = {bytes.fromhex(kind) for kind in
                    ("100e0165", "10360011", "10360012")}
# Other players' chat lines from the recording are not this server's state.
RECORDED_CHAT = {bytes.fromhex("10550012")}   # CmdTranslatorUCReceivedChannelMessage
PLAY_RESPONSE = bytes.fromhex("10360019")     # CmdLSCharacterPlayResponse: addr then port
ZONE = bytes.fromhex("100e0082")              # CmdTranslatorZone: port then addr
GAME_HOST = os.environ.get("DCUO_GAME_HOST", "127.0.0.1")  # where to send the client next
GAME_PORT = int(os.environ.get("DCUO_GAME_PORT", "20800"))
REPLY_DELAY = float(os.environ.get("DCUO_REPLY_DELAY", "0"))  # delay login replies, for attaching a debugger
REPEAT_REPLAY = os.environ.get("DCUO_REPEAT_REPLAY") == "1"  # legacy flooding experiment only
PHYS_REQUEST = bytes.fromhex("100e0029")
IPV4 = re.compile(rb"\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}")


def _addr_field(reply):
    """Return (prefix_index, ip_start, ip_end) for a length-prefixed IPv4 string, or None."""
    m = IPV4.search(reply)
    if not m:
        return None
    start, end = m.start(), m.end()
    if start >= 1 and reply[start - 1] == 0x10 | (end - start):
        return start - 1, start, end
    return None


def hide_paid_offers(reply):
    """Private server: no paid character advancement. LoginResponse +394 (12 u32s) is the
    list the client copies into its advance/skip offers (140c7c39e, at most 12); empty it so
    the paid "Skip to ..." choices have nothing to offer. DCUO_PAID_OFFERS=1 keeps them."""
    if reply[:4] != bytes.fromhex('10360002') or os.environ.get('DCUO_PAID_OFFERS') == '1':
        return reply
    try:
        import dataclasses
        import login_response
        message = login_response.decode(reply)
        return login_response.encode(dataclasses.replace(message, vector_394=()))
    except Exception as error:      # unknown layout: leave it alone
        log(f'    login response not rewritten ({error})')
        return reply


def redirect_play(reply):
    """CmdLSCharacterPlayResponse: <addr string><u16 port>. Point it at GAME_HOST:GAME_PORT."""
    if reply[:4] != PLAY_RESPONSE:
        return reply
    f = _addr_field(reply)
    if not f or f[2] + 2 > len(reply):
        log("    play response address not in expected framing — unchanged")
        return reply
    pfx, s, e = f
    old = f"{reply[s:e].decode()}:{struct.unpack('>H', reply[e:e+2])[0]}"
    host = GAME_HOST.encode()
    reply = reply[:pfx] + bytes([0x10 | len(host)]) + host + struct.pack(">H", GAME_PORT) + reply[e + 2:]
    log(f"    redirected play target {old} -> {GAME_HOST}:{GAME_PORT}")
    return reply


def zone_redirect(host, port):
    """Make a CmdTranslatorZone rewriter: <u16 port><addr string>. Point it at host:port."""
    def rewrite(reply):
        if reply[:4] != ZONE:
            return reply
        f = _addr_field(reply)
        if not f or f[0] < 2:
            return reply
        pfx, s, e = f
        old = f"{reply[s:e].decode()}:{struct.unpack('>H', reply[pfx-2:pfx])[0]}"
        h = host.encode()
        reply = (reply[:pfx - 2] + struct.pack(">H", port) + bytes([0x10 | len(h)]) + h + reply[e:])
        log(f"    redirected zone/interest target {old} -> {host}:{port}")
        return reply
    return rewrite


def names():
    """Load id -> message name from data/message-ids.txt (recovered from the client)."""
    out = {}
    try:
        with open(IDS) as source:
            for line in source:
                hid, _, name = line.strip().partition(" ")
                if name:
                    out[bytes.fromhex(hid)] = name
    except OSError:
        pass
    return out


NAMES = names()


def name_of(kind):
    """A readable label for a 4-byte message type, e.g. '10 36 00 04 CmdLSCharacterListResponse'."""
    label = NAMES.get(kind)
    return f"{kind.hex(' ')}" + (f" {label}" if label else "")


def log(text):
    stamp = datetime.datetime.now().strftime("%H:%M:%S.%f")[:-3]
    line = f"[{stamp}] {text}"
    print(line, flush=True)
    if not paths.RELEASED:
        with open(LOG, "a") as f:
            f.write(line + "\n")


def pad(plain):
    n = 16 - len(plain) % 16
    return plain + bytes(n - 1) + bytes([n])


def login_remote(path):
    """The login-server address in the capture: busiest peer on ports 7775-7778."""
    seen = collections.Counter()
    for _, proto, src, sport, _, _, _ in pcap.packets(path):
        if proto == "udp" and sport in PORTS:
            seen[src] += 1
    if not seen:
        sys.exit("no login-server traffic in that capture")
    return seen.most_common(1)[0][0]


def flow(path, remote):
    """Decrypted application messages of one captured peer, in order: (direction, plaintext)."""
    if str(path).endswith(".dcuorec.gz"):
        return recording.connection(paths.resolve(path), remote)
    _, _, chans = soe.reassemble(path, remote)
    out = []
    for _, direction, cipher in soe.merged(chans):
        plain = soe.plain(cipher)
        if plain is not None:
            out.append((direction, plain))
    return out


def exchanges_from(messages_in_order):
    """{request type: [(request, [replies that belong to it]) per occurrence]}.

    A reply whose header is a recorded request's id + 1 (or the same id) goes
    to the latest occurrence of that request, even when the client sent other
    things before it arrived. Anything else is a server push and is attributed
    to the latest client message that is not a log upload. Captured shutdown
    controls are dropped; modelled replies are rebuilt.
    """
    out, latest, by_kind = collections.OrderedDict(), None, {}
    for direction, plain in messages_in_order:
        head = plain[:4]
        if direction == "C>S":
            if plain[:2] == CLIENT_LOG:
                continue
            latest = by_kind[head] = []
            out.setdefault(head, []).append((plain, latest))
        elif latest is not None and head not in CAPTURE_SHUTDOWN and head not in RECORDED_CHAT:
            request = head[:2] + ((int.from_bytes(head[2:], "big") - 1) & 0xffff).to_bytes(2, "big")
            target = by_kind.get(request, by_kind.get(head, latest))
            # Use only the captured header/ordering for a modelled response.
            # Its captured body is discarded; all fields come from our model.
            builder = messages.BUILDERS.get(head)
            target.append(builder(plain) if builder else plain)
    return out


def script_from(exchanges):
    """{request type: every reply of every occurrence, in capture order}."""
    return collections.OrderedDict(
        (kind, [r for _, replies in occ for r in replies]) for kind, occ in exchanges.items())


def load_exchanges(path, remote):
    return exchanges_from(flow(path, remote))


def load_script(path, remote):
    """{client message type (4 bytes): [server plaintext messages that followed]}"""
    return script_from(load_exchanges(path, remote))


def paired_header(kind):
    """Header of the response conventionally paired with a request: id + 1."""
    return kind[:2] + ((int.from_bytes(kind[2:], "big") + 1) & 0xffff).to_bytes(2, "big")


def paired_replies(occurrences, request):
    """Replies to send for a REPEATED request, or None.

    Only the paired response (id + 1, or the request's own id) is ever
    repeated; the rest of a bucket is recorded session stream and is sent
    once. An exact request match picks that occurrence; a bodyless request
    may reuse the first paired response.
    """
    pair = (paired_header(request[:4]), request[:4])

    def hits(replies):
        return list(dict.fromkeys(r for r in replies if r[:4] in pair))   # identical answers once

    for recorded, replies in occurrences:
        if recorded == request and hits(replies):
            return hits(replies)
    if len(request) == 4:
        for _, replies in occurrences:
            if hits(replies):
                return hits(replies)[:1]
    return None


class Scope:
    """The part of a capture that serves one phase of a session (e.g. one zone)."""

    def __init__(self, exchanges):
        self.exchanges = exchanges
        self.script = script_from(exchanges)


class Server(asyncio.DatagramProtocol):
    def __init__(self, port, script, known, rewriters=(), exchanges=None, handlers=None,
                 on_connect=None, sequential=(), live_sid=None, on_reply=None, on_tick=None,
                 on_generated_reply=None):
        self.port, self.script, self.known = port, script, known
        self.rewriters = tuple(rewriters)   # functions reply_bytes -> reply_bytes
        self.exchanges = exchanges or {}    # per-occurrence pairs, for repeated requests
        # {request type: fn(conn, request, bucket) -> list of replies, or None
        # to fall through}. bucket is the captured batch on the first
        # occurrence for this connection and None on repeats.
        self.handlers = handlers or {}
        # on_connect(conn) may set conn.scope (a Scope): that connection is then
        # served from the scope's script; the whole capture stays a fallback for
        # paired responses only.
        self.on_connect = on_connect
        self.on_reply = on_reply  # optional connection-aware reply builder/filter
        self.on_tick = on_tick    # optional conn -> iterable of generated pushes
        self.on_generated_reply = on_generated_reply
        # Message groups (2-byte prefixes) that are conversations: the n-th
        # request of a type gets the replies recorded for its n-th occurrence
        # in the whole capture, instead of one merged batch.
        self.sequential = {bytes(g) for g in sequential}
        # The session id inside this capture's replies; a caller that knows it
        # (from the recorded login request) passes it, else the first on file.
        self.live_sid = live_sid or next((v for n, v in known if n == "sessionid"), None)
        self.conns, self.local_sid = {}, {}

    def connection_made(self, transport):
        self.transport = transport

    def datagram_received(self, data, addr):
        conn = self.conns.get(addr)
        connect = udplib.parse_connect(data)
        if connect:
            version, code, max_raw, text = connect
            if conn is None or conn.connect_code != code:
                log(f":{self.port} connect from {addr[0]}:{addr[1]} version={version} "
                    f"maxRaw={max_raw} string={len(text)} bytes")
                conn = udplib.Connection(lambda pkt, a=addr: self.transport.sendto(pkt, a),
                                         code, self.on_message, self.on_close)
                conn.addr = addr
                conn.replay_served = collections.Counter()
                conn.frame_anchor = None
                conn.scope = None
                conn.step = collections.Counter()
                if self.on_connect:
                    self.on_connect(conn)
                self.drop_superseded(conn.started)
                self.conns[addr] = conn
            conn.confirm()
        elif conn is not None:
            conn.handle(data)

    def drop_superseded(self, now):
        # A killed client never sends a terminate. Its connection would stay
        # first in the tick order and consume pushes meant for the new one.
        for addr, old in list(self.conns.items()):
            if now - old.last_received > udplib.SUPERSEDE_IDLE:
                log(f":{self.port} dropped silent connection superseded by a new connect")
                old.closed = True
                self.conns.pop(addr, None)
                self.local_sid.pop(addr, None)

    def on_close(self, conn, reason):
        log(f":{self.port} client terminated the connection, reason {reason}")
        log(f"    transport sent={conn.sent} received={conn.received} "
            f"queued={len(conn.out_queue)} unacked={len(conn.unacked)} "
            f"out_sequence={conn.out_seq} in_sequence={conn.in_next}")
        self.conns.pop(conn.addr, None)
        self.local_sid.pop(conn.addr, None)

    def on_message(self, conn, cipher):
        if len(cipher) % 16:
            log(f"C>S {len(cipher)} bytes, not block-aligned")
            return
        plain = soe.plain(cipher)
        if plain is None:
            log(f"C>S {len(cipher)} bytes, bad padding after decrypt")
            return
        plain = client_version.incoming(plain)
        kind = plain[:4]
        log(f"C>S {name_of(kind)} len={len(plain)}")
        if kind == bytes.fromhex("10360001") and len(plain) > 10:
            self.local_sid[conn.addr] = plain[10:10 + plain[9]]
        if kind[:2] == CLIENT_LOG:
            return
        if kind in BLOCKED:
            log(f"    not answered on purpose ({name_of(kind)} is on the blocked list)")
            return
        scope = getattr(conn, "scope", None)
        script = scope.script if scope else self.script
        local = scope.exchanges if scope else self.exchanges
        first = not conn.replay_served[kind] or REPEAT_REPLAY
        replies = script.get(kind)
        handler = self.handlers.get(kind)
        if handler is not None:
            handled = handler(conn, plain, replies if first else None)
            if handled is not None:
                conn.replay_served[kind] += 1
                for reply in handled:
                    self.send_reply(conn, reply, generated=True)
                return
        if kind[:2] in self.sequential and kind in self.exchanges:
            recorded = self.exchanges[kind]
            step = getattr(conn, "step", None)
            index = min(step[kind], len(recorded) - 1) if step is not None else 0
            if step is not None:
                step[kind] += 1
            log(f"    conversation step {index + 1}/{len(recorded)} for this request type")
            for reply in recorded[index][1]:
                self.send_reply(conn, reply)
            return
        if replies is None or not first:
            if kind == PHYS_REQUEST and conn.frame_anchor is not None and replies is not None:
                base, started, flag = conn.frame_anchor
                # 30 Hz is an initial local simulation-clock choice; semantic
                # agreement with generated entity movement is still pending.
                ticks = int((time.monotonic() - started) * 30)
                frame = ((base + ticks + (1 << 31)) & 0xffffffff) - (1 << 31)
                self.send_reply(conn, messages.physics_frame_response(frame, flag), generated=True)
                return
            again = paired_replies(local.get(kind, ()), plain)
            if again is None and scope:
                again = paired_replies(self.exchanges.get(kind, ()), plain)
            if again is not None:
                log("    repeated request; replaying its paired response only")
                for reply in again:
                    self.send_reply(conn, reply)
            elif replies is None:
                # Unknown bytes may contain private identifiers. Length/type
                # metadata above is sufficient for persistent runtime logs.
                log("    no reply known for this message type")
            else:
                log("    captured batch already queued; suppressing repeat")
            return
        conn.replay_served[kind] += 1

        def send_all():
            if conn.closed:
                return
            for reply in replies:
                self.send_reply(conn, reply)

        # REPLY_DELAY holds app replies (not the transport) so a debugger can be
        # attached before a message is parsed; keep-alives/acks keep flowing.
        if REPLY_DELAY and kind == bytes.fromhex("10360001"):
            log(f"    delaying replies {REPLY_DELAY}s (debug window)")
            asyncio.get_event_loop().call_later(REPLY_DELAY, send_all)
        else:
            send_all()

    def send_reply(self, conn, reply, *, generated=False):
        rewrite = self.on_generated_reply if generated and self.on_generated_reply is not None else self.on_reply
        if rewrite is not None:
            reply = rewrite(conn, reply)
            if reply is None:
                return
        r = self.localise(conn, reply)
        for rewrite in self.rewriters:
            r = rewrite(r)
        if r[:4] == messages.PHYS_FRAME_RESPONSE and not generated:
            frame, at = kcodec.read_signed(r, 4)
            if at + 1 != len(r):
                raise ValueError("unexpected physics-frame response layout")
            conn.frame_anchor = (frame, time.monotonic(), r[at])
        source = " generated" if generated or r[:4] in messages.BUILDERS else ""
        log(f"S>C {name_of(r[:4])} len={len(r)}{source}")
        r = client_version.outgoing(r)
        if r is None:
            log("    left out: this version of the game reads it differently")
            return
        conn.send(dccrypt.encrypt(pad(r)))

    def localise(self, conn, reply):
        local = self.local_sid.get(conn.addr)
        if self.live_sid and local and len(local) == len(self.live_sid):
            reply = reply.replace(self.live_sid, local)
        return reply

    def tick(self):
        for conn in list(self.conns.values()):
            conn.tick()
            if self.on_tick is not None and not conn.closed:
                for reply in self.on_tick(conn) or ():
                    self.send_reply(conn, reply, generated=True)
        self.poll_inject()

    def poll_inject(self):
        """Send crafted messages dropped into captures/data/inject-<port>.hex.

        A probing aid for the local client only: one plaintext message in hex
        per line (blank lines and # comments ignored). The file is consumed.
        """
        path = os.path.join(HERE, "..", "captures", "data", f"inject-{self.port}.hex")
        if not os.path.exists(path):
            return
        with open(path) as f:
            lines = [ln.split("#")[0].strip() for ln in f]
        os.remove(path)
        for line in filter(None, lines):
            try:
                message = bytes.fromhex(line)
            except ValueError:
                log(f"    inject: not hex, skipped ({len(line)} chars)")
                continue
            for conn in list(self.conns.values()):
                log(f"    inject -> {conn.addr[1]}")
                self.send_reply(conn, message, generated=True)


def recorded_session_id(messages_in_order):
    """The session id in a capture's own login request (16 bytes at offset 10)."""
    for direction, plain in messages_in_order:
        if direction == "C>S" and plain[:4] == bytes.fromhex("10360001") and len(plain) > 10:
            return plain[10:10 + plain[9]]
    return None


async def main(path, remote):
    script = load_script(path, remote)
    live_sid = recorded_session_id(flow(path, remote))
    known = pcap.secrets()
    log(f"script from {os.path.basename(path)} ({remote}): " + ", ".join(
        f"{k.hex()}->{len(v)}" for k, v in script.items()))
    loop = asyncio.get_running_loop()
    servers = []
    selection = None
    if os.environ.get('DCUO_OWNED_CHARACTER') == '1':
        import player_state
        import owned_character
        import creation
        if not os.environ.get('DCUO_PLAYER_DB'):
            raise ValueError('owned character selection requires DCUO_PLAYER_DB')
        tables = os.environ.get('DCUO_CREATION_DATA', paths.data('captures/dumps/live-create-data.bin'))
        data = None
        if os.path.exists(tables):
            data = getattr(creation, os.environ.get('DCUO_UNLOCK', 'unlock'))(open(tables, 'rb').read())
            # DCUO_CLASSIC_CREATOR=1: the client runs the old creator
            # (tools/classic_creator.py), whose text boxes are not HTML.
            # DCUO_HOPE_POWER=1: the custom Hope power set (Blue Lantern concept) in the creator
            import hope_power
            if hope_power.enabled():
                data = hope_power.with_creator_row(data)
            if os.environ.get('DCUO_CLASSIC_CREATOR') == '1':
                data = creation.plain_text(data)
        selection = owned_character.Selection(
            player_state.Store(os.environ['DCUO_PLAYER_DB']), log, data,
            script.get(bytes.fromhex('10360030'), ()))
        log('experimental generated local character selection enabled')
    for port in PORTS:
        _, proto = await loop.create_datagram_endpoint(
            lambda p=port: Server(p, script, known, rewriters=[redirect_play], live_sid=live_sid,
                                 on_reply=selection.on_reply if selection else None,
                                 handlers=selection.handlers() if selection else None),
            local_addr=(os.environ.get("DCUO_BIND", "127.0.0.1"), port))
        servers.append(proto)
    log(f"listening on 127.0.0.1 UDP {', '.join(map(str, PORTS))}; "
        f"play redirect -> {GAME_HOST}:{GAME_PORT}")
    while True:
        await asyncio.sleep(0.1)
        for s in servers:
            s.tick()


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    capture = sys.argv[1]
    try:
        asyncio.run(main(capture, sys.argv[2] if len(sys.argv) > 2 else login_remote(capture)))
    except KeyboardInterrupt:
        pass
