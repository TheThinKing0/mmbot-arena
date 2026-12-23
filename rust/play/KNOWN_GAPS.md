# What the simulator covers

The simulator follows the 2026 Core Rulebook for the games that Queen and Council can play in MegaMek: two-legged Meks, up to
8 in a game. [BOT_SUPPORT.md](../../package/BOT_SUPPORT.md) lists the weapons, equipment, terrain and actions. `play` refuses
designs and terrain outside that list; `play designs` prints the designs it takes.

## Not in these games

- Deployment: units begin where the start file puts them.
- Forced Withdrawal, ejecting and leaving the map. A game ends when a side has no Mek left, or at the round limit.
- TAG: no bot fires it, so it never helps indirect fire.
- C3 networks, A-Pods and B-Pods: a Mek that has them plays as if it had not.
- Special ammunition, weather, light, wind, minefields and all optional rules.

## Different from MegaMek

- A turn that a bot cannot play ends the game as unresolved. In MegaMek, Princess Fixed plays that turn.
- Battle value during a game is an estimate. It is right for lost armor and up to a quarter off once weapons are gone.
  Council reads it.
- A Mek that fell earlier in its move and then backs up or down a level makes a Piloting Skill Roll here and not in MegaMek.
  The same goes for some runs with a damaged gyro that end by dropping prone.
- An anti-missile system covers only the front arc, wherever it is mounted, and a Mek has at most one.
- Weapons in the legs of a Mek standing in Depth 1 water: MegaMek adds 1 to the number for partial cover against a target that
  also stands in Depth 1.
- The dice are not MegaMek's, so a single game cannot be compared with one there.

## How it was compared with MegaMek

The simulator's legal moves, target numbers and results of attacks, falls, heat and damage were compared with the patched
MegaMek case by case; the main differences found are above.
