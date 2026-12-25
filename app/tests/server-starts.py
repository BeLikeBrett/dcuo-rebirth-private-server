"""server-starts.py SERVER: starts the packed server the way the launcher does, waits until it is ready, and checks it stops.

The real game isn't available on a build machine, so a stand-in file with a made-up key takes its place.
"""
import os
import subprocess
import sys
import tempfile
import threading

server = os.path.abspath(sys.argv[1])
with tempfile.TemporaryDirectory() as folder:
    game = os.path.join(folder, 'DCGAME.EXE')
    with open(game, 'wb') as f:
        f.write(b'Encryption[state=%s key=%s]' + b'\0' * 5 + b'0123456789abcdef0123456789abcdef' + b'\0')
    players = os.path.join(folder, 'players.sqlite3')
    env = {**os.environ, 'DCUO_GAME_EXE': game, 'PYTHONUTF8': '1'}
    child = subprocess.Popen([sys.executable, '-B', 'serve.py', 'up', '--players', players], cwd=server, env=env,
                             stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding='utf-8')
    limit = threading.Timer(90, child.kill)
    limit.start()
    lines = []
    for line in child.stdout:
        lines.append(line)
        if line.strip() == 'READY':
            break
    else:
        sys.exit('the server did not start:\n' + ''.join(lines[-40:]))
    child.stdin.close()         # what happens when the launcher closes
    rest = threading.Thread(target=child.stdout.read, daemon=True)
    rest.start()
    code = child.wait(30)
    limit.cancel()
    print(f'server started and stopped (exit code {code})')
