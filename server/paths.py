"""Where the server's files are.

Released copy (server/ inside the DCUO Rebirth download): everything sits in the `world` folder beside the code.
Development tree: the path given, from the project root.
"""
import os

HERE = os.path.dirname(os.path.abspath(__file__))
WORLD = os.path.join(HERE, 'world')
RELEASED = os.path.isdir(WORLD)


def data(path):
    """`captures/data/ship-script.json` in the development tree, `world/ship-script.json` in the released copy."""
    return os.path.join(WORLD, os.path.basename(path)) if RELEASED else os.path.join(HERE, '..', path)


def resolve(path):
    """A bare file name in a released world file means the file beside it."""
    return os.path.join(WORLD, path) if RELEASED and not os.path.dirname(path) else path
