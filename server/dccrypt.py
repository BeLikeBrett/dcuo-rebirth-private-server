#!/usr/bin/env python3
"""Application-layer cipher of the 2026-10-01 client: AES-256-ECB, constant key.

The key is not stored in this repository. It is read from the client binary
copy in bin/ (git-ignored): 32 ASCII bytes in .rdata at file offset 0x1be2248
(VA 0x141be3a48), right after the string "Encryption[state=%s key=%s]".
How it was found is in docs/findings.md.
"""
import os

from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes

HERE = os.path.dirname(os.path.abspath(__file__))
BINARY = os.path.join(HERE, "..", "bin", "DCGAME-win64-20261001.exe")
LABEL, KEY_LEN = b"Encryption[state=%s key=%s]", 32     # the game keeps its key right after this text
_key = None


def key():
    global _key
    if _key is None:
        with open(os.environ.get("DCUO_GAME_EXE") or BINARY, "rb") as f:
            exe = f.read()
        at = exe.find(LABEL)
        found = exe[at + len(LABEL):at + len(LABEL) + 48].lstrip(b"\0")[:KEY_LEN] if at >= 0 else b""
        if len(found) != KEY_LEN or not all(0x21 <= b <= 0x7e for b in found):
            raise ValueError("this copy of DCGAME.EXE is not a version the server knows")
        _key = found
    return _key


def decrypt(data):
    d = Cipher(algorithms.AES(key()), modes.ECB()).decryptor()
    return d.update(data) + d.finalize()


def encrypt(data):
    e = Cipher(algorithms.AES(key()), modes.ECB()).encryptor()
    return e.update(data) + e.finalize()
