"""CmdTranslatorPlayerInspectRequest/Response (100e0072 / 100e0073).

Response serializer 140d23120: nested appearance (140b885e0), a u16-keyed
item map (140d22d80, item body 1411f2e00), two fixed u32, a bounded string
and an asset reference. The client asks for it when Inventory or Style
opens; without a reply the character preview stays blank.
"""
from dataclasses import dataclass, field

import character as W
import cast_items

REQUEST = bytes.fromhex('100e0072')
RESPONSE = bytes.fromhex('100e0073')


@dataclass(frozen=True)
class PlayerInspectResponse(W.WireModel):
    appearance: W.Appearance = field(default=W.Appearance(), repr=False)
    items_1a4: tuple = field(default=(), repr=False)       # (slot u16, item)
    u32_1cc: int = field(default=0, repr=False)
    u32_1d0: int = field(default=0, repr=False)
    raw_1d4: bytes = field(default=b'', repr=False)
    asset_1f0: W.AssetReference = field(default=W.AssetReference(), repr=False)

    def encode(self):
        return RESPONSE + W._write_model(self)


W.SCHEMAS[PlayerInspectResponse] = (
    ('appearance', W.Appearance), ('items_1a4', W.M('H', cast_items.StarterItem)),
    ('u32_1cc', 'I'), ('u32_1d0', 'I'), ('raw_1d4', 'string'), ('asset_1f0', W.AssetReference))


def decode(data):
    return W._read_message(data, RESPONSE, PlayerInspectResponse)
