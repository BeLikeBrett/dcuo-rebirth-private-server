#!/usr/bin/env bash
# bundle.sh OUT: puts the program, the server and a small Python for it in one folder. Needs uv and a release build.
set -euo pipefail
out=$1; mkdir -p "$out"
cp target/release/dcuo-rebirth "$out/" 2>/dev/null || cp target/release/dcuo-rebirth.exe "$out/"
cp LICENSE README.md "$out/"; cp -r server "$out/server"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
uv python install --quiet --no-bin --install-dir "$tmp" 3.13
cp -r "$(find "$tmp" -maxdepth 1 -type d -name 'cpython-3.13.*' | head -1)" "$out/python"
if [ -f "$out/python/python.exe" ]; then python="$out/python/python.exe" lib="$out/python/Lib"
else python="$out/python/bin/python3" lib="$out/python/lib/python3.13"; fi
uv pip install --quiet --python "$python" --break-system-packages cryptography
# The server needs none of this.
rm -rf "$out/python/"{include,share,tcl,libs} "$out/python/lib/"{pkgconfig,itcl*,tcl*,tk*,thread*} "$out/python/DLLs/"{tcl*,tk*,_tkinter*} \
  "$lib/"{test,idlelib,ensurepip,tkinter,turtledemo,lib2to3,site-packages/pip*} "$lib/lib-dynload/_tkinter"* "$out/python/lib/"lib{tcl,tk,python}*
[ -d "$out/python/bin" ] && find "$out/python/bin" -type f ! -name 'python3*' -delete
"$python" -B "$out/server/serve.py" characters --players "$tmp/players.sqlite3"
"$python" -B -c 'from cryptography.hazmat.primitives.ciphers import Cipher; import sqlite3, zlib'
du -sh "$out"
