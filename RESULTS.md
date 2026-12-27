# Bot results · MMBot Arena 0.1.3

The three bots of this release played each other in MegaMek itself, with the Core patch: PrincessFixed, Queen v0.1.3 and
Council v0.1.3. PrincessFixed against the original Princess is in [PRINCESS_FIXES.md](princess-fixes/PRINCESS_FIXES.md).

Note: All results are from release 0.1.3.

0.1.4: We did not run another full round robin. In 400 simulator games Queen v0.1.4 scored 56% against Queen v0.1.3
(approximately 40 Elo) but takes significantly longer to think.

Each cell is the score of the bot in that row against the bot in that column. A draw counts as half a win.
Undecided games do not count.

## 1v1

| | Council v0.1.3 | Queen v0.1.3 | PrincessFixed |
|---|---:|---:|---:|
| Council v0.1.3 | - | 65.0% | 68.6% |
| Queen v0.1.3 | 35.0% | - | 65.0% |
| PrincessFixed | 31.4% | 35.0% | - |

| Pairing | Won-lost-drawn | Undecided | 95% interval |
|---|---:|---:|---|
| Council - Queen | 39-21-0 | 0 | [52.4%, 75.8%] |
| Council - PrincessFixed | 40-18-1 | 1 | [56.0%, 79.0%] |
| Queen - PrincessFixed | 39-21-0 | 0 | [52.4%, 75.8%] |

## 2v2

| | Council v0.1.3 | Queen v0.1.3 | PrincessFixed |
|---|---:|---:|---:|
| Council v0.1.3 | - | 61.0% | 65.8% |
| Queen v0.1.3 | 39.0% | - | 65.0% |
| PrincessFixed | 34.2% | 35.0% | - |

| Pairing | Won-lost-drawn | Undecided | 95% interval |
|---|---:|---:|---|
| Council - Queen | 36-23-0 | 1 | [48.3%, 72.4%] |
| Council - PrincessFixed | 39-20-1 | 0 | [53.2%, 76.6%] |
| Queen - PrincessFixed | 39-21-0 | 0 | [52.4%, 75.8%] |

## 4v4

| | Council v0.1.3 | Queen v0.1.3 | PrincessFixed |
|---|---:|---:|---:|
| Council v0.1.3 | - | 55.1% | 75.9% |
| Queen v0.1.3 | 44.9% | - | 79.7% |
| PrincessFixed | 24.1% | 20.3% | - |

| Pairing | Won-lost-drawn | Undecided | 95% interval |
|---|---:|---:|---|
| Council - Queen | 32-26-1 | 1 | [42.5%, 67.1%] |
| Council - PrincessFixed | 44-14-0 | 2 | [63.5%, 85.0%] |
| Queen - PrincessFixed | 47-12-0 | 1 | [67.7%, 88.0%] |

## Estimated Elo

| Bot | 1v1 | 2v2 | 4v4 |
|---|---:|---:|---:|
| Council v0.1.3 | 1665 [1598, 1742] | 1639 [1564, 1719] | 1726 [1638, 1823] |
| Queen v0.1.3 | 1582 [1521, 1649] | 1584 [1516, 1660] | 1710 [1637, 1794] |
| PrincessFixed | 1500 | 1500 | 1500 |

PrincessFixed is set to 1500 in every format, so a rating is the distance to her, with its 95% interval in brackets.

## What the numbers show

Queen and Council beat PrincessFixed in all three formats. Council's lead over Queen is beyond chance in 1v1 and within
chance in 2v2 and 4v4.

## How the games were played

- Every pairing played 60 games in each format.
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
