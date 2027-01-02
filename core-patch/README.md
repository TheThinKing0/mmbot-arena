# MegaMek patches for Core Rules

These 236 patches apply to MegaMek `48e12d635515`. Page numbers refer to the 2026 Core Rulebook with errata v0.2 unless another book is named.

The first section fixes bugs that exist in MegaMek and affect all rules systems. The next three sections cover patches to existing Core rules, additional Core rules added to MegaMek, and implementing Core buildings and bridges. The last section contains changes specific to MMBot Arena and should never be used in other versions of MegaMek.

[MegaMek bugs](#megamek-bugs) · [Core patches](#patches-to-existing-core-rules) · [Additional Core rules](#additional-core-rules) · [Buildings and bridges](#buildings-and-bridges) · [MMBot Arena changes](#mmbot-arena-changes) · [Minor bugs](#minor-bugs-left-unpatched)

In the patch archive, `sh make-patched.sh TREE --through bugs` applies the first section. `TREE` is a clean MegaMek checkout. The other stops are `core`, `new` and `buildings`, and each one includes the previous sections. PowerShell uses `.\make-patched.ps1 TREE -Through core`. To apply only up through a particular patch, copy the archive and trim `fixes/series.txt` after that filename, keeping all earlier entries, and run `sh make-patched.sh TREE` in the copy.

A specific subject can appear in several patches. Always apply patches in the order in `fixes/series.txt` or the code will not function properly. **Needs** lists which patches are prerequisites for each patch. **Code** counts Java lines added and removed (outside of tests). **Tests** names test files changed, including shared fixtures.

## MegaMek bugs

### Server

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [001](fixes/001-server-off-board-step.patch) | A move with a step off the map no longer stops the game. | — | +2 / −1 | `MovePathTest` |
| [002](fixes/002-server-departed-player.patch) | An observer who disconnects as a phase starts no longer holds up the game. | — | +6 / −1 | `ReadyBroadcastTest` |
| [003](fixes/003-server-missing-carrier.patch) | The round report no longer stops the game when the unit carrying a rescued pilot has left the map. | — | +17 / −12 | `ServerReportsHelperTest` |
| [004](fixes/004-server-carrier-exit.patch) | A unit forced off the map by a push, charge or skid takes the pilots it picked up with it. Prisoners count as captured. | — | +39 / −22 | `TWGameManagerTest` |
| [005](fixes/005-server-join-during-phase.patch) | A player joining or returning during a report no longer closes it for everyone. After a saved game loads, the first player back can still advance a phase that nobody can finish. | — | +13 / −1 | `LiveReportJoinTest` |
| [006](fixes/006-server-skip-walk-on.patch) | Skipping one unit's walk onto the map no longer costs the player the turns of the other units. Core p. 224. | — | +22 / −0 | `RepeatDeploymentRefusedTest` |
| [007](fixes/007-server-end-phase-error.patch) | A bot that joins in the End Phase or encounters an error there still signals Done, so the other players can finish the round. | — | +16 / −7 | `BotClientTest` |
| [008](fixes/008-server-pending-attacks.patch) | On rejoining, a player gets team initiative and pending charges and deaths from above in declaration order before the phase opens. An empty list clears old orders. In double-blind play the list omits unseen attackers and unseen targets still in play. Core pp. 61, 78–80, 195–196. | 005 | +59 / −14 | `DisplacementSnapshotTest` |

### Battle Value

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [014](fixes/014-value-explosive-value.patch) | A destroyed Gauss rifle or other explosive equipment no longer lowers a Mek’s Battle Value during play. | — | +1 / −1 | `MekExplosiveEquipmentBVTest` |
| [015](fixes/015-value-lost-equipment.patch) | Equipment on a blown-off limb or in a breached location no longer adds to a Mek’s Battle Value during play. | — | +3 / −3 | `MissingArmBVTest` |

### Combat

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [009](fixes/009-combat-backward-after-fall.patch) | A Mek that fell and stood up earlier in the turn still makes a Piloting Skill Roll to move backward over a level change. Core pp. 46, 115. | — | +2 / −2 | `BackwardStepAfterStandingTest` |
| [010](fixes/010-combat-club-search.patch) | A Mek that has lost an arm cannot pick up a club. Core p. 79. | — | +5 / −0 | `FindClubActionTest` |
| [011](fixes/011-combat-landing-floor.patch) | After a death from above, the attacker lands on the floor of the new hex or on its ice. A jump out of water could leave the Mek hanging above the ground, unable to walk. Core pp. 50, 80. | — | +7 / −0 | `EntityTest` |
| [012](fixes/012-combat-liquid-hit-side.patch) | A prone Mek in hazardous liquid no longer stops the game. One roll determines which side takes the damage. Tactical Operations Advanced Rules p. 47. | — | +5 / −1 | `ProneLiquidHitTest` |
| [013](fixes/013-combat-guided-target.patch) | When an anti-missile system chooses which missiles to engage, the damage estimate now accounts for hostile ECM at the missiles’ target. It could use an unrelated unit’s position. Core pp. 192, 197, 200, 206. | — | +2 / −3 | `GuidedSalvoTest` |

### Buildings and tests

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [016](fixes/016-minor-collapse-remnants.patch) | A collapsed building hex loses its former class and armor when it becomes rubble. Core pp. 135-137. | — | +2 / −0 | `BuildingTest` |
| [017](fixes/017-minor-force-test.patch) | **Test only.** The force numbering test gives the same result regardless of which factions earlier tests loaded. Nothing changes in play. | — | — | `ForceStringRefreshTest` |
| [018](fixes/018-minor-atmosphere-test.patch) | **Test only.** The test for accidental fires in a flammable atmosphere now runs under Total Warfare. It could fail when Core Rules was selected. Nothing changes in play. Core p. 123 and Tactical Operations Advanced Rules p. 54. | — | — | `FlammableAtmosphereFireTest` |

### Other changes

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [018a](fixes/018a-display-unarmed-pilot.patch) | Viewing an unarmed ejected pilot could fail when MegaMek looked up the missing weapon. The unit view now shows that the pilot has no primary weapon, range modifiers or weapon damage. | — | +10 / −3 | `InfantryTROViewTest` |

## Patches to existing Core rules

### Turns

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [022](fixes/022-move-inactive-attacks.patch) | A Mek that is shut down or has an unconscious pilot gets no turn to fire weapons, designate a target with TAG or make a physical attack. Core pp. 39-41, 44, 49, 53, 104, 200. | — | +6 / −0 | `RulesGameTest` |
| [023](fixes/023-move-pilot-knockout.patch) | A knocked-out Mek pilot cannot continue after a fall. In Mek-only games with ordinary alternating turns, the server also removes spare movement turns after a knockout. A pilot hurt during Heat rolls for consciousness before the End Phase. Core pp. 39–41, 49, 98, 107, 117. | 019 | +78 / −0 | `TWGameManagerTest` |
| [024](fixes/024-move-equipment-switches.patch) | A Mek pilot cannot change settings while unconscious or in the round they wake up. During shutdown, a conscious pilot can still set the active heat sink count. In play, that choice is available during deployment, pre-end declarations and the End Phase and its report. Core pp. 103–104, 117. | 021 | +186 / −20 | `TWGameManagerEntityUpdateTest` |
| [025](fixes/025-move-attached-pods.patch) | An attached iNarc pod no longer gives a Mek a physical attack turn if it cannot brush the pod off. Core pp. 188, 193. | 004 | +3 / −2 | `TWGameManagerTest` |

### Movement

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [019](fixes/019-orders-declared-run.patch) | MegaMek could forget a declared run after a fall. The move still counts as running. A client can also mark a stand attempt as a run with `MovePath.setDeclaredRun(true)`. The movement display has no button for that choice. Core pp. 44–45, 51, 63, 102. | — | +82 / −1 | `RulesMovementTest` |
| [020](fixes/020-move-failed-booster.patch) | A Mek rolls for MASC and its supercharger before moving. A failure still counts as running. The pilot cannot add another booster when plotting again. Critical hits wait until movement ends and survive a saved game. Empty engine slots cannot take a hit. Core pp. 44–45, 204, 239. | 004 019 | +280 / −40 | `RulesMovementTest`<br>`TWGameManagerTest`<br>`GameTest` |
| [026](fixes/026-move-jump-declaration.patch) | A Mek cannot jump from prone or after standing, stepping or turning. A Mek that jumped cannot drop to the ground in the same turn. The check on starting a jump after ground movement no longer stops infantry. Core pp. 44–45, 50–51. | 019 025 | +36 / −0 | `TWGameManagerTest` |
| [027](fixes/027-move-jump-in-place.patch) | A Mek may jump into the hex it started in for 1 MP. Core p. 50. | 025 | +25 / −1 | `TWGameManagerTest` |
| [028](fixes/028-move-lost-leg.patch) | Losing a leg ends a Mek’s move. When checking for automatic pilot injury in a fall, count legs destroyed by the hit that caused it. Two lost legs suffice for a biped or tripod, four for a quad. Core pp. 90, 117, 127, 237–239. | 025 | +49 / −2 | `TWGameManagerTest` |
| [031](fixes/031-move-lateral-shift.patch) | A quad or tripod that has lost a leg cannot shift sideways, even when backing up. Core pp. 236-238. | 026 | +12 / −0 | `TWGameManagerTest` |
| [032](fixes/032-move-myomer-leg.patch) | Losing a leg could cancel working triple-strength myomer. Keep the MP bonus until a biped or tripod loses two legs or a quad loses four. Core pp. 90, 205, 237-238. | 025 031 | +17 / −3 | `TWGameManagerTest` |
| [034](fixes/034-move-paved-road.patch) | Pavement could cost a Mek extra MP, while a road could allow too steep a climb. Give pavement the road discount without raising the level limit. A converted QuadVee pays vehicle costs. Core pp. 46, 53, 122, 142. | 025 | +71 / −6 | `TWGameManagerTest` |
| [044](fixes/044-move-minimum-move.patch) | Minimum Movement is available only before a Mek spends any MP. Entering the map using Minimum Movement counts as running. Core pp. 49, 224. | 025 042 | +24 / −1 | `TWGameManagerTest` |
| [045](fixes/045-move-occupied-hex.patch) | On open ground, a Mek cannot end its move in another Mek’s hex, even if the other Mek is prone. It may pass through an immobile enemy Mek’s hex. See 047 for the superheavy exception. Core pp. 48–49. | 025 | +77 / −2 | `TWGameManagerTest` |
| [046](fixes/046-move-occupied-entry.patch) | A Mek could be refused entry through a friendly unit or a jump over an enemy. Check passage for the chosen movement mode in the deployment options and keep the stacking limit at the endpoint. Core pp. 48-50, 224, 240. | 019 042 043 045 | +84 / −8 | `TWGameManagerTest` |
| [047](fixes/047-fire-passage.patch) | A superheavy Mek blocks passage by Meks and tanks even when immobile. A superheavy Mek also cannot pass through a friendly Mek or tank at the same level. Core pp. 48–50, 224, 240. | 045 046 | +20 / −0 | `RulesMovementTest` |
| [050](fixes/050-move-destroyed-gyro.patch) | A destroyed gyro could leave a Mek waiting indefinitely off board. Destroy it when its walk-on turn arrives if it cannot enter. Its passengers have no hex in which to dismount. Core pp. 98, 224. | 006 021 023 030 042 043 | +24 / −1 | `TWGameManagerTest` |
| [051](fixes/051-move-booster-start.patch) | A Mek could enter the map before testing its boosters. Roll for MASC and the supercharger first. On failure the Mek stays off the map while its pilot plots again. Core pp. 37, 204, 224. | 020 041 043 | +25 / −0 | — |
| [052](fixes/052-move-booster-rest.patch) | Each turn a Mek rests MASC or its supercharger reduces that system’s count by one. Previously the first idle turn reduced it by two. Core p. 180. | 051 | +17 / −10 | `TWGameManagerTest` |
| [053](fixes/053-move-booster-critical.patch) | A MASC failure could miss reactive armor in a leg with no intact actuators. Include reactive armor among the slots that can take the critical hit. Core pp. 202, 204. | 020 051 | +92 / −19 | `TWGameManagerTest` |

### Falls and displacement

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [029](fixes/029-move-leg-actuators.patch) | Several actuator hits on one leg in a phase add their modifiers to a single Piloting Skill Roll unless the leg is destroyed. Core pp. 110-111, 245. | 025 | +10 / −3 | `TWGameManagerTest` |
| [030](fixes/030-move-failed-stand.patch) | A failed stand could cost a prone Mek its turn with a destroyed gyro. Count only MP spent turning and allow just one hexside even if a tripod can turn farther for the same cost. Core pp. 46, 98. | 025 | +6 / −1 | `TWGameManagerTest` |
| [036](fixes/036-move-fall-facing.patch) | A Mek that turns and then falls keeps the facing it paid for. If it falls in the hex it was leaving, the fall roll determines whether it lands on its front or back. Core pp. 46, 115. | 023 025 | +26 / −1 | `TWGameManagerTest` |
| [037](fixes/037-move-backward-distance.patch) | A Mek that fails a backward climb falls in the lower hex. Only hexes it entered count toward the distance moved, including when the step crosses the waterline. Core pp. 46, 51, 63, 115. | 009 020 025 | +29 / −5 | `TWGameManagerTest` |
| [040](fixes/040-move-missed-fall.patch) | A Mek missing a fall from above could leave its pilot injured automatically. The pilot now rolls as usual to avoid injury. Core pp. 116–117. | 025 037 | +6 / −1 | `TWGameManagerTest` |
| [041](fixes/041-move-run-then-drop.patch) | Dropping prone could let a Mek avoid the piloting roll for running with a damaged gyro or leg. Resolve the run before the voluntary drop. A failed roll replaces the drop with a fall. Core pp. 51, 98, 110–113. | 019 020 025 030 037 | +14 / −0 | `TWGameManagerTest` |

### Water and ice

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [033](fixes/033-terrain-bottom-terrain.patch) | Rubble on the bottom of a water hex still calls for a piloting roll. A Mek jumping into the hex makes its water roll first. Core pp. 47-48, 50, 122-123. | — | +39 / −2 | `WaterEntryPilotingRollTest` |
| [038](fixes/038-move-forced-water.patch) | A Mek pushed into deeper water could stop at the edge or make an unnecessary walking roll. Use the drop between floors for the fall. A charging or landing Mek still checks water on its own move. A failed landing roll drops it from the surface. Core pp. 45–46, 50–51, 78–80, 113–114. | 025 033 037 | +130 / −10 | `TWGameManagerTest` |
| [039](fixes/039-move-dry-landing.patch) | A Mek that falls out of water onto dry ground makes no hull breach check. Core p. 127. | 025 037 | +6 / −0 | `TWGameManagerTest` |
| [042](fixes/042-move-entry-checks.patch) | A Mek that fails its roll for running into water or entering rubble falls in the hex it entered. Turning after a jump into rubble does not cancel the roll. Core pp. 50-51, 113, 115, 122, 224. | 025 033 | +103 / −6 | `TWGameManagerTest` |
| [043](fixes/043-move-walk-on-cost.patch) | Walking onto the map into water costs no MP for a level change. Entry costs 2 MP at Depth 1 and 3 MP at Depth 2. Core pp. 48, 51, 224. | 019 020 025 041 042 | +36 / −5 | `TWGameManagerTest` |
| [048](fixes/048-move-jump-entry.patch) | A Mek jumping onto the map through water can use only the jets above the waterline in its entry hex. Core pp. 50, 224. | 043 | +20 / −1 | `TWGameManagerTest` |
| [073](fixes/073-physical-charge-depth.patch) | Water could give cover against a charge. Ignore shallow cover and check full immersion at the attacker's approach elevation, including when standing on ice. Core pp. 66, 77-78, 124, 240. | 054 055 056 | +28 / −1 | `PhysicalAttackDamageTest` |
| [075](fixes/075-physical-submerged-target.patch) | A fully submerged Mek cannot be the target of a death from above or a club swung from above water. Core pp. 77, 127. | 055 062 063 073 | +14 / −0 | `PhysicalAttackDamageTest` |
| [078](fixes/078-physical-landing-damage.patch) | A Mek that jumps out of water for a death from above makes no breach check for the water it left when it takes its own damage. Core pp. 79-80, 127. | 038 039 068 | +44 / −7 | `TWGameManagerTest` |
| [088](fixes/088-fire-water-ecm.patch) | Between Meks, the water surface blocks ECM and ECCM when the equipment and the affected Mek are on opposite sides. A wading Mek can be affected from either side. Core p. 196. | — | +81 / −3 | `ComputeECMTest` |
| [123](fixes/123-terrain-water-cover.patch) | A wet kicking leg could halve damage to a dry target. Check cover on the final physical hit table, including for a standing superheavy in Depth 2, and halve each damage group that hits underwater. Core pp. 66, 77, 127, 238, 240. | 054 066 068 | +249 / −38 | `PhysicalAttackDamageTest` |
| [124](fixes/124-terrain-submerged-fire.patch) | Direct fire from underwater could strike above the waterline. Against a standing Mek in partial water cover, including a superheavy in Depth 2, use the kick table for ordinary fire and reroll dry locations on the normal table for torpedoes. Core pp. 67, 127, 187, 240. | 082 | +41 / −3 | `ComputeToHitTest` |
| [125](fixes/125-terrain-leg-fire.patch) | A submerged weapon needs water at least one level deep along its entire line of fire. An aimed shot from underwater using the Kick Location Table can target only a leg of a wading Mek. Core pp. 62, 67, 70, 127. | 124 | +18 / −0 | `ComputeToHitTest` |
| [126](fixes/126-terrain-shifted-range.patch) | Underwater, a snub-nose PPC and a variable-speed pulse laser deal the damage of the next range bracket. The laser also uses that bracket’s attack modifier. Core p. 127. | 124 | +37 / −4 | `ComputeToHitTest` |
| [127](fixes/127-terrain-cockpit-air.patch) | If a fully submerged Mek has a torso-mounted cockpit, a life support hit in either side torso costs the pilot one hit each End Phase. Core pp. 98, 117, 127, 203. | — | +21 / −2 | `TWGameManagerTest` |

### Physical attacks

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [054](fixes/054-orders-large-charge.patch) | MegaMek could cancel a legal charge on a prone superheavy Mek. Use ordinary arm reach and choose the hit table by size, posture and level. A target already prone at declaration differs from one that falls later. Pushes now account for the tripod pilot and a superheavy attacker or target. Core pp. 77–78, 236, 240. | 021 | +170 / −18 | `RulesPhysicalTest` |
| [055](fixes/055-physical-physical-twist.patch) | MegaMek could skip a physical attack turn when a torso twist would bring the target within reach. Check every legal facing for a punch, club or physical weapon, including a tripod’s full turn. A Mek can use its remaining twist before attacking. Core pp. 61–62, 82, 236. | 054 | +101 / −3 | `PhysicalAttackDamageTest` |
| [056](fixes/056-physical-spotter-limbs.patch) | Spotting could penalize a Mek's physical attack and firing TAG could tie up its arm or leg. Remove both restrictions. Core pp. 70, 200. | 055 | +64 / −9 | `PhysicalAttackDamageTest` |
| [058](fixes/058-physical-cockpit-sensors.patch) | A Mek with a torso-mounted cockpit and all three sensors destroyed makes physical attacks at +4. Core p. 203. | 055 056 | +35 / −5 | `PhysicalAttackDamageTest` |
| [059](fixes/059-physical-prone-above.patch) | A punch at a prone Mek one level higher uses the Punch Location Table. A physical weapon that allows a choice of hit table still offers that choice for +4. Core pp. 77, 81. | 054 055 056 | +18 / −2 | `PhysicalAttackDamageTest` |
| [060](fixes/060-physical-reciprocal-push.patch) | A Mek cannot push the Mek that is pushing it. Core p. 83, errata v0.2. | 055 056 | +27 / −0 | `PhysicalAttackDamageTest` |
| [061](fixes/061-physical-built-in-weapons.patch) | A Mek with a built-in physical weapon may pick up a club. A hand missing by design does not stop a hatchet, sword or mace. A claw replaces only the hand on its own arm. Core pp. 79, 82, 194-195. | 055 056 | +59 / −8 | `PhysicalAttackDamageTest` |
| [062](fixes/062-physical-retractable-blade.patch) | A Mek can strike with a retractable blade even when the blade is retracted or the hand is missing. Core pp. 82, 194-195. | 055 056 | +25 / −4 | `PhysicalAttackDamageTest` |
| [063](fixes/063-physical-reversed-arms.patch) | A Mek cannot swing a physical weapon with an arm it has flipped to fire backward. Core p. 62. | 055 056 062 | +16 / −0 | `PhysicalAttackDamageTest` |
| [064](fixes/064-physical-location-choice.patch) | A lance and a club use the standard hit table. The attacker cannot choose the Punch or Kick Location Table for either. Core pp. 79, 81, 194. | 055 062 063 | +25 / −0 | `PhysicalAttackDamageTest` |
| [065](fixes/065-physical-talon-damage.patch) | With two intact talons, multiply the damage a death from above deals to the target by 1.5 and round up. Core p. 80. | 055 056 | +17 / −1 | `PhysicalAttackDamageTest` |
| [066](fixes/066-physical-vibroblade-heat.patch) | A deactivated vibroblade deals at most the damage of an active one before triple-strength myomer increases it. Core p. 196. | 055 062 063 | +21 / −7 | `PhysicalAttackDamageTest` |
| [067](fixes/067-physical-shield-coverage.patch) | A raised shield leaves rear-facing weapons free to fire. A Mek cannot kick, push or swing a weapon with a limb the shield covers. Only one shield may be raised. A shield leaves the head and rear exposed. Damage it absorbs does not count toward the piloting check, and a hit it absorbs even partly loses its armor-piercing check. Core pp. 195-196. | 055 056 | +112 / −6 | `PhysicalAttackDamageTest` |
| [068](fixes/068-physical-lance-check.patch) | A lance could miss its penetration check against a Mek. Check after resolving armor damage. On a charge, each working lance can add one internal point where the first group struck if armor remains. Core p. 194. | 067 | +73 / −41 | `TWGameManagerTest`<br>`CoreMeleeHarness` |
| [069](fixes/069-physical-enhanced-actuators.patch) | A charge or push benefits from working actuator enhancement systems. Both arm systems count in a push. Core p. 206. | 055 063 | +21 / −0 | `PhysicalAttackDamageTest` |
| [070](fixes/070-physical-mine-hits.patch) | Mines bypass shields. A shield or spikes still work in a breached location. Core pp. 195-196. | 067 068 | +41 / −3 | `TWGameManagerTest` |
| [071](fixes/071-physical-missing-location.patch) | A hit on a missing limb transfers inward before a lance checks for penetration. A Mek with a torso cockpit rerolls hits on a missing head. A kick from behind a quad can transfer to rear armor. Fall and mine damage still bypass shields when damage transfers inward. Core pp. 77-81, 86-90, 115, 194-196, 203, 238-239. | 055 057 070 | +125 / −7 | `PhysicalAttackDamageTest` |
| [072](fixes/072-physical-charge-reach.patch) | A Mek can charge an ordinary Mek at most one level above or below it. Measure from the level each stands on. For a superheavy target use the table in 054, which also allows a charge two levels down against a standing target. Core pp. 77–78, 240. | 054 055 | +19 / −0 | `PhysicalAttackDamageTest` |
| [074](fixes/074-physical-destroyed-target.patch) | A destroyed Mek could be pushed away by a charge or death from above. Leave it in place. A surviving attacker can still advance or land even if there is no target left to move. Core pp. 78, 80, 114. | 021 038 068 | +31 / −4 | `TWGameManagerTest` |
| [076](fixes/076-physical-cancelled-landing.patch) | MegaMek could cancel a charge against a target already prone at declaration. Only a later fall cancels it for being prone. If weapons fire destroys the target of a charge or death from above, the attacker may make another physical attack. A jumper lands before the Physical Attack Phase. Core pp. 78, 80, 240. | 054 055 | +95 / −2 | `PhysicalAttackDamageTest` |
| [077](fixes/077-physical-charge-approach.patch) | A Mek that stood up or moved backward earlier in the turn may still charge if its final approach is legal. Core pp. 51, 78. | 055 | +38 / −4 | `PhysicalAttackDamageTest` |
| [079](fixes/079-physical-advance-terrain.patch) | A charger checks rubble and, on a level change, sand unless following pavement. A Mek landing after a death from above checks rubble even if its target was destroyed before the attack. Core pp. 46, 50, 53, 78–80, 113, 122. | 033 038 068 074 076 | +43 / −0 | `TWGameManagerTest` |
| [080](fixes/080-physical-jump-clearance.patch) | A death from above needs enough Jumping MP to clear the target’s height, even if the hex is within range. Core p. 79. | 055 077 | +25 / −0 | `PhysicalAttackDamageTest` |
| [081](fixes/081-physical-landing-gyro.patch) | After a successful death from above, a Mek still rolls for leg or gyro damage on landing. A damaged heavy-duty gyro gives a +2 modifier regardless of how many hits it has taken. Core pp. 80, 110-111, 204. | 068 078 | +32 / −1 | `TWGameManagerTest` |
| [118](fixes/118-fire-quad-kicks.patch) | On a quad’s Kick Location Table, a roll of 1–3 hits a right leg from the front or rear and a front leg from either side. Core p. 239. | 068 070 | +21 / −0 | `TWGameManagerTest` |
| [120](fixes/120-fire-tripod-attacks.patch) | A tripod’s dedicated pilot gives −1 on physical attacks. A disabled pilot gives +2 instead. Attacks against a superheavy Mek get −1. Charges and deaths from above now include the pilot and target modifiers. Core pp. 64, 78–80, 236, 240. | 054 | +4 / −0 | `ChargeAttackActionTest` |

### Ranged attacks

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [021](fixes/021-physical-weapon-charge.patch) | Declaring a charge or death from above cancels pending orders to charge PPC capacitors and Bombast lasers and prevents new ones. Weapons keep any charge they already hold. A Mek also cannot start charging a weapon it has declared or fired this turn, or start a charge from the firing report through the end of the round. Core pp. 61, 78–79, 185, 188. | 020 | +186 / −3 | `TWGameManagerTest` |
| [057](fixes/057-physical-aimed-shots.patch) | An Ultra autocannon with one round left may make an aimed shot. A Mek can aim at an exposed location behind partial cover. A targeting computer adds +3 for aiming only against a mobile target. Core pp. 70, 182-183, 185, 200. | — | +118 / −9 | `RulesTargetTest` |
| [082](fixes/082-fire-indirect-cover.patch) | Indirect fire ignores the target’s partial cover on the spotter’s line of sight unless water or a building provides it. Core p. 66. | — | +28 / −0 | `ComputeToHitTest` |
| [083](fixes/083-fire-prone-support.patch) | A prone Mek with a breached arm must prop itself on the other arm to fire. Core pp. 67, 127. | — | +34 / −8 | `ComputeTest` |
| [084](fixes/084-fire-tag-targets.patch) | A Mek may fire several TAGs in one turn, all at the same target. Core pp. 190, 200. | — | +35 / −0 | `ComputeToHitIsImpossibleTest` |
| [085](fixes/085-fire-haywire-spotter.patch) | A Mek carrying a Haywire pod cannot spot for indirect fire. A hit with TAG still designates the target. Core p. 193. | — | +24 / −2 | `GameTest` |
| [086](fixes/086-fire-turret-primary.patch) | When a Mek fires at several targets, its turned turret’s arc counts as forward unless all the turret weapons are destroyed. Core pp. 61, 64. | — | +53 / −30 | `ComputeArcTest` |
| [093](fixes/093-fire-nemesis.patch) | The nearest visible friendly Mek with an enemy Nemesis pod on the line of fire draws eligible missiles. If they miss, they get no second attack against the original target. Core p. 194. | 084 | +201 / −26 | `MissileWeaponsHandlerTest` |
| [095](fixes/095-fire-ams-allocation.patch) | An anti-missile system spends a round as soon as it engages a hit. That round cannot fire again or explode in the bin. The system cannot fire if the pilot is unconscious. Core pp. 72, 95, 206. | — | +73 / −0 | `MissileWeaponsHandlerTest` |
| [096](fixes/096-fire-point-defense.patch) | An APDS could displace an AMS or use the wrong range modifier. Let both engage, spend the APDS round at assignment, count its distance and check each mount for immersion. Use the fixed cluster row for an intercepted Streak lock instead of rolling again. Core pp. 127, 187, 206. | 087 095 | +108 / −39 | `RulesEquipmentTest` |
| [097](fixes/097-fire-last-round.patch) | Ultra and rotary autocannons generate heat only for the rounds they fire. A rotary autocannon firing two shots jams on a roll of 2. Core pp. 72, 182-183. | 090 | +26 / −2 | `RACHandlerEdgeTest` |
| [098](fixes/098-fire-declared-ammo.patch) | Two attacks cannot use the same last round. An empty gun reloads only with the ammunition declared for that attack. A machine gun array can draw it from full-ton and half-ton bins together. Core pp. 61, 72, 190. | 021 090 | +127 / −6 | `MGAWeaponHandlerTest` |
| [101](fixes/101-fire-unarmored-hit.patch) | A rifle deals full damage to bare internal structure. If any armor remains on the facing hit, reduce the damage by 3, to a minimum of zero. Core p. 190, errata v0.2. | 090 | +3 / −1 | `RifleWeaponHandlerTest` |
| [102](fixes/102-fire-caseless.patch) | An autocannon cannot switch between caseless and other ammunition. With caseless ammunition an attack roll of 2 misses, disables the gun and calls for a critical hit check on the gun. Core pp. 191-192. | 098 | +85 / −0 | `TWGameManagerTest` |
| [103](fixes/103-fire-ammo-compatibility.patch) | For special ammunition, a mixed-tech Mek’s lobby choices follow the bin’s tech base unless the option allowing all ammunition is on. When firing, the weapon’s tech base controls, including for imported loads. Other Meks use the unit’s tech base. Core pp. 190–193, errata v0.2. | — | +105 / −1 | `AmmoTypeTest` |
| [116](fixes/116-fire-quad-posture.patch) | A damaged prone quad could fire from a leg it needs for support. Check both halves of split weapons and allow support from the rear legs when the front legs are gone. Core pp. 67, 238. | 004 028 031 | +22 / −1 | `TWGameManagerTest` |
| [117](fixes/117-fire-quad-standing.patch) | A quad could miss its −1 modifier when rolling to stand. Three destroyed legs prevent it from standing, but only four make every piloting roll fail. Core pp. 51, 90, 238. | 004 031 116 | +34 / −1 | `TWGameManagerTest` |
| [122](fixes/122-fire-tripod-arcs.patch) | A tripod’s side leg weapons fire out to their own sides. Twisting the torso does not turn the leg weapons. Partial cover protects the center leg too. Core p. 236. | — | +47 / −0 | `TripodPhysicalAttackArcTest` |

### Sight and cover

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [119](fixes/119-fire-superheavy-cover.patch) | A prone superheavy Mek could be treated as one level tall and receive partial cover. It occupies two levels and receives no partial cover. Core p. 240. | — | +26 / −3 | `TWGameManagerTest` |
| [128](fixes/128-terrain-smoke-cover.patch) | Light woods and heavy smoke in one hex no longer block sight by themselves. Woods and smoke together add at most +2 per hex. Fire outside a building counts as light smoke. Two levels of foliage still affect a standing superheavy Mek. Core pp. 57, 122, 124, 240. | 119 | +152 / −36 | `LosEffectsTest` |
| [131](fixes/131-terrain-split-side.patch) | When a shot follows a hex border, the chosen line of sight works both ways. The last hex on that line determines the side hit. Core pp. 56, 73. | 128 | +47 / −0 | `LosEffectsTest` |

### Equipment

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [087](fixes/087-fire-heavy-gyro.patch) | A LandAirMek in the air with a heavy-duty gyro crashes on the fourth gyro hit, not the third. Core pp. 98, 204. | — | +3 / −4 | — |
| [089](fixes/089-fire-signature-ecm.patch) | An ECM suite in a location blown off this phase works until phase end. Null Signature and Void Signature suppress its field. Active stealth armor and Void Signature also jam the Mek’s own electronics, including probes. Core pp. 86, 202, 209. | 053 | +74 / −3 | `RulesUnitsTest` |
| [090](fixes/090-fire-working-systems.patch) | A breached PPC capacitor loses its charge. A working one holds its charge without heat during shutdown. Stealth armor needs working ECM to generate heat. Void Signature needs active ECM and counts MP spent in place as one hex moved. An active Blue Shield cancels stealth systems. Core pp. 102, 127, 188, 202, 207, 209. | — | +131 / −8 | `MiscMountedTest` |
| [091](fixes/091-fire-radical-sinks.patch) | Each idle turn lowers a radical heat sink system’s count of consecutive uses by one. A destroyed system adds 1 heat for movement only when the Mek moves. Core pp. 180, 208-209. | 052 090 | +26 / −10 | `RulesHeatTest` |
| [092](fixes/092-fire-turret-lock.patch) | A damaged Mek turret could still turn, and a late order could change its arc after firing is declared. Lock it on a critical hit and allow turns in play only during the unit's torso-twist window. Core pp. 61, 205. | 021 024 086 | +31 / −0 | `TWGameManagerTest` |
| [094](fixes/094-fire-probe-slots.patch) | A Beagle active probe takes one critical slot. Older designs and saved games keep their two-slot probes. Core p. 250. | — | +28 / −0 | `LegacyProbeWidthTest` |
| [104](fixes/104-fire-damaged-joint.patch) | An armored hip or shoulder can save a limb from being blown off only if the joint has taken no critical hit. Core p. 207. | 020 | +18 / −2 | `TWGameManagerTest` |

### Damage and critical hits

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [099](fixes/099-fire-explosive-loads.patch) | Heavy flamer ammunition explodes for 5 damage per round. An unused coolant pod explodes for 2. Heavy flamer rounds also count as 5 damage when heat sets off the most dangerous ammunition. Core pp. 107, 184, 208, 240. | 090 | +45 / −3 | `RulesExplosionsTest` |
| [106](fixes/106-damage-explosive-slots.patch) | A destroyed location gets a critical hit check only if something there can still explode. All the hits from that check count, even after the first explosion. A lost limb cannot be blown off twice. Core pp. 87-91. | — | +121 / −1 | `TWDamageManagerTest` |
| [107](fixes/107-damage-critical-transfer.patch) | A critical hit stays in a location destroyed by the same hit. A through-armor critical on an already destroyed side torso travels inward with the damage. If only reactive armor remains in a surviving location, the critical transfers unless the armor roll is 2. Core pp. 91, 95, 202, errata v0.2. | — | +89 / −3 | `TWDamageManagerTest` |
| [109](fixes/109-damage-breach-timing.patch) | Equipment breached during ranged or physical attacks works until the phase ends. A hit on flooded equipment cannot set it off, but flooded ammunition can still explode. Core pp. 86, 127. | 070 | +52 / −1 | `TWGameManagerTest` |
| [110](fixes/110-damage-breached-shield.patch) | Flooding an arm does not by itself weaken its shield. Only damaged actuators reduce protection. Core pp. 127, 195-196. | 070 | +31 / −38 | `TWGameManagerTest` |
| [112](fixes/112-damage-composite-damage.patch) | Each pip lost from composite structure counts toward the 20 points of damage that force a Piloting Skill Roll. Core pp. 111, 205. | — | +15 / −4 | `TWDamageManagerTest` |
| [113](fixes/113-damage-harjel-repair.patch) | HarJel II and III split repairs as evenly as possible between damaged front and rear torso armor. They can repair a bare facing if the other still has armor. Armor lost to CASE or CASE II counts too. Core pp. 96-97, 208. | — | +42 / −12 | `TWDamageManagerTest` |
| [114](fixes/114-damage-floating-critical.patch) | A second roll of 2 could move a floating critical away from the torso it just selected. Use that roll for location only. Carry a floating critical with excess damage while checking explosives locally. When a shield intercepts it, reduce absorption and capacity without damaging an equipment slot. Core pp. 95, 196. | 067 068 070 107 | +97 / −8 | `TWGameManagerTest` |
| [115](fixes/115-damage-split-mount.patch) | A weapon split between the center and one side torso keeps working when damage from the opposite side transfers to the center. Core pp. 88-89, 184. | — | +32 / −6 | `TWDamageManagerTest` |
| [121](fixes/121-fire-paired-ammo.patch) | Matching ammunition bins in one superheavy critical slot explode together, even when the first bin is empty. Core pp. 96, 107, 240. | — | +60 / −5 | `EquipmentExplosionHandlerTest` |

### Heat

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [100](fixes/100-fire-bombast-heat.patch) | A bombast laser set to 12 damage generates 9 heat. Core p. 185. | 090 | +1 / −1 | `ISBombastLaserTest` |
| [105](fixes/105-damage-cooling-loss.patch) | Heat sinks in a severed limb stop cooling. Each critical hit on a partial wing takes away 1 point of cooling. Core pp. 90, 102, 204. | 067 | +47 / −2 | `TWDamageManagerTest` |
| [108](fixes/108-damage-heat-rolls.patch) | Inferno ammunition could explode before shutdown, and empty bins could trigger rolls. Check shutdown first without a piloting roll. Count live ammunition, including Inferno IV, and exclude coolant pods. Repeat checks only when new heat crosses a threshold. Resolve piloting rolls from explosion damage before consciousness checks. Core pp. 104-107, 110-111, 117, 190. | — | +237 / −79 | `HeatPhaseOutsideHeatTest` |
| [111](fixes/111-damage-xxl-jump.patch) | A Mek with an XXL engine and improved jump jets generates 1 heat per hex jumped, with a minimum of 3. Core pp. 45, 102, 204. | — | +15 / −1 | `TWGameManagerTest` |

### Terrain

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [035](fixes/035-fire-tripod-swamp.patch) | Under Core, a tripod pays 1 extra MP in swamp, like a biped or quad. Total Warfare costs are unchanged. Core p. 127. | 033 | +4 / −1 | `RulesTerrainTest` |
| [129](fixes/129-terrain-probe-smoke.patch) | Indirect fire could use the spotter’s probe range instead of the firing Mek’s. Count smoke within the firing Mek’s probe range, including the target hex. Deduct probe relief before reducing terrain for semi-guided missiles. Core pp. 124, 193. | 128 | +78 / −1 | `LosEffectsTest` |
| [130](fixes/130-terrain-rubble-type.patch) | All rubble costs 1 extra MP and calls for a piloting roll at +0, including ultra rubble. Core p. 122. | 033 035 | +5 / −4 | `RulesTerrainTest` |
| [132](fixes/132-terrain-swamp-jungle.patch) | Jungle could cost a Mek too much to cross. Light and heavy jungle cost the same as woods, even underwater. Low foliage gives no tree to use as a club. Core pp. 47–48, 79, 122, 127. | 033 035 130 | +33 / −3 | `RulesTerrainTest` |
| [134](fixes/134-terrain-movement-mode.patch) | A ProtoMek could get a Mek’s exemption from bogging. Use both unit type and movement mode for piloting rolls and bogging. Meks cross ordinary swamp without a bogging roll. QuadVees on tracks or wheels and airborne Land-Air Meks use their current movement mode. Core pp. 46, 48, 122–125, 127. | 033 035 130 132 | +48 / −13 | `WaterEntryPilotingRollTest` |
| [135](fixes/135-terrain-girder-search.patch) | A Mek in any rubble hex finds a girder for a club without a roll. Core p. 79. | 004 132 | +10 / −0 | `TWGameManagerTest` |

### Fire and smoke

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [049](fixes/049-move-burning-entry.patch) | Each burning hex a Mek enters adds 2 heat, including the first hex on the map and a jump back into the same hex. Core pp. 50, 102, 124, 224. | 042 043 | +38 / −2 | `TWGameManagerTest` |

### Weather and gravity

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [133](fixes/133-terrain-snow-cooling.patch) | Snow costs a Mek no extra MP. In the Heat Phase it removes 1 heat per leg the Mek still has, or 4 if prone. Core pp. 103, 125. | 035 130 132 | +28 / −2 | `RulesTerrainTest` |
| [136](fixes/136-terrain-night-infantry.patch) | At night conventional infantry cannot fire or spot beyond medium range unless it has the IR/EM optical implant. Core p. 121. | 082 124 | +38 / −0 | `ComputeToHitTest` |

### Artillery

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [137](fixes/137-artillery-scatter-arc.patch) | Arrow IV ground fire scatters half the margin of failure, rounded up, below 18 hexes and the full margin from 18 hexes. Use the launch arc. A Mek’s standard artillery cannon scatters half the margin, rounded up. It stops at the arc boundary unless either possible blast area contains a non-Mek. Core pp. 155, 181–183. | — | +114 / −9 | `ScatterTest`<br>`RulesArtilleryTest` |
| [138](fixes/138-artillery-blast-height.patch) | Blasts could hit submerged Meks or miss higher ones. Check the impact level and the level above. Use standing height to determine water cover. Core pp. 73, 181-182, 197, 240. | 004 102 137 | +88 / −10 | `TWGameManagerTest` |
| [139](fixes/139-artillery-clearance.patch) | Standard artillery cannon and Arrow IV impacts can clear mines in the hex struck, including after scatter. Roll 2D6 once for each player who laid mines there. Any result of 5 or more clears all fields in that hex. Core p. 156. | 137 | +40 / −8 | `ArtilleryInFlightSaveGameTest` |
| [140](fixes/140-artillery-homing-splash.patch) | A homing Arrow IV could escape its heat cost without a lock. Pay the heat and center the blast on the designated target, even on a miss. A unit hit directly does not take blast damage a second time. Core pp. 182, 190, 194. | 137 139 | +40 / −9 | `ArtilleryInFlightSaveGameTest` |
| [141](fixes/141-artillery-homing-nemesis.patch) | A homing Arrow IV could ignore a Nemesis pod. A Mek next to the intended target can draw the shot on a roll of 1–3 on one die. Ignore submerged carriers and pods placed by the firing team. Core pp. 190, 194. | 140 | +39 / −1 | `ArtilleryInFlightSaveGameTest` |
| [142](fixes/142-artillery-arrow-modifiers.patch) | A Mek firing Arrow IV takes the usual attack penalties for being prone or spotting. Core pp. 67, 70, 182. | 137 140 | +9 / −0 | `ArtilleryInFlightSaveGameTest` |
| [143](fixes/143-artillery-arrow-grid.patch) | An Arrow IV target hex and a unit count as two targets for the secondary target penalty, even if the game gives them the same number. Core pp. 64, 182. | 137 | +36 / −13 | `ComputeSecondaryTargetModTest` |

### Mines and Thunder

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [144](fixes/144-mines-thunder-scatter.patch) | Thunder launchers of classes 10–15 lay 10 points of mines. Class 20 lays 20. Launchers below class 10 cannot fire Thunder. A miss scatters like a cannon shot. Core pp. 156, 181-183, 193. | 137 | +112 / −5 | `AmmoTypeTest` |
| [145](fixes/145-mines-mine-depletion.patch) | A conventional minefield loses 5 points on a hit without changing its trigger number. Thunder reinforces only the firing player’s own fields, up to 30 points per player in a hex. Core pp. 156, 193. | 144 | +63 / −3 | `TWGameManagerTest` |
| [146](fixes/146-mines-mine-clearance.patch) | A missile launcher needs at least 15 potential damage to clear mines. On a hit, roll once for each player who laid mines there. Any roll of 5 or more clears the hex. Core p. 156. | 137 139 144 | +91 / −1 | `AmmoTypeTest` |
| [147](fixes/147-mines-mine-detection.patch) | An active probe could miss nearby conventional minefields. Check range and water at the end of movement, including the last hex. Interference at either the probe or the field can prevent discovery. Core pp. 156, 200, errata v0.2. | 020 144 | +59 / −0 | `ProbeRangeTest` |
| [148](fixes/148-mines-mine-visibility.patch) | All players see a minefield laid during play, even without line of sight. Core p. 156. | — | +4 / −0 | `TWGameManagerTest` |

## Additional Core rules

### Turns

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [173](fixes/173-orders-disabled-unit.patch) | At phase end, an immobile Mek is destroyed if all its ranged weapons are destroyed, hit or missing. Anti-missile systems do not count. Running out of ammunition alone does not qualify. Core pp. 49, 99. | 004 | +41 / −0 | `TWGameManagerTest` |
| [174](fixes/174-orders-stalemate.patch) | Two prone, legless and unarmed Meks draw only if neither can recover or deal damage and no pending event, terrain effect or victory condition can decide the game. Core pp. 41, 77. | — | +102 / −0 | `GameManagerTest` |
| [177](fixes/177-orders-initiative.patch) | With initiative streak compensation on, the side that comes last adds 1 to its Initiative Die, up to 6. The winner returns to zero. Observers do not count. Core p. 39. | — | +61 / −3 | `TeamTest` |

### Movement

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [149](fixes/149-orders-selected-boosters.patch) | Before moving, the player can choose MASC, the supercharger, both or neither, or let the distance decide. Core p. 204. | 019 020 | +143 / −5 | `MovementDisplayTest` |
| [171](fixes/171-terrain-mud-sand.patch) | Mud costs a Mek no extra MP. A biped running through mud rolls at −1 when it changes facing. Quads skip this roll. A Mek walking or running into sand across a level change rolls at +0. Core pp. 48, 113, 122, 124, 239. | 033 034 035 130 132 133 134 | +79 / −1 | `RulesTerrainTest` |

### Falls and displacement

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [157](fixes/157-orders-landing-choice.patch) | The server can ask the displaced unit’s controller for a hex. It accepts only an offered hex from that controller. Closing the window without confirming or letting time run out selects the first hex. See 158 for missed deaths from above and equally close legal hexes, and 160 for enabling the choice under Core. Core pp. 80–81. | 156 | +261 / −3 | `TWGameManagerCFRPacketQueueTest`<br>`DisplacementDialogTest` |
| [158](fixes/158-shared-queued-displacement.patch) | A push could move a target before a later kick. Resolve moves from pushes, charges and deaths from above in attack order after all physical attacks. Give the target’s player a choice on a missed landing or a tie. Reserve the attacker’s advance hex when another legal hex is available. Core pp. 76, 78–81, 114, 116. | 038 040 041 068 074 078 154 155 157 | +484 / −59 | `PushOrderTest` |
| [160](fixes/160-orders-domino.patch) | A fall could displace another Mek before the fallen Mek has a chance to stand and leave. Wait until its movement ends, preserve pending displacement across saves and charge no MP for a dodge. Core pp. 51, 113-114. | 046 074 079 157 158 | +250 / −13 | — |

### Water and ice

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [169](fixes/169-terrain-ordinary-ice.patch) | Ordinary ice cannot break or melt. It costs no extra MP and adds +1 to piloting rolls made for other reasons. A prone Mek cannot stand through intact ice in Depth 1 water. Core pp. 48, 51, 124, 127, errata v0.2. | 034 035 130 132 134 155 | +76 / −23 | `RulesTerrainTest` |

### Physical attacks

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [151](fixes/151-orders-charge-weapon.patch) | A charge can use either a lance or spikes. The player chooses when declaring the charge. Spikes can break only if used. Core pp. 78, 194, 196. | 067 068 070 071 | +167 / −13 | `ChargeAttackActionTest` |
| [152](fixes/152-orders-blade-power.patch) | The attacker chooses whether to activate a vibroblade for each swing, including a second swing by a Melee Master. An activated swing generates heat even on a miss. Core p. 196. | 123 151 | +44 / −11 | `TWGameManagerClubPsrTest` |
| [159](fixes/159-physical-spike-damage.patch) | Spikes cannot break twice or on a hit reduced to zero damage. Half a point of damage counts when checking spikes and lance penetration. Core pp. 90, 194, 196, 201-202, 205. | 068 151 | +32 / −4 | `TWGameManagerTest` |
| [162](fixes/162-physical-charge-run.patch) | A Mek that runs to charge with a damaged gyro or hip checks for that damage after the charge, even if it misses. Core pp. 78, 98, 110-111. | 021 041 068 081 158 | +21 / −1 | `TWGameManagerTest` |
| [163](fixes/163-physical-landing-gravity.patch) | A Mek landing in unusual gravity still rolls if its death from above was cancelled. A successful attack adds +2 to the separate gravity roll. Core pp. 79-80, 121. | 038 068 076 078 081 155 158 | +2 / −5 | `TWGameManagerTest` |
| [164](fixes/164-physical-moved-target.patch) | When a target moves away, a charging Mek could follow it. Keep the Mek in place, preserve the vehicle's advance and land a missed jump in the intended hex. Core pp. 78, 80. | 021 038 068 079 158 | +30 / −1 | `TWGameManagerTest` |
| [175](fixes/175-orders-punch-blade.patch) | A punch blade could extend on a hit the attacker did not want. The player chooses trigger locations for each arm before punching. This differs from the choice after a hit in Core p. 195. The second choice cannot depend on damage from the first punch. | 151 152 | +54 / −7 | `TWGameManagerClubPsrTest` |

### Ranged attacks

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [153](fixes/153-orders-named-spotter.patch) | Indirect fire could switch spotters. The player names the spotter with the attack. That unit need not act first and cannot be replaced at resolution. With artillery cannons in play, spotting to clear a hex does not also cover an artillery shot there. Core pp. 62, 64, 70. | 082 083 085 136 143 | +314 / −4 | `EntityTest`<br>`ComputeTest` |
| [165](fixes/165-fire-rotary-unjam.patch) | A Mek may try to unjam a rotary autocannon while standing still or using Walking MP, even in a charge. A fall does not cancel the attempt. Core pp. 183, 243. | 001 019 150 | +83 / −6 | `MovePathTest` |
| [178](fixes/178-orders-technical-officer.patch) | A conscious technical officer lets a superheavy tripod spot without the usual penalty, just as a second crew member in a command console does. Core pp. 203, 236. | — | +4 / −1 | `CrewTest` |

### Sight and cover

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [156](fixes/156-orders-sight-choice.patch) | For a shot along a hex border, the host can let the defender choose which hex the sight line crosses. The choice holds both ways for the turn. The prompt is off by default. It is available between opposing Meks in non-simultaneous Firing and Offboard phases with double-blind play off. Core pp. 56, 73. | 008 131 | +571 / −18 | `LosEffectsTest` |
| [161](fixes/161-orders-sight-preview.patch) | When the defender chooses a line of sight, the attacker sees the revised target number while aiming. Core p. 56. | 156 157 | +52 / −0 | `TWGameManagerCFRPacketQueueTest` |

### Heat

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [150](fixes/150-orders-shutdown.patch) | A shutdown order used to erase movement. A Mek shut down by choice or at deployment could get no turn to restart. Declare shutdown during movement and order a Startup in Pre-End Declarations. Both take effect in the Heat Phase. A restart uses the heat remaining after cooling. Without an order a voluntary shutdown continues. Core pp. 40, 104–105, errata v0.2. | 001 004 021 090 | +110 / −6 | `MovePathTest`<br>`TWGameManagerTest` |

### Terrain

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [154](fixes/154-terrain-weather-setup.patch) | Snow flurries could change the selected temperature and wind. Preserve both settings. Before deployment, apply the selected weather to each ground board, including boards in scenarios. Core pp. 120–125. | — | +254 / −10 | `PlanetaryConditionsTest` |
| [172](fixes/172-terrain-weather-effects.patch) | Rain, snow and wind add no attack modifier, including for vehicles. Wind affects landings, falls and smoke. Rain and snow prevent ignition. Each level of extreme heat adds 2 heat and raises heat check targets by 1. Cold reverses both effects. Temperature also changes pilot injury with damaged life support. External heat is capped at 15. Core pp. 79–80, 103–107, 120–125. | 108 154 155 158 166 167 168 170 | +138 / −15 | `PlanetaryConditionsTest` |

### Fire and smoke

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [166](fixes/166-terrain-fire-heat.patch) | Deliberate attacks on a flammable woods or jungle hex ignite it at phase end if they deal at least 4 heat or hit with at least 4 Inferno missiles. Count the two totals separately. Core p. 123. | 042 049 | +138 / −4 | `TWGameManagerTest` |
| [167](fixes/167-terrain-burning-hex.patch) | Fire stays in its hex. A fire already on the map heats Meks from the first turn. A hidden Mek is revealed when its hex catches fire. Core pp. 102, 121, 123-124, 230. | 128 129 154 166 | +89 / −5 | `TWGameManagerTest` |
| [168](fixes/168-terrain-inferno-fire.patch) | Inferno IV sets the impact hex and the surrounding hexes on fire unless rain or snowfall prevents it (see 172). Ice stays intact. Where nothing can burn, the fire goes out two turns later. Core pp. 123-124, 190, errata v0.2. | 154 166 167 | +58 / −2 | `TWGameManagerTest` |
| [176](fixes/176-orders-ignite-woods.patch) | A Mek can fire at woods or jungle to set the hex alight without the optional fire rule. Only Mek attacks count toward the phase’s heat total. Core p. 123. | 166 | +19 / −2 | `MapMenuIgnitionTest` |

### Weather and gravity

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [155](fixes/155-terrain-gravity.patch) | Unusual gravity leaves movement points and attack modifiers unchanged. Each jump needs a piloting roll at −1. Multiply fall damage by gravity and round up. Core pp. 79, 121. | 034 038 136 | +93 / −5 | `PathEnumeratorTest`<br>`MekJumpMPTest` |
| [170](fixes/170-terrain-visibility.patch) | Night no longer slows a Mek. Fog or blowing sand adds +1 to ranged attacks, including vehicle fire, without shortening sight. Only Meks make the sensor check to cancel the penalty for the turn. A working probe can cancel it within range. Core p. 121. | 154 | +105 / −18 | `WeaponAttackActionToHitTest`<br>`NightwalkerMovementTest` |

### Artillery

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [179](fixes/179-artillery-cannon-aim.patch) | A Mek cannot aim an artillery cannon or Arrow IV at a specific location. Indirect cannon fire needs a spotter, who may already be spotting that hex. The Arrow IV check also uses the named spotter when the launcher lacks line of sight. Core pp. 62, 70, 182–183, 200, 248. | 153 | +38 / −2 | `ComputeArtilleryTest` |
| [180](fixes/180-artillery-cannon-volley.patch) | Interleaved cannon shots could reserve ammunition in the wrong order. Group shots by target before reservation, keep each target’s declared spotter and use one sight line to the hex. Core pp. 56-57, 62, 64, 66, 72-74, 181. | 143 153 156 | +73 / −1 | `TWGameManagerArtilleryPacketTest` |
| [183](fixes/183-artillery-arrow-effects.patch) | Smoke and Inferno Arrow IV change the terrain after all attacks of the phase. Heavy smoke thins in the next turn’s End Phase and disappears a turn later. Core pp. 86, 121, 124, 182, 190-191. | 137 154 158 167 168 169 | +81 / −3 | `AreaEffectHelperTest` |
| [184](fixes/184-artillery-arrow-flight.patch) | A distant Arrow IV could arrive early or reveal its target hex. Check the spotter and ammunition, bind the spotter only to an accepted shot and preserve that choice on reload. Pay for the launch and save its due round. Live and reconnect packets hide the grid from enemies and observers until the shot resolves next round. Core pp. 62, 70, 182, 190-191. | 093 098 137 138 139 140 141 143 153 166 183 | +373 / −8 | `ArtilleryInFlightSaveGameTest` |

### Mines and Thunder

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [185](fixes/185-mines-field-identity.patch) | Conventional fields in one hex stay separate when discovered, hit or cleared. Returning players see their known fields. Place them on land in strengths of 10, 20 or 30, up to 30 per player per hex. A refused placement can be retried. Infantry, VTOLs and units in hover mode do not trigger them. Falling in place causes no second attack. Core pp. 156, 200. | 070 144 145 146 147 | +274 / −27 | `PlayerTest` |
| [186](fixes/186-mines-reinforcement.patch) | Thunder could reinforce the wrong friendly minefield. Offer only eligible fields, exclude augmented fields from the density total and cancel the shot if the player cancels the choice. Carry the selected field through to delivery. Core pp. 156, 193. | 144 145 185 | +56 / −3 | `TWGameManagerTest` |
| [187](fixes/187-mines-thunder-iv.patch) | Thunder IV delivers 30 points of mines in the hex where the missile lands. If the chosen field is there, the new mines reinforce it. Core pp. 156, 182, 191, 193. | 137 140 141 144 184 186 | +6 / −0 | `ArtilleryInFlightSaveGameTest` |

### C3

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [181](fixes/181-c3-assignments.patch) | Damage could change the price of a C3 network or reassign slaves. Keep the assigned computers, ports and network size even during shutdown. Vehicles, VTOLs and battle armor can share a network with Meks. Core pp. 198–200, 209, 220. | — | +185 / −2 | `C3MasterBVTest` |
| [182](fixes/182-c3-range.patch) | A disconnected C3 spotter could supply range or a lost company master could break an entire network. Trace working links through the assigned computers and interference. Each lance with a working master keeps its own links. Core pp. 198–200, 209. | 181 | +149 / −9 | `ComputeC3SpotterTest` |

## Buildings and bridges

### Physical attacks

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [218a](fixes/218a-physical-missed-dfa-on-ice.patch) | A Mek that jumps out of water and misses a death from above could fall under intact ice and be marked destroyed. Start the fall on the ice in the target hex, regardless of the launch depth. Buildings and bridges keep their own landing levels. Core pp. 80, 124. | 068 078 158 | +20 / −20 | `TWGameManagerTest` |

### Entry and movement

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [196](fixes/196-building-basements.patch) | Vehicles could fall through the ground floor of a Core building. No unit rolls for a basement there or falls into one, even if the map or a saved game includes a basement. Upper floors, roofs and bridges keep their support checks. Core pp. 130-137. | 188 189 190 191 192 194 195 | +24 / −9 | `BuildingHexTest` |
| [198](fixes/198-building-roof-movement.patch) | A Mek crosses level roofs and wall tops as pavement. It can step from a roof onto an adjoining bridge deck without first descending to the ground. Core pp. 46-47, 131-132, 134-135. | 043 188 191 192 195 197 | +78 / −5 | `BuildingHexTest`<br>`BuildingTest`<br>`TacOpsClimbingMovementTest` |
| [199](fixes/199-building-entry-choice.patch) | Undoing careful entry could leave a pilot committed to it. Keep the chosen approach and booster allowance while plotting. Clear the choice when the step is undone. A pilot can also choose to fail forced entry deliberately. Core pp. 46, 133, 204. | 001 076 149 187 188 189 191 192 197 | +102 / −0 | `MovePathTest` |
| [200](fixes/200-building-jump-exit.patch) | A jump could link two interiors. Allow a turn before jumping out and check the actual starting and landing hexes. A jump onto the map starts off board even when the display has placed the Mek on the edge. Core pp. 131-132, 224. | 048 188 189 193 | +23 / −1 | `BuildingHexTest` |
| [203](fixes/203-building-chassis.patch) | A Mek on a roof could overlap a superheavy Mek protruding through it. Count the levels both Meks occupy. A superheavy already on a roof also uses the building rules. Core pp. 131–136, 240–241. | 188 189 190 191 193 199 | +24 / −3 | `BuildingHexTest` |
| [215](fixes/215-building-map-armor.patch) | Armor assigned to a building on the map does not keep a Mek out. Core pp. 130-133. | 188 191 | +3 / −2 | `BuildingHexTest` |

### Attacks and cover

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [190](fixes/190-building-targets-and-cover.patch) | A Mek inside a building can still be kicked when the attacker can reach it. A salvo aimed at the building itself scores the whole rack. Core pp. 66, 73, 135-136. | 119 188 189 | +288 / −12 | `BuildingHexTest` |
| [208](fixes/208-building-occupied-structure.patch) | A physical attack could land a Mek on the wrong level or pass through a bridge deck. Check overhead clearance and resolve pushes, charges and landings on the occupied surface. A superheavy following a push fails forced entry automatically. A prone occupant cannot be targeted by death from above. Core pp. 53, 78-80, 83, 131-136, 241. | 038 076 078 079 158 164 188 189 190 191 194 195 196 197 201 206 207 | +199 / −26 | `BuildingHexTest` |
| [210](fixes/210-building-club-height.patch) | A club hit on the leg of a Mek inside a Level 1 building strikes the building. A Mek cannot punch or kick the building hex it occupies. Core pp. 76, 135-136, 146. | 188 189 190 209 | +12 / −0 | `BuildingHexTest` |
| [212](fixes/212-building-indoor-sight.patch) | An intervening hex of the same building could leave a clear shot. Check each intervening hex and share the round’s border choice between server and clients only with Core buildings active. Core pp. 56, 58, 135. | 156 188 189 190 | +83 / −2 | `BuildingHexTest`<br>`HitTablesInsideBuildingTest` |
| [214](fixes/214-building-physical-cover.patch) | Use the final hit table to decide whether partial building cover adds +1 to a punch, kick or club attack. A covered leg hit damages the building instead. This also applies to a quad’s legs hit by a death from above, which gets no terrain modifier. Core pp. 66, 80, 135–136, 239. | 120 123 188 189 190 191 201 208 209 | +37 / −1 | `BuildingHexTest` |
| [218](fixes/218-building-artillery-damage.patch) | A blast inside a building could also hit the unit on the roof. Check the target level, damage each structure once and apply splash on the correct side of the roof on the target’s board. Core pp. 135-136, 181-183, 190. | 138 140 188 189 190 208 213 | +71 / −7 | `BuildingHexTest` |

### Fire and weather

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [201](fixes/201-building-roof-snow.patch) | Snow cools a Mek on a roof but not inside a building. A Mek falling in open snow can start an avalanche. It slides into a lower hex, preferring snow, then continues downhill in the same direction until stopped. Resolve one fall for the whole descent. Core pp. 103, 121, 125, errata v0.2. | 133 158 160 188 189 191 192 193 195 197 | +290 / −7 | `BuildingHexTest` |
| [204](fixes/204-building-burning-structure.patch) | Fire heats Meks inside and on the roof from the turn the building catches fire. It does not weaken the building. A collapse puts the fire out. Flamers and plasma weapons apply heat to the structure as well as their normal damage. Each Inferno missile deals 2 heat to the structure and no damage. Core pp. 73, 102-103, 121, 123-124, 131, 135-136, 184, 189, 192. | 166 167 168 188 189 190 191 192 193 194 197 199 | +118 / −14 | `BuildingHexTest`<br>`BurningBuildingTest` |
| [211](fixes/211-building-roof-heat.patch) | A Mek crossing or landing on a burning roof or bridge deck could escape movement heat. It takes 2 heat on contact. Jumping over the surface adds none. Core pp. 53, 102, 124, 136. | 049 166 188 189 190 191 192 197 204 | +6 / −1 | `BuildingHexTest` |
| [213](fixes/213-building-indoor-weather.patch) | A burning structure could leave its roof clear or count a bridge fire twice. Combine one fire source with actual smoke at the occupied height. Shelter occupants and forced entry rolls from wind and apply attack damage to ignite the structure. Core pp. 111, 121, 123-124, 133, 135-136. | 119 128 129 133 154 188 189 190 192 193 204 212 | +112 / −13 | `BuildingHexTest` |

### Class, support and collapse

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [188](fixes/188-building-map-classes.patch) | Map terrain can mark a civilian building (`bldg_core_class:1`) or a Castle Brian (`bldg_core_class:2`). Removing or collapsing the building clears the marker. Core pp. 130–131, 136. | 016 | +12 / −1 | `BuildingTest` |
| [189](fixes/189-building-damage-by-attacker.patch) | MegaMek could carry small hits across turns. In each attack phase, total damage separately for each attacker and building hex. Once that attacker finishes, roll a Destroy Check only if the total reaches the threshold. Discard the damage afterward. Civilian hexes fall on any damaging hit. Infantry cannot destroy buildings. Apply destruction at phase end. Core pp. 131, 135–137, 146. | 158 188 | +632 / −4 | `BuildingHexTest` |
| [191](fixes/191-building-entry-path.patch) | A Medium Mek cannot force entry into a Heavy building unless active triple-strength myomer raises its effective weight class. Careful entry uses a separate check. A one-level building has room for one Mek, inside or on the roof. Core pp. 131–134, 224, 239, 241. | 038 045 048 149 188 189 190 | +373 / −2 | `BuildingHexTest`<br>`BuildingTest` |
| [192](fixes/192-building-entry-roll.patch) | A Mek could ignore its declared entry choice. Resolve ground entry once, including deliberate failure, then check whether the building falls around the mover. Core pp. 132–135, 241. | 188 189 191 | +232 / −1 | `BuildingHexTest` |
| [193](fixes/193-building-civilian-entry-and-fire.patch) | A civilian building gives no partial cover. A Mek can jump through one too tall to clear, destroying the hex. Heat can also destroy a civilian building. Core pp. 123, 130-132, 135-136. | 119 154 156 166 188 189 190 191 192 | +438 / −4 | `BuildingHexTest` |
| [194](fixes/194-building-collapse-hex.patch) | One collapse could damage the wrong occupants or bring down intact hexes. Use the class and height of each falling hex. Only bridges keep the whole-structure collapse check. Skip any bridge hex that has already fallen. Core pp. 135-137. | 188 189 190 191 192 | +81 / −5 | `BuildingHexTest`<br>`BuildingCollapseHandlerTest` |
| [195](fixes/195-building-wall-entry.patch) | A displacement could pass through a wall or count a failed dodge twice. Check the wall before choosing a replacement hex. A marked civilian turret gives way without a roll. If a Mek has already failed its domino roll, resolve the fall before the building collapses. Core pp. 114, 116, 131, 133-134, 137. | 038 040 155 157 158 160 188 189 191 192 194 | +359 / −15 | `BuildingHexTest` |
| [197](fixes/197-building-arrival.patch) | Deployment could put a Mek inside a forbidden building or overload a roof. Offer only levels it can occupy and check roof support on arrival. Distinguish walking onto the map from jumping over its edge. Core pp. 53, 131–135, 224, 239. | 046 188 189 190 191 192 193 194 196 | +249 / −4 | `BuildingHexTest` |
| [202](fixes/202-building-entry-terrain.patch) | A Mek could enter a building without paying for the ground beneath it. Include the terrain at ground level even when the roof is above the Mek. Core pp. 46–47, 132. | 188 191 201 | +2 / −1 | `BuildingHexTest` |
| [206](fixes/206-building-support.patch) | A Mek tests a roof or bridge when it moves or is displaced onto it. Standing or falling there does not repeat the check. Gravity changes collapse damage as it does falling damage. Core pp. 121, 131, 134-137. | 188 189 191 194 195 196 197 | +31 / −2 | `BuildingHexTest` |
| [207](fixes/207-building-collapse-order.patch) | A collapse could hit a Mek before its pending fall. Resolve phase piloting rolls first, damage the occupant before dropping the roof unit, and measure a missed fall from the proper level. Units above the roof do not change that order. Core pp. 110, 113-117, 133, 136-137. | 040 157 158 188 189 191 192 194 195 199 201 205 206 | +235 / −19 | `BuildingHexTest` |
| [209](fixes/209-building-weapon-targets.patch) | A beacon could be refused against a Mek inside a building, and cluster weapons could miss part of a structure. Limit the beacon exception to a Mek firing at a Mek inside. Distinguish the occupant from the building for each attack. Core pp. 73, 135-136, 188, 193. | 188 189 190 191 201 | +32 / −11 | `BuildingHexTest` |

### Bridges

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [205](fixes/205-bridge-collapse-below.patch) | A Mek in water under a collapsing bridge could be destroyed as though trapped in a basement. It takes damage from one falling level instead. Core pp. 53, 137. | 188 189 191 194 | +4 / −1 | `BuildingHexTest` |
| [216](fixes/216-bridge-vehicle-load.patch) | A vehicle could bring down a bridge that supports it. Vehicles and infantry on the deck no longer trigger the load check for Meks. Core p. 131. | 188 191 196 205 206 | +6 / −0 | `BuildingHexTest` |
| [217](fixes/217-bridge-deck-and-ground.patch) | A bridge could sink with a drying riverbed or charge a Mek for wading on a paved deck. Preserve deck height and apply road costs on the deck. A standing superheavy needs two levels of clearance below it. Intact ice counts as ground. Core pp. 53, 124, 241. | 045 046 154 172 188 189 190 191 197 198 203 | +86 / −10 | `BuildingHexTest` |

## MMBot Arena changes

These changes support the MMBot Arena bots, settings, saves and tests. The four sections above work without them.

| Patch | In play | Needs | Code | Tests |
|---|---|---|---|---|
| [219](fixes/219-minor-sublevel.patch) | A unit falling into an ultra sublevel could remain in play. Treat the fall like ground entry and destroy the unit. Core p. 231 mentions instant destruction. Map Rules for Alien Worlds p. 2 describes ground entry. | — | +8 / −0 | — |
| [220](fixes/220-local-magma.patch) | Magma heat counts separately from the outside heat limit. A Mek that falls in liquid magma must get free, stand and get free again. Tactical Operations Advanced Rules pp. 34-35, 60. | 035 049 166 | +102 / −11 | — |
| [221](fixes/221-local-hazardous-liquid.patch) | Hazardous liquid hits only the legs of a standing Mek in Depth 1. It can hit any location on a prone Mek or in deeper liquid. Damage can be zero. Tactical Operations Advanced Rules p. 47. | 012 | +27 / −6 | — |
| [222](fixes/222-local-cannon-bin.patch) | A cannon’s attack announcement shows the ammunition type. Only the firing player sees which bin supplied the round. Core pp. 56, 61-62, 72. | 184 | +38 / −2 | — |
| [223](fixes/223-local-damage-observer.patch) | The test host used to observe TAG attacks alone. It now sees each non-TAG attack as it resolves, so it can attribute damage from overlapping cannon blasts to the right shot. | 189 | +7 / −1 | — |
| [224](fixes/224-local-prior-score.patch) | A saved game could lose the last public score. Restore each side’s total through the previous round and keep points earned this round hidden. | 222 | +52 / −0 | — |
| [225](fixes/225-local-domino-reply.patch) | In a domino effect a client can choose a legal step aside or accept displacement. Core p. 114. | — | +13 / −4 | — |
| [226](fixes/226-local-kit-settings.patch) | The kit or a local override can enable the bridge clearance and road changes, mine rules and C3. Without either, those switches are off. Core weather is on unless `BOT_CORE_WEATHER=0`. | 144 154 181 182 188 189 217 222 | +114 / −13 | — |
| [227](fixes/227-local-readbacks.patch) | Bot clients can answer sight-line and displacement questions. Hosts can enable the prompts. Clients can read declared runs and remaining Smoke IV and Inferno IV durations. | 019 156 157 168 180 183 | +45 / −5 | — |
| [228](fixes/228-local-flight-details.patch) | Friendly players can inspect the launch solution. Enemies and observers get the launcher, payload and due round without the target hex. Clients can preview secondary-target penalties for a proposed volley. Core pp. 182–183. | 137 143 144 184 | +71 / −9 | — |
| [229](fixes/229-local-blast-order.patch) | For standard Core cannon and Arrow IV blasts with a recorded firing position, assign dice to the center first, then clockwise from northwest. Resolve units within each hex by unit ID. | 138 180 184 | +12 / −0 | — |
| [230](fixes/230-local-mine-default.patch) | A Thunder order can name no matching field. In that case the host picks the field where the extra mines add the most expected damage. Core pp. 156, 193 describe the mines. The fallback is automatic. | 145 186 | +20 / −3 | — |
| [231](fixes/231-local-building-fixtures.patch) | Tests can look up building classes and their Destroy Check modifiers. Attack rules are unchanged. See 208 for death from above against occupants. | 188 189 | +16 / −0 | — |
| [232](fixes/232-local-booster-fixtures.patch) | Tests can make MASC fail while the supercharger works, or the reverse, and check which moves remain legal. Core p. 204. | 020 | +8 / −0 | — |
| [233](fixes/233-local-roll-fixtures.patch) | The cannon tests can use a fixed attack roll so that a miss scatters a known distance. Core p. 183. | 093 184 | +16 / −1 | — |
| [234](fixes/234-local-c3-remap.patch) | Renumbering units in a copy of a force could break a C3 link. Keep each unit linked to the same master and clear the link if the master is absent. Core pp. 198–199. | 181 | +9 / −0 | `C3MasterBVTest` |

## Minor bugs left unpatched

Some of these were seen only in the code. The list excludes problems already fixed in the kit.

- **Custom deployment rectangles.** In double-blind play, exclusive deployment is on by default. It treats a custom rectangle as “Any” and blocks the start. Turn off exclusive deployment to use the rectangle.
- **Map deployment zones.** With both options on, comparing a map’s own zone with a different zone raises an error. Choosing the same zone avoids the error, but the lobby still rejects the overlap.
- **Simultaneous fire.** Rejoining can reveal enemy attacks and torso twists. Opponents can see ammunition choices, turret facing, spotting orders and how many declarations remain before fire is resolved.
- **Minefields.** With the Core mine rules off, a player update can reveal another player’s minefields, and an update to one field can expose others in the same hex. A standard probe can find mines in a hex covered by enemy ECM (Core p. 200).
- **Saves.** Clearing old autosaves can delete a manual save whose name starts with `Round-`. Two autosaves at once can stall the server. A space can cut a filename short. On exit, a failed save can appear to succeed or leave the game waiting.
- **Display.** The outline for a death from above can surround every hex. The game repeats work when drawing attack arrows, weapon choices and range markers, and when checking sensors and ECM. The delay has not been measured.
- **Total Warfare.** A Mek with a torso cockpit and all three sensors destroyed may still be able to punch or kick.
- **Victory.** Kill count can miss kills by lone players. A game with both teams and lone players can stop when it checks for victory.
- **Air movement.** In one game a crippled Land-Air Mek flew off the map in fighter mode and never got a turn to return.
