#!/usr/bin/env bash
# bundle.sh OUT: builds everything and puts it in one folder: the program, the in-game layer, the server and a small Python for it.
# Needs uv, and for the in-game layer mingw-w64 and `rustup target add x86_64-pc-windows-gnu`. INGAME=FILE uses one that is already built.
set -euo pipefail
out=$1; mkdir "$out"
built=${CARGO_TARGET_DIR:-target}
cargo build --release --locked -p dcuo-rebirth
if [ -z "${INGAME:-}" ]; then
  cargo build --release --locked -p ingame --target x86_64-pc-windows-gnu
  INGAME=$built/x86_64-pc-windows-gnu/release/ingame.dll
fi
cp "$built/release/dcuo-rebirth" "$out/" 2>/dev/null || cp "$built/release/dcuo-rebirth.exe" "$out/"
cp "$INGAME" "$out/ingame.dll"
cp LICENSE README.md "$out/"; mkdir "$out/licenses"; cp crates/look/assets/*-LICENSE.txt "$out/licenses/"
cp -r server "$out/server"; find "$out/server" -name __pycache__ -prune -exec rm -rf {} +
# How the server was packed. An update keeps a server that someone changed.
(cd "$out" && find server -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum > server.sha256)
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
uv python install --quiet --no-bin --install-dir "$tmp" 3.13
cp -r "$(find "$tmp" -maxdepth 1 -type d -name 'cpython-3.13.*' | head -1)" "$out/python"
if [ -f "$out/python/python.exe" ]; then python="$out/python/python.exe" lib="$out/python/Lib"
else python="$out/python/bin/python3" lib="$out/python/lib/python3.13"; fi
uv pip install --quiet --python "$python" --break-system-packages cryptography
# The server needs none of this.
rm -rf "$out/python/"{include,share,tcl,libs} "$out/python/DLLs/"{tcl*,tk*,_tkinter*} "$lib/"{test,idlelib,ensurepip,tkinter,turtledemo,site-packages/pip*}
if [ -d "$out/python/bin" ]; then
  rm -rf "$out/python/lib/"{pkgconfig,itcl*,tcl*,tk*,thread*} "$out/python/lib/"lib{tcl,tk,python}* "$lib/lib-dynload/_tkinter"*
  find "$out/python/bin" -type f ! -name 'python3*' -delete
fi
"$python" -B app/tests/server-starts.py "$out/server"
(cd "$out" && sha256sum --quiet -c server.sha256)
du -sh "$out"
