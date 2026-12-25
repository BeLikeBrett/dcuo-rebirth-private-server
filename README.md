<p align="center"><img src="docs/banner.jpg" alt="DCUO Rebirth, an open source private server for DC Universe Online"></p>

<p align="center">
  <a href="https://github.com/BeLikeBrett/dcuo-rebirth-private-server/releases/latest"><b>Download</b></a> &nbsp;·&nbsp;
  <a href="docs/CHECKLIST.md"><b>Checklist</b></a> &nbsp;·&nbsp;
  <a href="docs/DATA.md"><b>Data</b></a> &nbsp;·&nbsp;
  <a href="#whats-in-right-now"><b>What works</b></a>
</p>

I played DCUO through my teens, from 2016 to 2020, and I still miss how that era felt. This game is special, and there's so much potential left in it. I want to see it come alive again someday, with the community directly involved.

So this is two things:

| 🌐 **The foundation, for everyone** | 💙 **My own server, Classic+** |
| --- | --- |
| Recordings of the real game, the tools to make more, and a working server you can run at home. All open. Want a launch-day server, a PvP server or something nobody's thought of? Take it and build it. | My take on bringing the classic era back, with some new ideas on top, like a Hope power. It's built on the same foundation, and you don't have to like my ideas to use the rest. |

<p align="center"><img src="docs/launcher.png" width="760" alt="The DCUO Rebirth launcher"></p>

## Try it

1. Have DCUO installed, from Steam or Daybreak's launcher. It's free.
2. [Download DCUO Rebirth](https://github.com/BeLikeBrett/dcuo-rebirth-private-server/releases/latest) for Windows or Linux and extract the whole folder.
3. Open `dcuo-rebirth` and hit **Play**. It starts a server on your PC and drops you into character select.

Windows will warn you because the app isn't signed: **More info**, then **Run anyway**. If the server won't let you in, your DCUO patch may be one I haven't tested. [Tell me](https://github.com/BeLikeBrett/dcuo-rebirth-private-server/issues/new?template=problem.yml).

## What's in right now

It's early. You can make a character, beat Brainiac's ship, clear Grodd's Lab and run around Metropolis. After that you hit a wall, because the rest isn't built yet.

✅ works &nbsp; 🟡 partly &nbsp; ❌ not yet

### Powers

Every power is unlocked in the character creator. **Only three of the fifteen actually do anything.**

| Power | | What you get |
| --- | :-: | --- |
| Rage | 🟡 | 24 abilities cast. Numbers, combos and tank role are unfinished. |
| Ice | 🟡 | 5 cast: Snowball, Reflection, Frost Slam, Resonating Gale, Ice Boulder Strike. |
| Fire | 🟡 | 3 of 26: Enflame, Flashpoint, Detonate. |
| Gadgets, Mental, Nature, Sorcery | ❌ | You can pick them, but nothing casts. |
| Atomic, Celestial, Earth, Electricity, Light, Munitions, Quantum, Water | ❌ | Same. |

### Leveling and story

| | | |
| --- | :-: | --- |
| Brainiac's ship | ✅ | All 23 steps, heroes only. You leave around level 4. |
| Grodd's Lab | ✅ | Start to finish, but it gives no mission XP yet. |
| Leveling past the tutorial | ❌ | Only the ship gives real XP, so you're stuck around level 4. |
| Health, power and damage per level | 🟡 | Placeholder numbers. Skill points don't do anything. |
| Metropolis | 🟡 | About 1,300 NPCs and objects are there. No missions. |
| Gotham, Watchtower, Hall of Doom | ❌ | |
| Villain story | ❌ | |

### Everything else

| | | |
| --- | :-: | --- |
| Character creator, movement, map | ✅ | |
| Weapons | 🟡 | All in the creator. Hand Blast may not attack in Grodd's Lab. |
| Getting knocked out | ❌ | Your health stops at 1. |
| Loot, gear, styles, vendors | ❌ | Inventory and Style open empty. |
| On Duty, alerts, duos, raids | ❌ | On Duty never finishes loading. |
| Playing with other people | ❌ | One player at a time for now. |

## How to help

**Play DCUO and record it.** The server can only copy what we've seen the real game do, so recordings are the thing we need most. Any level, any content, any patch.

Open the **Record** tab, hit Record, then play like normal. When you're done, hit Stop and send it if you want to. Your login, chat, mail, friends, league and every player name are wiped before the file is saved, and nothing uploads by itself.

<p align="center"><img src="docs/recorder.png" width="760" alt="The Record tab, with the recording steps and the project goals"></p>

**The big goal is the full story, level 1 to 30, for all six mentors.** The [checklist](docs/CHECKLIST.md) has every mission and what's still missing.

**Can you code?** Pick anything marked 🟡 or ❌ above. Fire is the first power I want finished, since it's free, simple, and we already have the basics for all 26 abilities.

## My server: Classic+

Think of it as DCUO in another timeline: the 2017 Water-era game kept growing, but the grind never took over.

- **Classic progression.** Vendor gear, colored sockets and R&D. No artifacts, no augment leveling, no paid shortcuts.
- **Modern fun.** The good iconic powers and quality-of-life stuff from later years, retuned for older numbers.
- **A world that feels busy.** Fewer hubs, real travel, the old duty finder, and content up to around CR 200.
- **Heroes and villains together** for groups and leagues, each with their own story.

### Hope

Hope isn't a real DCUO power. **I'm making it up.** It's Blue Lantern, and it plays as **healer or DPS**.

- **Heals ahead of time.** Shields and heals over time that keep a steady fight steady. It's weak at saving a group that's already going down.
- **Short, flashy combos.** Hard-light fists, spears and waves that end in a big finisher.
- **Hope Burns Bright.** For about 12 seconds your other abilities change: bigger constructs, extra hits, shields that spread.

24 abilities are designed. 3 are prototyped, and their animations still need work, so Hope is off in the download for now.

After Hope I'd like to try **Experimental Serums** (Venom, tank) and maybe **Shadow** (controller).

## For developers

| Folder | What's in it |
| --- | --- |
| [`server/`](server) | The server, in plain Python. `serve.py` starts it, `game_replay.py` runs the game side, and each power has a `_content` and a `_combat` file. |
| [`server/world/`](server/world) | Missions, NPCs, abilities and zones as data. |
| [`app/`](app) | The launcher and recorder, in Rust. |
| [`crates/dcuo-net/`](crates/dcuo-net) | Reads DCUO's network protocol. |
| [`docs/recording-format.md`](docs/recording-format.md) | How to read a recording. |

`cargo build --release` builds the app, and `./bundle.sh out` makes the full download.

The code is [MIT](LICENSE). The recordings are [CC0](docs/DATA.md), so do whatever you want with them.

<sub>A fan project, not affiliated with Daybreak, Dimensional Ink or DC. No game files are included: you use your own install, and the launcher never changes it.</sub>
