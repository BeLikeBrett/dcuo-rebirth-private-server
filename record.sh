#!/bin/sh
# Records DC Universe Online for the DCUO Rebirth private server, right in this terminal. Nothing gets installed.
#   curl -fsSL https://raw.githubusercontent.com/BeLikeBrett/dcuo-rebirth-private-server/main/record.sh | sh
# It gets the recorder from the newest release, checks it, runs it, and deletes it again.

main() {
    from=${DCUO_RECORD_FROM:-https://github.com/BeLikeBrett/dcuo-rebirth-private-server/releases/latest/download}
    name=dcuo-record-linux
    folder=${XDG_CACHE_HOME:-$HOME/.cache}/dcuo-rebirth/record
    [ -t 1 ] && dim=$(printf '\033[2m') red=$(printf '\033[31m') off=$(printf '\033[0m')

    [ "$(uname -s)" = Linux ] || stop "This one is for Linux. On Windows, use the PowerShell line from the GitHub page."
    [ "$(uname -m)" = x86_64 ] || stop "The recorder needs a 64-bit PC, like DCUO itself."
    [ "$(id -u)" != 0 ] || stop "Run it as yourself, without sudo. It asks when it needs more."
    # The script itself comes in through the pipe, so keys have to come from the terminal.
    (: < /dev/tty) 2>/dev/null || stop "Run this in a terminal."

    printf '\n  %sGetting the recorder...%s' "$dim" "$off"
    mkdir -p "$folder" && chmod 700 "$folder" || stop "Can't write to $folder."
    trap 'rm -rf "$folder"' EXIT
    trap 'exit 130' INT TERM HUP
    fetch "$from/$name" "$folder/$name" && fetch "$from/$name.sha256" "$folder/$name.sha256" || stop "Couldn't download it. Are you online?"
    (cd "$folder" && sha256sum -c "$name.sha256" > /dev/null 2>&1) || stop "The download is damaged. Try again."
    chmod 755 "$folder/$name"
    printf '\r\033[K'
    "$folder/$name" < /dev/tty
}

fetch() {
    if command -v curl > /dev/null; then
        curl -fsSL --retry 2 -o "$2" "$1"
    elif command -v wget > /dev/null; then
        wget -qO "$2" "$1"
    else
        stop "This needs curl or wget."
    fi
}

stop() {
    printf '\r\033[K  %s%s%s\n\n' "$red" "$1" "$off" >&2
    exit 1
}

main
