"""CmdInterestImpactFX (10030008) wire schema from retail serializer 140c6cfc0.

Field names remain native offsets until consumer/capture correlation proves semantics.
Entity ids and raw effect strings are excluded from representations.
"""
from dataclasses import dataclass, field
import struct
import kcodec
from interest import read_split64, split64

HEADER=bytes.fromhex('10030008')

@dataclass(frozen=True)
class ImpactFX:
    split64_9c: int=field(repr=False)
    split64_a4: int=field(repr=False)
    u32x3_b0: tuple[int,int,int]=field(repr=False)
    half_bits_c0: tuple[int,int,int]=field(repr=False)
    raw_d0: bytes=field(repr=False)
    half_ec: int=field(repr=False)
    u32_f0: int=field(repr=False)
    i32_f4: int=field(repr=False)

    def encode(self):
        if len(self.u32x3_b0)!=3 or len(self.half_bits_c0)!=3 or not isinstance(self.raw_d0,bytes) or len(self.raw_d0)>0x1000:
            raise ValueError('invalid ImpactFX field width')
        try:
            return (HEADER+split64(self.split64_9c)+split64(self.split64_a4)
                    +struct.pack('>III',*self.u32x3_b0)+struct.pack('>HHH',*self.half_bits_c0)
                    +kcodec.unsigned(len(self.raw_d0))+self.raw_d0
                    +struct.pack('>HI',self.half_ec,self.u32_f0)+kcodec.signed(self.i32_f4))
        except (struct.error,TypeError,OverflowError):
            raise ValueError('ImpactFX field out of range') from None

def read_message(data,at=0):
    if data[at:at+4]!=HEADER: raise ValueError('unexpected ImpactFX header')
    at+=4
    first,at=read_split64(data,at); second,at=read_split64(data,at)
    end=at+12
    if end>len(data): raise ValueError('truncated ImpactFX vector')
    vector=struct.unpack_from('>III',data,at); at=end
    end=at+6
    if end>len(data): raise ValueError('truncated ImpactFX half vector')
    halves=struct.unpack_from('>HHH',data,at); at=end
    n,at=kcodec.read_unsigned(data,at)
    if n>0x1000 or at+n>len(data): raise ValueError('invalid ImpactFX string')
    raw=bytes(data[at:at+n]); at+=n
    if at+6>len(data): raise ValueError('truncated ImpactFX tail')
    half,fixed=struct.unpack_from('>HI',data,at); at+=6
    signed,at=kcodec.read_signed(data,at)
    return ImpactFX(first,second,vector,halves,raw,half,fixed,signed),at

def decode(data):
    value,at=read_message(data)
    if at!=len(data): raise ValueError('trailing ImpactFX bytes')
    return value


def native_default():
    """Constructor 140d0eca0 defaults represented in wire form."""
    return ImpactFX(0xffffffffffffffff,0xffffffffffffffff,(0,0,0),(0,0,0),b'',
                    0x3c00,0xffffffff,0)


def attached(actor, asset, target=0xffffffffffffffff):
    """Immediate effect attached to a server-owned/standing rendered actor.

    Consumer140c8fc20 resolves the first entity then calls140c94680 →
    141056050. Actor-bound Fire/Rage probes render in the private client;
    world-only probes can resolve/spawn successfully while remaining invisible.
    """
    if (type(actor) is not int or not 0 <= actor < 0xffffffffffffffff
            or type(target) is not int or not 0 <= target <= 0xffffffffffffffff
            or not isinstance(asset, bytes) or not asset or len(asset) > 0x1000):
        raise ValueError('invalid actor-bound effect')
    from dataclasses import replace
    return replace(native_default(), split64_9c=actor, split64_a4=target, raw_d0=asset)
