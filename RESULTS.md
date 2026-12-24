# Bot results · MMBot Arena 0.1

The three bots of this release played each other in MegaMek itself, with the Core patch: PrincessFixed, Queen v0.1 and
Council v0.1. PrincessFixed against the original Princess is in [PRINCESS_FIXES.md](princess-fixes/PRINCESS_FIXES.md).

Note: All results are from release 0.1, future results will be provided for updated bots soon.

Each cell is the score of the bot in that row against the bot in that column. A draw counts as half a win.

## 1v1

| | Council v0.1 | Queen v0.1 | PrincessFixed |
|---|---:|---:|---:|
| Council v0.1 | - | 53.5% | 64.9% |
| Queen v0.1 | 46.5% | - | 54.0% |
| PrincessFixed | 35.1% | 46.0% | - |

| Pairing | Won-lost-drawn | 95% interval |
|---|---:|---|
| Council - Queen | 53-46-2 | [43.8%, 62.9%] |
| Council - PrincessFixed | 67-36-1 | [55.3%, 73.4%] |
| Queen - PrincessFixed | 54-46-0 | [44.3%, 63.4%] |

## 2v2

| | Council v0.1 | Queen v0.1 | PrincessFixed |
|---|---:|---:|---:|
| Council v0.1 | - | 70.0% | 71.0% |
| Queen v0.1 | 30.0% | - | 58.4% |
| PrincessFixed | 29.0% | 41.6% | - |

| Pairing | Won-lost-drawn | 95% interval |
|---|---:|---|
| Council - Queen | 70-30-0 | [60.4%, 78.1%] |
| Council - PrincessFixed | 71-29-0 | [61.5%, 79.0%] |
| Queen - PrincessFixed | 59-42-0 | [48.7%, 67.5%] |

## 4v4

| | Council v0.1 | Queen v0.1 | PrincessFixed |
|---|---:|---:|---:|
| Council v0.1 | - | 76.0% | 71.0% |
| Queen v0.1 | 24.0% | - | 50.0% |
| PrincessFixed | 29.0% | 50.0% | - |

| Pairing | Won-lost-drawn | 95% interval |
|---|---:|---|
| Council - Queen | 76-24-0 | [66.8%, 83.3%] |
| Council - PrincessFixed | 71-29-0 | [61.5%, 79.0%] |
| Queen - PrincessFixed | 50-50-0 | [40.4%, 59.6%] |

## Estimated Elo

| Bot | 1v1 | 2v2 | 4v4 |
|---|---:|---:|---:|
| Council v0.1 | 1588 [1530, 1651] | 1674 [1625, 1729] | 1671 [1611, 1739] |
| Queen v0.1 | 1546 [1489, 1605] | 1544 [1495, 1594] | 1487 [1435, 1540] |
| PrincessFixed | 1500 | 1500 | 1500 |
| Princess | - | 1450 [1405, 1493] | 1312 [1235, 1377] |

PrincessFixed is set to 1500 in every format, so a rating is the distance to her, with its 95% interval in brackets.

## What the numbers show

Council beats PrincessFixed in all three formats, and Queen in 2v2 and 4v4. Its lead over Queen in 1v1 is within chance.
Queen and PrincessFixed are too close to call in every format.

## How the games were played

- Every pairing played until it had at least 100 finished games in each format.
- Each start was played twice with the same dice seed, the bots swapping sides.
- The two forces have different Mek designs with Battle Value within 3% of each other: 20 to 100 tons, gunnery 2
  to 5, piloting 3 to 6. About half the starts begin at short range, the others at long range.
- Boards are one to four standard map sheets, from 16x17 hexes up to 32x34, 16x51 and 48x17.
- Forced Withdrawal and auto-eject are off.

## Speed

Time per decision against PrincessFixed, each bot on one CPU of an AMD Ryzen 7 9800X3D. Usual is the median; one
decision in ten takes longer than the time under Slow.

2v2

| Bot | Move, usual | Move, slow | Fire, usual | Fire, slow |
|---|---:|---:|---:|---:|
| PrincessFixed | 370 ms | 1,153 ms | 10 ms | 67 ms |
| Queen v0.1.2 | 70 ms | 261 ms | 23 ms | 128 ms |
| Council v0.1.2 | 112 ms | 315 ms | 23 ms | 127 ms |

4v4

| Bot | Move, usual | Move, slow | Fire, usual | Fire, slow |
|---|---:|---:|---:|---:|
| PrincessFixed | 202 ms | 1,030 ms | 5.2 ms | 55 ms |
| Queen v0.1.2 | 111 ms | 433 ms | 14 ms | 93 ms |
| Council v0.1.2 | 220 ms | 832 ms | 21 ms | 113 ms |

6v6

| Bot | Move, usual | Move, slow | Fire, usual | Fire, slow |
|---|---:|---:|---:|---:|
| PrincessFixed | 182 ms | 529 ms | 4.2 ms | 47 ms |
| Queen v0.1.2 | 288 ms | 865 ms | 12 ms | 84 ms |
| Council v0.1.2 | 766 ms | 2,429 ms | 30 ms | 133 ms |

8v8

| Bot | Move, usual | Move, slow | Fire, usual | Fire, slow |
|---|---:|---:|---:|---:|
| PrincessFixed | 89 ms | 387 ms | 3.3 ms | 53 ms |
| Queen v0.1.2 | 429 ms | 1,226 ms | 14 ms | 73 ms |
| Council v0.1.2 | 695 ms | 3,910 ms | 45 ms | 170 ms |

Council can use up to eight threads and gives the same answer on any number. The other bots use one thread.

## Unresolved games

The simulator and bridge still contain known bugs, and some bot vs bot games throw an error and leave the game
unresolved. For the 100-game panels we rerolled those games to hit the full intended sample size. These will be fixed
in the v0.2 release.
