# Bot results · MMBot Arena 0.4

The three bots of this release played each other in MegaMek itself, with the Core patch: PrincessFixed, Queen v0.4 and
Council v0.4. PrincessFixed against the original Princess is in [PRINCESS_FIXES.md](princess-fixes/PRINCESS_FIXES.md).

Each cell is the score of the bot in that row against the bot in that column. A draw counts as half a win.
Undecided games do not count.

## 1v1

| | Council v0.4 | Queen v0.4 | PrincessFixed |
|---|---:|---:|---:|
| Council v0.4 | - | 48.3% | 77.3% |
| Queen v0.4 | 51.7% | - | 78.7% |
| PrincessFixed | 22.7% | 21.3% | - |

| Pairing | Won-lost-drawn | Undecided | 95% interval |
|---|---:|---:|---|
| Council - Queen | 41-44-1 | 2 | [39.0%, 57.5%] |
| Council - PrincessFixed | 68-20-0 | 0 | [68.2%, 85.2%] |
| Queen - PrincessFixed | 68-18-1 | 1 | [70.1%, 87.2%] |

## 2v2

| | Council v0.4 | Queen v0.4 | PrincessFixed |
|---|---:|---:|---:|
| Council v0.4 | - | 52.3% | 71.8% |
| Queen v0.4 | 47.7% | - | 81.8% |
| PrincessFixed | 28.2% | 18.2% | - |

| Pairing | Won-lost-drawn | Undecided | 95% interval |
|---|---:|---:|---|
| Council - Queen | 45-41-1 | 1 | [41.5%, 63.2%] |
| Council - PrincessFixed | 62-24-1 | 1 | [63.1%, 80.7%] |
| Queen - PrincessFixed | 72-16-0 | 0 | [72.7%, 89.8%] |

## 4v4

| | Council v0.4 | Queen v0.4 | PrincessFixed |
|---|---:|---:|---:|
| Council v0.4 | - | 47.2% | 85.2% |
| Queen v0.4 | 52.8% | - | 76.1% |
| PrincessFixed | 14.8% | 23.9% | - |

| Pairing | Won-lost-drawn | Undecided | 95% interval |
|---|---:|---:|---|
| Council - Queen | 41-46-1 | 0 | [35.8%, 58.0%] |
| Council - PrincessFixed | 75-13-0 | 0 | [78.4%, 92.0%] |
| Queen - PrincessFixed | 67-21-0 | 0 | [67.0%, 84.1%] |

## Estimated Elo

| Bot | 1v1 | 2v2 | 4v4 |
|---|---:|---:|---:|
| Council v0.4 | 1714 [1643, 1796] | 1702 [1636, 1779] | 1753 [1694, 1822] |
| Queen v0.4 | 1726 [1658, 1809] | 1716 [1656, 1785] | 1744 [1675, 1821] |
| PrincessFixed | 1500 | 1500 | 1500 |

PrincessFixed is set to 1500 in every format, so a rating is the distance to her, with its 95% interval in brackets.

## How the games were played

- Every pairing played 88 games in each format, from 44 starts.
- Each start was played twice with the same dice seed, the bots swapping sides.
- Both sides have the same Mek designs, with gunnery 4 and piloting 5.
- Boards are 16x17 hexes. One start in four is in a town.
- Half the starts use simultaneous fire.
- The bots are those of 0.4, without its late fix for the active probe crash.

## Speed

Time per decision against PrincessFixed, each bot on one CPU of an AMD Ryzen 7 9800X3D. Usual is the median; one
decision in ten takes longer than the time under Slow.

2v2

| Bot | Move, usual | Move, slow | Fire, usual | Fire, slow |
|---|---:|---:|---:|---:|
| PrincessFixed | 385 ms | 1,221 ms | 11 ms | 59 ms |
| Queen v0.1.3 | 44 ms | 197 ms | 22 ms | 134 ms |
| Council v0.1.3 | 69 ms | 211 ms | 25 ms | 92 ms |

4v4

| Bot | Move, usual | Move, slow | Fire, usual | Fire, slow |
|---|---:|---:|---:|---:|
| PrincessFixed | 202 ms | 1,115 ms | 7 ms | 57 ms |
| Queen v0.1.3 | 58 ms | 259 ms | 17 ms | 116 ms |
| Council v0.1.3 | 117 ms | 372 ms | 18 ms | 104 ms |

6v6

| Bot | Move, usual | Move, slow | Fire, usual | Fire, slow |
|---|---:|---:|---:|---:|
| PrincessFixed | 185 ms | 544 ms | 3.8 ms | 48 ms |
| Queen v0.1.3 | 164 ms | 563 ms | 17 ms | 90 ms |
| Council v0.1.3 | 299 ms | 916 ms | 19 ms | 125 ms |

8v8

| Bot | Move, usual | Move, slow | Fire, usual | Fire, slow |
|---|---:|---:|---:|---:|
| PrincessFixed | 87 ms | 474 ms | 3.5 ms | 57 ms |
| Queen v0.1.3 | 158 ms | 609 ms | 25 ms | 103 ms |
| Council v0.1.3 | 279 ms | 865 ms | 17 ms | 58 ms |

Queen and Council can use up to eight threads and give the same answer on any number. PrincessFixed uses one
thread. With eight threads a usual move takes Queen 17, 24, 56 and 62 ms and Council 37, 67, 163 and 156 ms at these four
sizes.

## Undecided games

A game without a winner after 150 rounds counts as undecided.
