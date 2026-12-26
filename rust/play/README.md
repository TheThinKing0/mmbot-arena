# Games without MegaMek

`play` runs whole games between two bots in the rules simulator, without MegaMek or its interface. Queen and Council are
the bots of the release, and the simulator is the one they plan with. `starter` is a small example bot to begin from.
[KNOWN_GAPS.md](KNOWN_GAPS.md) says what the simulator leaves out.

## Build

You need a current Rust (the release was built with 1.100.1) and MegaMek's game data: the `data` folder that holds `boards`
and `mekfiles`, of MegaMek or of an installed MMBot Arena. In the folder `rust` of the source code:

```powershell
cargo build --release --offline --manifest-path play/Cargo.toml --target-dir target
$data = "C:\path\to\data"
```

The program is `target\release\play.exe`. On macOS and Linux it is `target/release/play`; everything else is the same.

## Play one game

```powershell
.\target\release\play.exe game play\starts\duel-heavy.txt queen council --data $data --seed 7
.\target\release\play.exe game play\starts\duel-heavy.txt starter queen --data $data --log game.txt
```

The first bot has side 1. `--log` writes every move, shot and physical attack and the state of each Mek after each round.
The same start, bots and seed give the same game. The digest in the last line stands for the whole game, so two runs can be
compared by it. On another operating system a game may differ.

## Play many games

```powershell
.\target\release\play.exe batch play\starts starter council --data $data --games 200 --threads 4 --out results.tsv
```

This goes through every start file in the folder. The bots change sides after each game and play the second one with the
same dice. The table shows wins, draws and unresolved games; `results.tsv` has one line a game, with the seed to play it
again with `game`.

Each thread plays one game at a time. In MegaMek, where the bots use up to eight threads for a decision, half of their moves
took less than this on an AMD Ryzen 7 9800X3D:

| | 2v2 | 4v4 | 6v6 | 8v8 |
|---|---:|---:|---:|---:|
| Queen | 17 ms | 24 ms | 56 ms | 62 ms |
| Council | 37 ms | 67 ms | 163 ms | 156 ms |

## Start files

```text
# 1 against 1 on one map sheet
board boards/Deserts/16x17 Mines 1.board
unit 1  hex 0802  facing S  gunnery 4  piloting 5  bv 1311  file mekfiles/meks/3039u/Warhammer WHM-6L.mtf
unit 2  hex 0816  facing N  gunnery 4  piloting 5  bv 1310  file mekfiles/meks/3039u/Orion ON1-V-DC.mtf
```

- Paths are relative to the data folder. A board of your own can lie beside the start file.
- `bv` is the battle value MegaMek shows for the unit with that pilot. Council uses it to weigh trades.
- Facings are N, NE, SE, S, SW and NW. Up to 16 Meks, both sides together.
- `play designs --data $data` lists the unit files that can play. Others are refused, and so is terrain the bots do not know.

`starts` holds six duels, a 2v2 and a 4v4.

## Write a bot

A bot answers three questions: which unit moves and how, what a unit fires, and which physical attack it makes. They are the
three functions of `Player` in [src/player.rs](src/player.rs). Each gets the board, all units, the units whose turn it can be,
and functions that list the legal moves and attacks or give the number to roll.

[src/starter.rs](src/starter.rs) is a complete bot in about 150 lines. It walks to a middle distance, fires what it can
without overheating, and kicks or punches. To make your own:

1. Copy `starter.rs` to `mybot.rs`, rename `Starter`, and add the file in [src/host.rs](src/host.rs) next to `starter`:

   ```rust
   pub mod mybot {
       include!("mybot.rs");
   }
   ```

2. In `player.rs`, add the name to `OWN` (and its count) and a line to `new_player`:

   ```rust
   "mybot" => Some(Box::new(super::mybot::MyBot::new())),
   ```

3. Build again and play `mybot` against `starter`, `queen` and `council`.

A bot can keep what it likes between turns; it is made anew for each game. An illegal answer ends the game as unresolved and
the reason is printed. The runner names the ammunition bin and the spotter. It may also add a flamer shot that sets a hex
on fire, or let a unit pick up a tree or a torn-off limb instead of firing.

## Your bot in MegaMek

A new bot cannot play in MegaMek yet. MMBot Arena starts only the programs it was built with, Queen and Council, and checks
each file. To add one, you would have to:

- give it a number in `bot_turn` in [../src/main.rs](../src/main.rs) and answer the five kinds of request there with it: where a
  unit is placed, which unit moves, its move, its shots and its physical attack;
- add it to the bot list and the program list in `java/megamek/client/bot/princess` (`AIType.java`, `LeagueSeat.java`,
  `UnifiedNativeBot.java`);
- build the package again as `SOURCE.md` describes.

## Licence

GNU General Public License, version 3 or later, like the simulator.
