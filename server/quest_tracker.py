#!/usr/bin/env python3
"""Quest/objective tracker codec: AS-stream interface 54 on the player entity.

Wire layout (2026-10-01 client, all multi-byte fixed fields big-endian):

  payload  = u8 changed_property_count, then per property:
             u8 property_index, ReplicatedMap change envelope
  envelope = u16 change_count, u16 sequence, then per change:
             u32 length (includes the type byte), u8 type, payload
             (FUN_14119b740 / FUN_14119fb00; tools/property_variant.py)
  map change types: 3 set  = u64 key, u16 runtime value type, value
                    4 erase = u64 key,  5 clear,  6 reset sequence,
                    1 replace-all (kept opaque, never observed)
  property 0 = the instance/quest title: one bare Conditional (no map
             envelope): u8, u8, signed, text, u8 has_ext [ext]. Observed once
             per instance entry ("Gorilla Grodd's Lab", live-steam-20261016-0232,
             25 bytes, round-trips exactly); decoded as {'index': 0, 'title': rec}.
  property 1 = map<u64 id, Objective>   (value type 50)
  property 2 = map<u64 id, Target>      (value type 52)

The value is built by factory FUN_1411f9770 (switch on the u16 type) and read
through vtable slot +0x40 -> +0x48:
  type 50 vtable 141da4190 -> FUN_1411f84d0   (Objective)
  type 52 vtable 141da3be0 -> FUN_1411af9f0   (Target / waypoint marker)

Objective (FUN_1411f84d0), observed: category always 2, flag always 1, progress/goal
count steps (0/1 .. 2/3), completed == progress >= goal:
  u8 +0, u8 +1, signed i32 +4, text (bounded string, max 0x1000), u8 has_ext
  [has_ext: u64 +24, string map +2c (FUN_141202eb0)],
  u32 progress (+54), u32 goal (+58), u8 flag (+5c), signed i32 (+60)
The leading "u8, u8, signed, text, has_ext[, ext]" run is the same
"Conditional" (FUN_1411ba3e0) that zone.py/character.py decode.

Target (FUN_1411af9f0):
  u32 +0, u32 +4, u8 +8, u8 +9, signed i32 +c, text, u8 has_ext [ext],
  3 x f32 position (+60..+68), [+6c zeroed locally], f32 +70, f32 +74,
  u8 +78
  Observed: u32_0 = zone/owner key (constant per area), u32_4 = target entity
  key (equals the map key), f_74 = 10000.0 / 1e6 (constructor default 10000.0),
  f_70 = 0.0 or 1.0 (constructor default 1.0).

Anything not a type-50/52 value (or with an unknown change type) stays raw.
"""
import os
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [HERE, os.path.join(HERE, '..', 'server')]
import kcodec  # noqa: E402

OBJECTIVE_TYPE = 50
TARGET_TYPE = 52
STRING_LIMIT = 0x1000
MAP_LIMIT = 0x100          # client cap on the extension parameter map


class _R:
    def __init__(self, data, at=0, end=None):
        self.d, self.at, self.end = data, at, len(data) if end is None else end

    def take(self, n):
        if n < 0 or self.at + n > self.end:
            raise ValueError('truncated quest tracker data')
        out = self.d[self.at:self.at + n]
        self.at += n
        return out

    def fixed(self, fmt):
        v = struct.unpack('>' + fmt, self.take(struct.calcsize('>' + fmt)))
        return v[0] if len(v) == 1 else v

    def unsigned(self):
        v, self.at = kcodec.read_unsigned(self.d[:self.end], self.at)
        return v

    def signed(self):
        v, self.at = kcodec.read_signed(self.d[:self.end], self.at)
        return v

    def text(self):
        n = self.unsigned()
        if n > STRING_LIMIT:
            raise ValueError('quest text exceeds bound')
        return self.take(n)

    def rest(self):
        return self.take(self.end - self.at)


