# PrincessFixed: changes to MegaMek's Princess

PrincessFixed is MegaMek's own bot, Princess, with 30 bug fixes and speedups. The kit ships it as a
separate bot beside the untouched original, and every fix is a separate patch file in the source archive, in
`princess-fixes/`. The fixes do not need our Core rules patch, except 20 (Core fix 0001), 21 (0101 and 0102) and 24
(0027), which call rule methods that it adds.

## The fixes

Page numbers refer to the Core Rulebook. Fixes 09, 11, 16, 20, 21 and 24 read the rules in play, so their numbers
follow the game's rules system. Files are in `megamek/client/bot/princess` unless a path is given.

The patches apply in number order. Taken singly, some need earlier ones: 07 and 15 need 02; 09 and 10 need 01; 11
needs 10; 17 needs 02 and 08; 18 and 23 need 15; 24 needs 06; 30 needs 28. Fix 22 has no effect without 07.

### Speed only (no decision changes)

- 01: To find the damage of a certain hit, she first works out the whole to-hit number and does not use it. The
  damage is computed directly. `WeaponFireInfo` ([#10006](https://github.com/MegaMek/megamek/issues/10006))
- 02: She repeats the same sight lines, piloting rolls and target values while ranking one unit's moves. They are
  kept for the ranking pass. `FireControl`, `PathRanker` ([#10007](https://github.com/MegaMek/megamek/issues/10007))
- 03: Before each move she checks on her background thread every 100 ms. The thread now wakes her when it is ready.
  `Precognition` ([#10008](https://github.com/MegaMek/megamek/issues/10008))
- 14: Before each move she plans a volley for every pair of enemy and friendly units and does not use the result.
  That work is removed. `BasicPathRanker`
- 22: The odds of a path are looked up with a copy of it, which no longer finds them once fix 07 stores them by route.
  The path itself is used, so its rolls are not worked out twice. `BasicPathRanker`

### Calculations and timing

- 04: She plans attacks on moving units as if they were immobile and facing north. Targets keep their own state.
  `EntityState` ([#10009](https://github.com/MegaMek/megamek/issues/10009))
- 05: She scores weapons without ammunition from the hex she is leaving. The planned hex is used, and torso twists
  are tried on the planned state. `FireControl`
- 06: Woods and smoke between two units count twice in the to-hit estimate. They count once. The patch updates
  MegaMek's `FireControlTest.testGuessToHitModifierHelperForAnyAttack` to the new value. `FireControl`
- 07: Piloting-roll odds are stored by end hex and facing, so a safe route can get the odds of a risky one. They are
  stored per route. `PathRanker`
- 08: She plans a torso twist and an arm flip in the same turn. The rules allow one or the other (p. 62), so the
  flip is tried only with the torso facing forward. `FireControl`, `MultiTargetFireControl`
- 09: She counts 1 point per SRM or ATM missile and tests armor with the whole volley. Missiles count their real
  damage, and each damage group is tested alone (pp. 74, 181-182, 186). `WeaponFireInfo`, `FireControl`
- 10: Weapons stay in the firing mode she tried last. It is restored after each trial, and Ultras and Rotaries pick
  their rate by the to-hit number of the shot weighed. `WeaponFireInfo`, `FireControl`, `MultiTargetFireControl`
- 11: She counts one shell's heat for rapid fire and fires Ultras singly at high to-hit numbers. All shells make heat,
  and jam-free Ultras fire at the full rate, or singly to save heat (pp. 182-183). Same files as 10
- 12: She rates LRM shots from an MML as certain at 1 hex and impossible at 2 to 6. Minimum range comes from the
  loaded ammunition (pp. 67, 186). `FireControl`
- 13: Her movement estimate gives an MML range 0 and an ATM range 15. The longest range among the ammunition left is
  used (pp. 186, 252). `ArtilleryReach`
- 15: She lowers her heat limit for a move but weighs the reduced volleys as if she had not moved. The planned state
  carries the heat of the move (p. 102). `EntityState`, `FireControl`, `BasicPathRanker`
- 16: She estimates punches at +0 and kicks at -2, checks one leg and ignores actuator damage when counting damage.
  These, and the arc and reach of arm-held weapons, follow the rules (pp. 77, 81-82). `FireControl`, `PhysicalInfo`
- 17: She applies a unit's present stance and water depth to every path. Sight, cover, twist and arm flip use the
  end of the path (pp. 51, 56, 62, 66). `FireControl`, `BasicPathRanker`, `megamek/common/LosEffects`
- 18: She plans the weapons of both arms for a prone 'Mech and loses one arm's shots. Each choice of propping arm is
  weighed (p. 67). `FireControl`, `MultiTargetFireControl`
- 19: She tests armor with physical damage already cut by the chance to hit, gives both punches one arm's damage and
  reads the right leg's armor for the left. All three are corrected. `megamek/client/bot/PhysicalCalculator`
- 20: She never twists the torso for a physical attack. An unused twist is spent when it allows a better attack
  (pp. 61-62, 76). `PhysicalCalculator`, `PhysicalOption` in `megamek/client/bot`
- 21: She treats a step onto ice over water as the likely loss of the 'Mech. That hazard is gone under rules where ice
  does not break (p. 124, errata v0.2). `BasicPathRanker`
- 23: She ignores the extra cooling of submerged heat sinks, up to 6 points a turn. The water a move ends in is
  counted (p. 103). `FireControl`
- 24: She swaps light and heavy smoke, leaves out stealth armor, gives Apollo -1 and lets a targeting computer help
  LB-X cluster rounds. All follow the rules, as does the Core cap of 2 for smoke plus woods (pp. 124, 197, 200).
  `FireControl`
- 25: She keeps only the longest path to each end hex and facing, which hides walking there or standing still. Both
  are listed for 'Mechs (pp. 44, 69). `PathEnumerator`
- 26: Her list of moves can be out of date after a failed attempt to stand, or when another unit has just left a hex.
  It is renewed before each move. `Princess`
- 27: A unit that sees enemies but has no shot heads for hexes where enemies stood on earlier turns. It heads for the
  present positions of visible enemies. `PathEnumerator`
- 28: An event that arrives just before a move can stay unread, so she plans on the previous phase. Waiting events
  are read first. `Precognition`
- 29: She gives up her own fire to spot when no friend can use it. She spots only if a friend has yet to act and has
  a working indirect-fire weapon with ammunition. `FireControl`
- 30: Her background thread clears her request to pause, so a move can wait until every queued path list is finished.
  It pauses after the list in hand, and she finishes the rest herself. `Precognition`

## Strength against Princess Original

| Format | Games | Win-draw-loss | Score | 95% interval |
|---|---|---|---|---|
| 2v2 | 97 | 55-1-41 | 57.2% | [50.8%, 63.8%] |
| 4v4 | 95 | 71-0-24 | 74.7% | [66.0%, 81.8%] |

Both bots play on the same MegaMek build with the Core patch. A draw counts as half a win.

## Speed

Time per decision against PrincessFixed, each bot on one CPU of an AMD Ryzen 7 9800X3D. Usual is the median; one
decision in ten takes longer than the time under Slow.

| Format | Bot | Move, usual | Move, slow | Fire, usual | Fire, slow |
|---|---|---:|---:|---:|---:|
| 2v2 | Princess Original | 395 ms | 1,725 ms | 5.4 ms | 80 ms |
| 2v2 | PrincessFixed | 334 ms | 1,192 ms | 11 ms | 58 ms |
| 4v4 | Princess Original | 302 ms | 1,461 ms | 3.0 ms | 25 ms |
| 4v4 | PrincessFixed | 201 ms | 1,073 ms | 6.3 ms | 55 ms |

## Known limits

Aircraft strikes on ground targets still score weapons without ammunition from the units' present positions. Fix 05
does not cover them.
