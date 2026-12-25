"""Trait-power and static-cache query framing recovered from the retail client.

100e0220 is an empty request (140eca620, vtable141d87168).
100e0221 is u32 -> u32-set (140d467d0 -> 140c28400).
10630000 is request-correlation u64 -> u32-set (1410f2260 -> 1410f1eb0).
Every static response echoes one request token at bytes4:12. Tokens vary
within a definition category and must not be treated as cache type ids.
No arbitrary power source argument is assumed for the empty request.
"""
from dataclasses import dataclass,field
import character as W

POWER_REQUEST=bytes.fromhex('100e0220')
POWER_RESPONSE=bytes.fromhex('100e0221')
STATIC_REQUEST=bytes.fromhex('10630000')

@dataclass(frozen=True)
class PowerAbilities(W.WireModel):
    entries:tuple=field(default=(),repr=False)
    def encode(self):return POWER_RESPONSE+W._write_model(self)

@dataclass(frozen=True)
class StaticRequest(W.WireModel):
    entries:tuple=field(default=(),repr=False)
    def encode(self):return STATIC_REQUEST+W._write_model(self)

W.SCHEMAS[PowerAbilities]=(('entries',W.M('I',W.V('I'))),)
W.SCHEMAS[StaticRequest]=(('entries',W.M('Q',W.V('I'))),)

def read_power_abilities(data):return W._read_message(data,POWER_RESPONSE,PowerAbilities)
def read_static_request(data):return W._read_message(data,STATIC_REQUEST,StaticRequest)