def _text(b):
    if len(b) > STRING_LIMIT:
        raise ValueError('quest text exceeds bound')
    return kcodec.unsigned(len(b)) + b


def _pack(fmt, *v):
    return struct.pack('>' + fmt, *v)


# -- extension (conditional tail): u64 + string map -------------------------

def _read_ext(r):
    ref = r.fixed('Q')
    count = r.unsigned()
    if count > MAP_LIMIT:
        raise ValueError('extension map exceeds bound')
    entries = []
    for _ in range(count):
        entries.append({'key': r.text(), 'value': r.text(), 'u8_5d': r.fixed('B'),
                        'u32_50': r.fixed('I'), 'i32_54': r.signed(),
                        'i32_58': r.signed(), 'u8_5c': r.fixed('B')})
    return {'ref_u64': ref, 'params': entries}


def _write_ext(e):
    out = _pack('Q', e['ref_u64']) + kcodec.unsigned(len(e['params']))
    for p in e['params']:
        out += (_text(p['key']) + _text(p['value']) + _pack('BI', p['u8_5d'], p['u32_50'])
                + kcodec.signed(p['i32_54']) + kcodec.signed(p['i32_58'])
                + _pack('B', p['u8_5c']))
    return out


# -- value records -----------------------------------------------------------

def _read_conditional(r):
    rec = {'u8_0': r.fixed('B'), 'u8_1': r.fixed('B'), 'category': r.signed(),
           'text': r.text()}
    has_ext = r.fixed('B')
    rec['has_ext'] = has_ext
    rec['ext'] = _read_ext(r) if has_ext else None
    return rec


def _write_conditional(rec):
    if bool(rec['has_ext']) != (rec['ext'] is not None):
        raise ValueError('inconsistent title extension')
    return (_pack('BB', rec['u8_0'], rec['u8_1']) + kcodec.signed(rec['category'])
            + _text(rec['text']) + _pack('B', rec['has_ext'])
            + (_write_ext(rec['ext']) if rec['has_ext'] else b''))


TITLE_PROPERTY = 0


def _read_objective(r):
    rec = {'u8_0': r.fixed('B'), 'u8_1': r.fixed('B'), 'category': r.signed(),
           'text': r.text()}
    has_ext = r.fixed('B')
    rec['has_ext'] = has_ext
    rec['ext'] = _read_ext(r) if has_ext else None
    rec['progress'] = r.fixed('I')
    rec['goal'] = r.fixed('I')
    rec['flag'] = r.fixed('B')
    rec['tail_signed'] = r.signed()
    rec['completed'] = rec['goal'] != 0 and rec['progress'] >= rec['goal']
    return rec


def _write_objective(rec):
    has_ext = rec['has_ext']
    if bool(has_ext) != (rec['ext'] is not None):
        raise ValueError('inconsistent objective extension')
    return (_pack('BB', rec['u8_0'], rec['u8_1']) + kcodec.signed(rec['category'])
            + _text(rec['text']) + _pack('B', has_ext)
            + (_write_ext(rec['ext']) if has_ext else b'')
            + _pack('II', rec['progress'], rec['goal']) + _pack('B', rec['flag'])
            + kcodec.signed(rec['tail_signed']))


def _read_target(r):
    rec = {'u32_0': r.fixed('I'), 'u32_4': r.fixed('I'), 'u8_8': r.fixed('B'),
           'u8_9': r.fixed('B'), 'i32_c': r.signed(), 'text': r.text()}
    has_ext = r.fixed('B')
    rec['has_ext'] = has_ext
    rec['ext'] = _read_ext(r) if has_ext else None
    rec['position'] = r.fixed('fff')
    rec['f_70'] = r.fixed('f')
    rec['f_74'] = r.fixed('f')
    rec['u8_78'] = r.fixed('B')
    return rec


