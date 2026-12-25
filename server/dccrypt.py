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
LABEL, KEY_LEN = b"Encryption[state=%s key=%s]", 32     # the game keeps its key beside this text
_key = None


def _find(exe):
    """The key: the only 32-character word stored right beside the label. Versions differ in which side it is on."""
    at = exe.find(LABEL)
    near = exe[max(at - 96, 0):at] + b"\0" + exe[at + len(LABEL):at + len(LABEL) + 96] if at >= 0 else b""
    words = {w for w in near.split(b"\0") if len(w) == KEY_LEN and all(0x21 <= b <= 0x7e for b in w)}
    if len(words) != 1:
        raise ValueError("this copy of DCGAME.EXE is not a version the server knows")
    return words.pop()


def key():
    global _key
    if _key is None:
        with open(os.environ.get("DCUO_GAME_EXE") or BINARY, "rb") as f:
            _key = _find(f.read())
    return _key


def decrypt(data):
    d = Cipher(algorithms.AES(key()), modes.ECB()).decryptor()
    return d.update(data) + d.finalize()


def encrypt(data):
    e = Cipher(algorithms.AES(key()), modes.ECB()).encryptor()
    return e.update(data) + e.finalize()
