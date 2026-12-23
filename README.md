![DCUO Rebirth: a private server for DC Universe Online](docs/banner.png)

DCUO Rebirth is a fan project to build a private server for DC Universe Online, so the game can still be played on your own terms. It works with the game you already have installed.

**You can help just by playing.** The server needs to know where every enemy stands, what every mission asks for and how every fight works. The recorder in this repository collects that while you play, and takes your private details out before anything is shared.

[**Download the recorder and client**](../../releases/latest) · [Send a recording](../../issues/new?template=recording.yml) · [Report a problem](../../issues/new?template=problem.yml)

## Where the project is

| Part | State |
| --- | --- |
| Log in, create a character, enter the world | Works |
| Tutorial ship, start to finish | Works |
| Gorilla Grodd's Lab | Works |
| Rage, Fire and Hope powers | Partly |
| Open-world missions, alerts, raids | Needs recordings |
| Gear, vendors, flight, playing together | Not built yet |

The server isn't public yet. This repository has the recorder, the client and the network library they share.

## Record your play

![The recorder window, with a Start recording button](docs/recorder.png)

1. Download the file for your system from [Releases](../../releases/latest) and unpack it.
2. Open **dcuo-recorder** and press **Start recording**. Your system asks for permission, because reading network traffic needs it.
3. Open DC Universe Online and play as usual. Start the recorder first, or it misses the beginning.
4. Press **Stop**, then **Send it on GitHub**, and drag the file onto the form.

Everything helps. Low-level missions, alerts and raids help most, because each one can only be learned by someone playing it. About 40 minutes of play makes a 7 MB file. GitHub accepts files up to 25 MB.

You can also clean a capture you made with Wireshark or tcpdump:

```sh
dcuo-recorder clean my-capture.pcapng cleaned.dcuorec.gz
```

## What is in a recording

**Kept:** enemies, objectives, items, map areas, abilities and damage. Your character's movement is kept, without its name.

**Removed:**

- your login, session and account
- chat, mail, friends, leagues, groups and trades
- everything you typed
- other players appearing near you
- any other message that contains a player's name, an email address or a Steam id

The recorder only keeps connections that open with the game's own handshake. The uncleaned file is deleted as soon as the clean one is saved.

- **On Windows**, recording uses the packet monitor that comes with Windows 10 and 11. While you record, it writes other UDP network traffic to a temporary file too. The recorder filters that file and deletes it when you press Stop.
- **On Linux**, other traffic is never written to disk.

The cleaning rules are in [`recorder/src/clean.rs`](recorder/src/clean.rs). No filter is perfect, and a file attached on GitHub is public, so only send what you're comfortable sharing.

## The client

**dcuo-rebirth** finds your installed game, shows which private servers are online and starts the game on the one you pick. It doesn't change your game files. Until there is a public server, it's only useful if you run one yourself.

Private servers are made for the game version from 1 October 2026. The client tells you if yours is different.

## Questions

**Can this get my account banned?**
The recorder only listens to network traffic. It doesn't touch the game, change anything or send anything to it. Daybreak could still object to it under the game's terms, so that's your decision.

**Do I need to buy or download anything else?**
No. You need your own installed copy of DC Universe Online from Steam. No game files are shared here, and please don't post any.

**Does it work on PlayStation, Xbox or Switch?**
No, only on a PC running Windows or Linux.

## Build it yourself

You need [Rust](https://rustup.rs).

```sh
cargo test
cargo build --release
```

The programs end up in `target/release`. [docs/recording-format.md](docs/recording-format.md) describes the file format.

## Legal

This is an unofficial fan project. It isn't affiliated with or endorsed by Daybreak Game Company, Dimensional Ink Games, DC or Warner Bros. DC Universe Online and its characters belong to their owners. The code here is original and under the [MIT licence](LICENSE).
