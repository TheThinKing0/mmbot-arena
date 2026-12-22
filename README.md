# MMBot Arena

Welcome to MMBot Arena v0.1, an unofficial project for players to create, test, and play against competitive MegaMek
bots!

This project is for players who are looking for a stronger opponent in MegaMek, and enthusiasts who want to tinker with
game AIs. The long run vision is to have an ongoing tournament to evaluate submitted bots, with updated rankings, Elo,
etc, to create a challenging opponent for your games.

Core features in v0.1:

- Two new strong bots, Queen and Council, to play against inside MegaMek natively
- PrincessFixed, a patch to Princess with bug fixes and speedups, still your favorite bot but with stronger play
- Patches to MegaMek for bug fixes and Core Rulebook compatibility (ongoing)
- A headless simulation of Core Rulebook implementation in Rust for rapid AI evaluation and training
- Optional submission of your MMBot Arena games to help strengthen future bots

Installation instructions are below, followed by current limitations on Queen/Council games, bot strength, how to
provide data, and more details.

## Downloads

Get the files from the [releases page](https://github.com/TheThinKing0/mmbot-arena/releases).

| You want | File |
|---|---|
| To play on Windows | `MMBot-Arena-0.1-Windows.zip`, with `SHA256SUMS.txt` to check it |
| To play on macOS or Linux | `MMBot-Arena-0.1-Unix.tar.gz`, with `SHA256SUMS-unix.txt` |
| The Core rules patch on its own, as patch files for MegaMek's source | `MegaMek-Core-0ac3c79d3818.zip` |
| The source code | `MMBot-Arena-0.1-Source.zip`, with `SHA256SUMS-source.txt` |

The MegaMek team did not make MMBot Arena and does not endorse it. Please report problems to nubattlevalue@gmail.com,
not to the MegaMek team.

## Install on Windows

You need 64-bit Windows 10 or 11 and 64-bit Java 21. If you do not have Java 21, run this in PowerShell:

```powershell
winget install EclipseAdoptium.Temurin.21.JRE
```

1. Compare the output of this command with `SHA256SUMS.txt`:

   ```powershell
   Get-FileHash .\MMBot-Arena-0.1-Windows.zip
   ```

2. Extract the ZIP, open PowerShell in the extracted folder and run:

   ```powershell
   .\Install-MMBot-Arena.cmd
   ```

3. The installer needs MegaMek's game data and asks before it downloads it from MegaMek's public repository: about
   620 MB, 925 MB on disk. You do not need MegaMek itself. To copy a data folder you already have, add
   `-GameData "path"`; the data of another MegaMek version may not work.
4. Double-click **MMBot Arena** on the Desktop. In the game lobby, choose a bot with **Add Bot**.

Nothing in the download is signed, so Windows may show a warning for the scripts and the bot programs.

It installs to `%LOCALAPPDATA%\MMBot Arena`. To remove it, delete that folder and the Desktop shortcut. That also
deletes your Game Logs, which are in the `Game Log` folder there.

## Install on macOS or Linux

This has been tested on Mac but not Linux, please feel free to report back with any issues you encounter.

You need 64-bit Java 21 and one of these:

- macOS 11 or newer, Apple silicon or Intel
- 64-bit Linux on an Intel or AMD processor, with glibc 2.17 or newer

In a terminal, in the folder with the download, run:

```sh
shasum -a 256 -c SHA256SUMS-unix.txt
tar -xzf MMBot-Arena-0.1-Unix.tar.gz
bash MMBot-Arena-0.1/install.sh
```

If Linux has no `shasum`, use `sha256sum -c SHA256SUMS-unix.txt`.

The installer asks before it downloads the game data (about 541 MB, 925 MB on disk) and shows the command that starts
the game. The bot programs are not signed by an Apple developer, so macOS may block them after a browser download. The
installer then stops and shows the command that unblocks them. The `README.txt` in the package has the details.

## Current limitations on Queen/Council

While future iterations of the bots are intended to play all possible games of MegaMek, the v0.1 release is currently a
subset of the game:

- Supports 8 units total in play, enough for a 4v4 lance game
- 2 players
- Biped Meks using IntroTech equipment (some more advanced equipment will play, not guaranteed)
- Standard boards with woods, rough, water, etc - no buildings, or more unusual terrain yet
- Standard rules

If our bots encounter something they do not know how to interface with, they use PrincessFixed as a fallback, and it
will log this in the chat window.

MMBot Arena will check in the lobby if there are incompatible boards, game rules, or equipment types selected. It will
warn you to either change the settings, or that you will use PrincessFixed only as a fallback for the whole game, for
severe enough incompatibility.

## Bot composition and strength

PrincessFixed is the strongest and fastest version of Princess that does not affect her heuristics or decision-making at
all - she should still be recognizably Princess, just with fewer mistakes in her calculations. Across 100 matches,
PrincessFixed beat Princess 57.2% of the time in 2v2 games, and 74.7% in 4v4 games. She is the benchmark bot against
which future bots will be ranked.

Queen is a fast heuristics-based bot, structurally similar to Princess's approach but reimagined from the ground up.
While not significantly stronger than PrincessFixed on average, it is much faster, and it makes different moves and
should provide a different experience. Future versions of Queen we expect to come in significantly stronger.

Council is our strongest bot, which uses an ensemble of different approaches to suggest and then score potential moves,
followed by a one-round lookahead. Council is much stronger than Queen, but that ensemble + search method is
significantly slower, and grows faster with the number of units and potential moves to consider. It could produce
noticeable thinking time (up to seconds during a 4v4 game) but still much faster than a human opponent.

Due to inherent randomness in the game, smaller unit matchups involve win rates closer to 50%, but bot strength should
become more and more apparent at larger unit counts on average.

Running in our patched MegaMek arena for 100 games/pair, results for PrincessFixed, Queen, and Council as of the v0.1
release are as follows:

**1v1**

| | Council | Queen | PrincessFixed |
|---|---:|---:|---:|
| Council | - | 53.5% | 64.9% |
| Queen | 46.5% | - | 54.0% |
| PrincessFixed | 35.1% | 46.0% | - |

**2v2**

| | Council | Queen | PrincessFixed |
|---|---:|---:|---:|
| Council | - | 70.0% | 71.0% |
| Queen | 30.0% | - | 58.4% |
| PrincessFixed | 29.0% | 41.6% | - |

**4v4**

| | Council | Queen | PrincessFixed |
|---|---:|---:|---:|
| Council | - | 76.0% | 71.0% |
| Queen | 24.0% | - | 50.0% |
| PrincessFixed | 29.0% | 50.0% | - |

**Estimated Elo**

| Bot | 1v1 | 2v2 | 4v4 |
|---|---:|---:|---:|
| Council | 1588 | 1674 | 1671 |
| Queen | 1546 | 1544 | 1487 |
| PrincessFixed | 1500 | 1500 | 1500 |
| Princess | - | 1450 | 1312 |

The table is normalized to PrincessFixed being 1500 Elo.

More details can be found in [RESULTS.md](RESULTS.md).

## Optional Game Log

The first time you open a game in MMBot Arena, it will ask you whether you wish to record and/or submit your games.
This is strictly opt-in. You can record your games locally if you wish to use it for your own training, if you submit
them to MMBot Arena they will be used as data for future bots to study gameplay. This will include human vs human games
if you both wish to play in MMBot Arena, there will be a notification in the chat log that you are recording the game.

The in-game tool is available by pressing Ctrl+Shift+L, and you can annotate moves you or the bots take, marking it of
interest, or a mistake, or a disagreement. This will help us more specifically improve the bots, but all data is helpful
regardless.

- Recorded: the map, game options, each Mek's design, pilot skills, position, armor, heat, weapons and damage, every
  unit's moves and declared attacks, the bots' decisions, and flags and notes you add. Unit and map names are included,
  including custom ones.
- Not recorded: player names, pilot names and chat, unless you type them in a note. Logs are anonymous: they carry a
  random ID, which carries over across your games, and you can change it at any time.
- Where it goes: logs are saved on your computer. If you also turn on "Submit logs to server", each log is sent to
  logs.nubattlevalue.com when its recording ends. Sent logs are kept indefinitely and used to train bots. The collector
  does not store your IP address.
- Removing logs: write to nubattlevalue@gmail.com with your random ID (Copy ID in the Game Log window).
- Turning it off: open View → Game Log (Ctrl+Shift+L) while a board is open and untick the boxes. The match in progress
  is still recorded unless you press Do not record this match, which deletes what was recorded of it.

## Game patches

MMBot Arena supplies a patch on top of MegaMek. The v0.1 patch focuses on bringing MegaMek's existing code more in line with the 2026 Core Rulebook, only for situations our bots are currently trained on (IntroTech, Biped Meks). Our coming v0.2 patch will bring the majority of equipment in line with Core Rules, and might include implementing Core Rules Buildings. All of the patches are available as a separate download, in a document with rulebook citations and a new suite of tests, if anyone wants to use them separately from this project. These patches do not change Total Warfare rules.

PrincessFixed is the original Princess code with a suite of bug fixes and byte-identical speedups. Her settings and her logic are unchanged, this only affects calculations that were being counted incorrectly. Most of them can be applied separately without the accompanying MegaMek patch. The unchanged Princess can still be used in MMBot Arena under the name Princess Original.

## AI usage

The MMBot Arena relies on the use of AI coding assistance. Most of this readme is written by a real human (hi!), and I
try to edit as much of the user-facing text as possible because I personally do not like how AIs currently write, but
smaller pieces of text and other documents in this repo will largely be AI-written and updated by AIs.

## Source and license

`MMBot-Arena-0.1-Source.zip` on the releases page holds the source of the bots and their simulator, the changes to
MegaMek, the single Princess fixes and the build instructions.

The code is under the [GNU General Public License, version 3](LICENSE), like MegaMek's. MegaMek's text resources and
game data are under Creative Commons BY-NC-SA 4.0; the game data is not included in any download here. Notices for the
libraries are in each package.

MechWarrior, BattleMech, 'Mech and AeroTech are registered trademarks of The Topps Company, Inc. This project is not
affiliated with The Topps Company or Catalyst Game Labs.

Contact: nubattlevalue@gmail.com