def _write_target(rec):
    has_ext = rec['has_ext']
    if bool(has_ext) != (rec['ext'] is not None):
        raise ValueError('inconsistent target extension')
    return (_pack('IIBB', rec['u32_0'], rec['u32_4'], rec['u8_8'], rec['u8_9'])
            + kcodec.signed(rec['i32_c']) + _text(rec['text']) + _pack('B', has_ext)
            + (_write_ext(rec['ext']) if has_ext else b'')
            + _pack('fff', *rec['position']) + _pack('ffB', rec['f_70'], rec['f_74'],
                                                    rec['u8_78']))


_VALUE_TYPES = {OBJECTIVE_TYPE: (_read_objective, _write_objective),
                TARGET_TYPE: (_read_target, _write_target)}
PROPERTY_VALUE_TYPE = {1: OBJECTIVE_TYPE, 2: TARGET_TYPE}


# -- map changes / properties ---------------------------------------------------

def _decode_change(ctype, payload):
    ch = {'type': ctype}
    if ctype == 3 and len(payload) >= 10:
        r = _R(payload)
        key, vtype = r.fixed('Q'), r.fixed('H')
        ch.update(key=key, value_type=vtype)
        codec = _VALUE_TYPES.get(vtype)
        if codec is not None:
            try:
                ch['value'] = codec[0](r)
                if r.at != r.end:
                    raise ValueError('trailing bytes in value')
                return ch
            except (ValueError, struct.error):
                r.at = 10
        ch['raw_value'] = r.rest()
    elif ctype == 4 and len(payload) == 8:
        ch['key'] = struct.unpack('>Q', payload)[0]
    else:
        ch['raw'] = bytes(payload)
    return ch


def _encode_change(ch):
    t = ch['type']
    if 'raw' in ch:
        payload = ch['raw']
    elif t == 4:
        payload = _pack('Q', ch['key'])
    elif t == 3:
        payload = _pack('QH', ch['key'], ch['value_type'])
        payload += (_VALUE_TYPES[ch['value_type']][1](ch['value']) if 'value' in ch
                    else ch['raw_value'])
    elif t in (5, 6):
        payload = b''
    else:
        raise ValueError('cannot encode change')
    return _pack('IB', len(payload) + 1, t) + payload


def decode(payload):
    """Parse an interface-54 payload into plain dicts (see module docstring)."""
    data = bytes(payload)
    r = _R(data)
    count = r.fixed('B')
    props = []
    for i in range(count):
        index = r.fixed('B')
        if index == TITLE_PROPERTY:
            props.append({'index': index, 'title': _read_conditional(r)})
            continue
        if index not in PROPERTY_VALUE_TYPE:
            # Unknown property: its size is unknowable here; keep the rest raw.
            props.append({'index': index, 'raw': r.rest()})
            break
        n, seq = r.fixed('HH')
        changes = []
        for _ in range(n):
            length = r.fixed('I')
            if length == 0:
                raise ValueError('change length excludes type byte')
            body = r.take(length)
            changes.append(_decode_change(body[0], body[1:]))
        props.append({'index': index, 'sequence': seq, 'changes': changes})
    if r.at != r.end:
        raise ValueError('trailing bytes after properties')
    return {'properties': props}


def encode(msg):
    """Inverse of decode(): dict -> interface-54 payload bytes."""
    props = msg['properties']
    out = _pack('B', len(props))
    for p in props:
        out += _pack('B', p['index'])
        if 'title' in p:
            out += _write_conditional(p['title'])
            continue
        if 'raw' in p:
            out += p['raw']
            continue
        out += _pack('HH', len(p['changes']), p['sequence'])
        out += b''.join(_encode_change(c) for c in p['changes'])
    return out


# -- authoring helpers -----------------------------------------------------------

def objective(text, *, progress=0, goal=1, category=2, flag=1):
    """A new Objective value record (what retail sends for a fresh objective)."""
    if isinstance(text, str):
        text = text.encode()
    return {'u8_0': 0, 'u8_1': 0, 'category': category, 'text': text, 'has_ext': 0,
            'ext': None, 'progress': progress, 'goal': goal, 'flag': flag,
            'tail_signed': 0, 'completed': goal != 0 and progress >= goal}


