"""Known framing for the two additional components needed to send casts.

Native constructors 14108e1d0/141098840 establish interfaces 9 and 22.
Nested inventory/stat values remain opaque; these schemas permit bounded
property investigations without guessing byte offsets or logging values.
"""
import avatar_components as A
import components
from property_variant import Change, Changes
import struct

A.SCHEMAS.update({
    9: {0: 'vector', 1: 'map'},
    22: {0: 'u8', **{i: 'raw_u16' for i in range(1, 4)},
         **{i: 'fixed_u64' for i in range(4, 7)},
         **{i: 'vector' for i in range(7, 19)}, 19: 'map'},
})


def subset(interface, payload, indices):
    if interface not in (9, 22):
        raise ValueError('unsupported cast investigation interface')
    model = A.decode(interface, payload)
    indices = frozenset(indices)
    if not indices <= A.SCHEMAS[interface].keys():
        raise ValueError('unsupported cast investigation property')
    return A.AvatarComponent(interface, tuple(p for p in model.properties if p.index in indices)).encode()


def known_component(identifiers):
    """Authored interface9/property0 vector of runtime7 content identifiers.

    Forty of the fresh Fire character's forty-four entries also occur in its
    known-ability list. Gameplay semantics beyond that correlation need tests.
    """
    ids = sorted(set(identifiers))
    if len(ids) > 0xffff or any(type(v) is not int or not 0 <= v <= 0xffffffff for v in ids):
        raise ValueError('invalid known cast identifiers')
    body = struct.pack('>H', len(ids)) + b''.join(struct.pack('>HI', 7, value) for value in ids)
    return A.AvatarComponent(9, (components.Property(0,
        A.OpaqueChanges('vector', Changes(0, (Change(1, body),)))),)).encode()
