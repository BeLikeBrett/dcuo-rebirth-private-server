#!/usr/bin/env bash
# bundle.sh OUT: builds everything and puts it in one folder: the program, the in-game layer and the server with its world.
# For the in-game layer: mingw-w64 and `rustup target add x86_64-pc-windows-gnu`. INGAME=FILE uses one that is already built.
# WORLD=FOLDER packs another world than the one in this repository. The world is made here from its recordings and lists
# (dcuo-world pack); the download gets what the server reads, not the recordings.
set -euo pipefail
out=$1; mkdir "$out"
built=${CARGO_TARGET_DIR:-target}
cargo build --release --locked -p dcuo-rebirth -p server -p world
if [ -z "${INGAME:-}" ]; then
  cargo build --release --locked -p ingame --target x86_64-pc-windows-gnu
  INGAME=$built/x86_64-pc-windows-gnu/release/ingame.dll
fi
exe=; [ -f "$built/release/dcuo-rebirth.exe" ] && exe=.exe
cp "$built/release/dcuo-rebirth$exe" "$out/"
cp "$INGAME" "$out/ingame.dll"
cp LICENSE README.md "$out/"; mkdir "$out/licenses"; cp crates/look/assets/*-LICENSE.txt app/assets/fonts/*-LICENSE.txt "$out/licenses/"
mkdir "$out/server"
cp "$built/release/dcuo-server$exe" "$out/server/"
"$built/release/dcuo-world$exe" pack "${WORLD:-server/world}" "$out/server/world" > /dev/null
# Version 0.2.1 only takes a download that has this file. It is a note, not a program.
cp server/serve.py "$out/server/"
# How the server was packed. An update keeps a server that someone changed.
(cd "$out" && find server -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum > server.sha256)

# Starts the packed server the way the launcher does, waits until it is ready, and checks that it stops.
# The real game isn't on a build machine, so a file with a made-up key stands in for it.
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
printf 'Encryption[state=%%s key=%%s]\0\0\0\0\0000123456789abcdef0123456789abcdef\0' > "$tmp/DCGAME.EXE"
coproc SERVER { DCUO_GAME_EXE="$tmp/DCGAME.EXE" "$out/server/dcuo-server$exe" up --players "$tmp/players.sqlite3" --world "$out/server/world" 2>&1; }
said=
while read -r -t 90 line <&"${SERVER[0]}"; do
  said+=$line$'\n'
  [ "$line" = READY ] && break
done
if [ "${line:-}" != READY ]; then echo "the server did not start:"; echo "$said" | tail -40; exit 1; fi
exec {SERVER[1]}>&-          # what happens when the launcher closes
wait "$SERVER_PID" && echo "server started and stopped"
(cd "$out" && sha256sum --quiet -c server.sha256)
du -sh "$out"
