# Pretender, Queen and Council

The simulator and move search of the three bot programs. It needs no other crates.

| Path | What |
|---|---|
| `src/` | The bots and the text protocol to MegaMek (`mod bridge` in `src/main.rs`) |
| `sim/` | The rules simulator |
| `move-planner/` | The public battlefield state, move proposals and their evaluation |
| `position-eval/` | The same evaluation, faster for many samples of one position |
| `play/` | Games between two bots without MegaMek, and a starter bot. [How to](play/README.md) |

In `src/main.rs`, `pretender_turn`, `queen_turn` and `council_turn` make each bot's decisions. Pretender scores its
own next move. Council takes candidate moves from a vote between several planners (`vote_*.rs`) and plays each of them
out (`council_move`, `council_fire`). Queen does the same with fewer candidates, her own planner's best (`queen_plan.rs`).

In names, `cd` means a charge or a death from above (DFA).

## The three programs

The tree as it stands builds Queen. The other two differ in two strings of `src/main.rs`:

| Program | Role in `fn role` | `--identity` line |
|---|---|---|
| `queen.exe` | `"queen" => Ok(12),` | `Queen v0.2.1` |
| `pretender.exe` | `"pretender" => Ok(1),` | `Pretender v0.2.1` |
| `council.exe` | `"council" => Ok(17),` | `Council v0.2.1` |

## Build

With Rust for `x86_64-pc-windows-gnu`:

    cargo build --release --offline

The program is `target/release/bot-turn.exe`. Rename it as in the table. The simulator's tests:

    cargo test --release --offline -p bot-sim --lib
    cargo test --release --offline --test recorded_requests
    cargo test --release --offline --bin bot-turn

They need `BOT_TEST_MEKS`, the folder `mekfiles/meks` of MegaMek's data, and `TREE_CLUB_MTF`, the file of the Quickdraw
QKD-4G in it.

## Use

    queen.exe <MegaMek data>/mekfiles/meks --serve

answers one request after another; without `--serve` it answers one and ends. It writes an index file beside itself; with
`--serve` it starts on that at once, before the first request.

`BOT_THREADS`, 1 to 8, is the number of threads Queen and Council search with. The default is 1. Decisions do not depend on it.

## Licence

GNU General Public License, version 3 or later. The simulator contains code derived from three files of
[MegaMek](https://github.com/MegaMek/megamek), under the same licence: `IdealHex.java`, `board/Coords.java` and
`LosEffects.java` in `megamek/common`. Copyright (C) The MegaMek Team and the authors named in those files.
