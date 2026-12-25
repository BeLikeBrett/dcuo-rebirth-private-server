# Add your own content

Everything the server knows about DCUO is in [`server/world/`](../server/world): lists you can open in any text editor, and the recordings the zones come from. One tool, `dcuo-world`, builds the world the server runs from them.

You need [Rust](https://rustup.rs) and this repository. Nothing else.

## Build and run

```
cargo run --release -p world -- bake server/world
cargo run --release -p server -- up --players my-heroes.sqlite3 --world server/world
```

The first line builds the world into `server/world/baked`. The second starts the server; set `DCUO_GAME_EXE` to your `DCGAME.EXE` first, because the server reads the game's network key from your own copy. `./bundle.sh out` builds the whole download, launcher included.

After you change a list, run `bake` again and restart the server.

## Change or add an ability

Each power has a list. Edit it, bake, restart.

| Power | List | What's in it |
| --- | --- | --- |
| Hope | `hope.json` | One entry per ability: name, icon, text, level, cost, cooldown, reach, damage, healing, effects. Combo moves sit inside their ability, each with the button it wants. Also Hope's line in the hero creator and its starter bar. |
| Rage | `rage.json` | One entry per ability, the starter bar and the Traits page. |
| Ice | `ice.json` | Damage, area and the starter bar. Names, costs and cooldowns are the game's own rows in `ice-ability-definitions.json`. |
| Fire | `fire-numbers.json` | Every number and effect. The game's own rows are in `fire-ability-definitions.json`. |

A new ability needs a number no other ability has. The lists hold names, numbers, texts and effects. An ability that does something no ability does yet also needs code in [`crates/server`](../crates/server).

Every list starts with an `about` that explains its fields.

## Missions, shops, doors and people

| List | What's in it |
| --- | --- |
| `missions.json`, `mission-rewards.json` | Missions, their steps and what they pay. |
| `talks.json` | Who you can talk to and what they say. |
| `shops.json` | What each vendor sells and for how much. |
| `doors.json`, `rally-points.json` | Doors between zones, and where you get back up after a knock-out. |
| `city-people.json`, `city-fights.json` | Who walks around Metropolis, and who fights whom. |
| `holds.json` | Everything you hold a button on, and what happens then. |

## Add a zone you recorded

This part is new. The three zones in the download were made this way, but nobody outside has tried it yet, so [open an issue](https://github.com/BeLikeBrett/dcuo-rebirth-private-server/issues) if you get stuck.

1. Record it with the [recorder](../README.md#help-bring-dcuo-to-the-community) and look at what you got:
   ```
   cargo run --release -p world -- look my-recording.dcuorec.gz
   ```
   It lists the recording's connections by number: login, the game server, and one for each zone.
2. Put the recording in `server/world` and name its connections in `connections.json`, next to the ones that are there.
3. Add one line to `zones.json` with `capture` (the file), `map`, and the names you gave the game server's connection (`game_peer`) and the zone's (`interest_peer`).
4. Bake and restart. The zone loads with everyone standing where they stood in your recording.

## Add an instance

An instance needs a script: what happens step by step, who appears when, and where the exit is. The tool cuts it out of a recorded playthrough.

1. Write a short note: the map, the numbers its people get, which connections and seconds of the recording it covers, the exit, and any trigger you want to correct by hand. [`instance-mpyr0208.json`](../server/world/instance-mpyr0208.json) is Grodd's Lab; its first fields show the shape.
2. Run:
   ```
   cargo run --release -p world -- instance my-note.json my-recording.dcuorec.gz server/world/instance-NAME.json
   ```
3. Point the zone's line in `zones.json` at it with `"world_env": {"DCUO_INSTANCE_SCRIPT": "instance-NAME.json"}`.
4. Add its completion XP to `mission-rewards.json` and its buttons to `holds.json`.

## Check your work

```
cargo test --release --workspace --exclude ingame
cargo run --release -p world -- same server/world/baked some/other/baked
```

`same` compares two built worlds file by file, so you can see exactly what your change did.

## Privacy

The recorder removes login, chat and other players before it saves a file. If you have a recording made with an older version, run it through the newest rules once:

```
cargo run --release -p world -- tidy old.dcuorec.gz clean.dcuorec.gz
```

Then [send it in](https://github.com/BeLikeBrett/dcuo-rebirth-private-server/issues/new?template=recording.yml) so everyone can build on it.
