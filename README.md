![DCUO Rebirth: bringing DC Universe Online to a server of its own](docs/banner.png)

<h3 align="center">A fan-made private server for DC Universe Online. Play the game, press record, and help us rebuild it.</h3>

<p align="center">
<a href="../../releases/latest/download/dcuo-rebirth-windows.zip"><img src="docs/windows.png" width="330" alt="Download for Windows 10 and 11"></a>
<a href="../../releases/latest/download/dcuo-rebirth-linux.tar.gz"><img src="docs/linux.png" width="330" alt="Download for Linux"></a>
</p>

## Help in three steps

![1. Open DCUO Recorder and press Start recording. 2. Play DCUO; missions, alerts and raids help most. 3. Press Stop, then Send it on GitHub, and drop the file in.](docs/steps.png)

Unpack the download, open the folder and double-click **dcuo-recorder**. It doesn't install anything, so you won't find it in your start menu. Your system asks for permission first, because the recorder reads the game's network traffic.

> [!IMPORTANT]
> Press **Start recording** before you open the game. If the game is already running, the recorder misses the beginning.

Any amount helps. We learn where enemies stand, what missions ask for and how fights work from people playing them. The recorder takes out your login, your chat and player names before you share anything.

## What you get

| | dcuo-recorder | dcuo-rebirth |
| --- | --- | --- |
| **Use it to** | Record your play and help the project | Start the game on a private server |
| **Useful today?** | **Yes, this is the one we need you to run** | Only if you run your own server. There's no public one yet |
| | <img src="docs/recorder.png" width="380" alt="The recorder window with its Start recording button"> | <img src="docs/client.png" width="380" alt="The client window with a server online and a Play button"> |

## How far along is it?

| | |
| --- | --- |
| ✅ **Works** | Logging in, making a character, the tutorial ship, Gorilla Grodd's Lab |
| 🔨 **Being built** | Rage, Fire and Hope powers |
| 🎥 **Needs your recordings** | Open-world missions, alerts, raids |
| 💤 **Not started** | Gear, vendors, flight, playing together |

## Good to know

<details>
<summary><b>What exactly is in a recording?</b></summary>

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

</details>

<details>
<summary><b>Can this get my account banned?</b></summary>

The recorder only listens to network traffic. It doesn't touch the game, change anything or send anything to it. Daybreak could still object to it under the game's terms, so that's your decision.

</details>

<details>
<summary><b>Do I need to buy or download anything else?</b></summary>

No. You need your own installed copy of DC Universe Online from Steam. No game files are shared here, and please don't post any.

</details>

<details>
<summary><b>Does it work on PlayStation, Xbox or Switch?</b></summary>

No, only on a PC running Windows or Linux.

</details>

<details>
<summary><b>Can I send a capture I already made?</b></summary>

Yes. Clean a Wireshark or tcpdump capture first, then attach the result to a [new recording](../../issues/new?template=recording.yml):

```sh
dcuo-recorder clean my-capture.pcapng cleaned.dcuorec.gz
```

GitHub accepts files up to 25 MB. About 40 minutes of play makes a 7 MB file.

</details>

<details>
<summary><b>Which game version does the client need?</b></summary>

The one from 1 October 2026. The client tells you if yours is different, and it doesn't change your game files.

</details>

<details>
<summary><b>How do I build it myself?</b></summary>

You need [Rust](https://rustup.rs).

```sh
cargo test
cargo build --release
```

The programs end up in `target/release`. [docs/recording-format.md](docs/recording-format.md) describes the file format.

</details>

Something broken? [**Report a problem**](../../issues/new?template=problem.yml).

---

<sub>This is an unofficial fan project. It isn't affiliated with or endorsed by Daybreak Game Company, Dimensional Ink Games, DC or Warner Bros. DC Universe Online and its characters belong to their owners. The code here is original and under the [MIT licence](LICENSE).</sub>