def target(position, *, owner=0, key_ref=0, category=2):
    return {'u32_0': owner, 'u32_4': key_ref, 'u8_8': 0, 'u8_9': 0, 'i32_c': category,
            'text': b'', 'has_ext': 0, 'ext': None, 'position': tuple(position),
            'f_70': 0.0, 'f_74': 10000.0, 'u8_78': 0}


def set_objective(key, rec, sequence=0):
    ch = {'type': 3, 'key': key, 'value_type': OBJECTIVE_TYPE, 'value': rec}
    return {'index': 1, 'sequence': sequence, 'changes': [ch]}


def payload_for(*props):
    return encode({'properties': list(props)})


# -- self-check against every recording ------------------------------------------------

def recorded_payloads():
    import glob
    import collections
    import as_stream
    import interest
    import pcap
    import soe
    from live_capture import GrowingFlow
    root = os.path.join(HERE, '..')
    for cap in sorted(glob.glob(os.path.join(root, 'captures', 'live-*.pcap'))):
        if 'smoke' in cap or 'dns' in cap:
            continue
        peers = collections.Counter()
        try:
            for p in pcap.packets(cap):
                peers[(p[2], p[3])] += 1
        except BaseException:
            continue
        for (ip, port), n in sorted(peers.items()):
            if n < 200 or ip.startswith(('192.168.', '10.', '127.')):
                continue
            try:
                flow = GrowingFlow(cap, f'{ip}:{port}')
            except BaseException:
                continue
            for ts, cipher in flow.chans['S>C'].messages:
                w = soe.plain(cipher)
                if w is None or w[:4] not in (as_stream.DATA, interest.DATA):
                    continue
                try:
                    m = (as_stream.decode(w) if w[:4] == as_stream.DATA
                         else interest.read_command(w)[0])
                except BaseException:
                    continue
                if getattr(m, 'interface_id', None) == 54:
                    yield os.path.basename(cap), f'{ip}:{port}', ts, bytes(m.payload)


def _show(msg):
    for p in msg['properties']:
        for c in p.get('changes', ()):
            v = c.get('value')
            if c['type'] == 3 and c['value_type'] == OBJECTIVE_TYPE:
                print(f"  prop{p['index']} SET key={c['key']} {v['text'].decode()!r} "
                      f"{v['progress']}/{v['goal']} completed={v['completed']} "
                      f"category={v['category']} flag={v['flag']} u8_0/1={v['u8_0']},{v['u8_1']}")
            elif c['type'] == 3 and c['value_type'] == TARGET_TYPE:
                print(f"  prop{p['index']} SET key={c['key']:#x} target u32_0={v['u32_0']:#x} "
                      f"u32_4={v['u32_4']:#x} pos={tuple(round(f, 1) for f in v['position'])}")
            elif c['type'] == 4:
                print(f"  prop{p['index']} ERASE key={c['key']:#x}")
            else:
                print(f"  prop{p['index']} change type {c['type']} opaque")


if __name__ == '__main__':
    import collections
    per = collections.OrderedDict()
    seen, shown = set(), 0
    for cap, peer, ts, payload in recorded_payloads():
        ok = False
        try:
            msg = decode(payload)
            ok = encode(msg) == payload
        except Exception as e:
            print('FAIL', cap, peer, payload[:20].hex(), e)
            msg = None
        stat = per.setdefault(cap, [0, 0])
        stat[0] += ok
        stat[1] += 1
        if ok and payload not in seen:
            seen.add(payload)
            if shown < 12:
                print(f'{cap} t={ts:.1f}')
                _show(msg)
                shown += 1
    for cap, (good, n) in per.items():
        print(f'{cap}: {good}/{n} round-trip exact')
    good = sum(g for g, _ in per.values())
    n = sum(t for _, t in per.values())
    print(f'{good}/{n} round-trip exact ({len(seen)} distinct payloads)')
    sys.exit(0 if good == n else 1)
