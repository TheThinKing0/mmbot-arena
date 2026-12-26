# Core patch: changes to MegaMek's Core Rules

The Core patch brings MegaMek closer to the 2026 Core Rulebook with errata v0.2, in 176 small changes. MMBot Arena
contains all of them, and each is a separate patch file in `fixes/`. They apply under the rules system **Core Rules**.
Total Warfare games play as before, except for the corrections that say "every rules system".

## The fixes

Page numbers refer to the Core Rulebook. The changes are for Meks unless an entry says otherwise. The patches apply in
the order of `fixes/series.txt`, to MegaMek `32eca55` (24 December 2026); some need earlier ones. `make-patched.ps1`
and `make-patched.sh` do this.

### Movement

- 0007: A run cut short by a fall counted as a walk. Walk, run or jump is now chosen before moving and holds for the
  turn (pp. 44-45, 51, 63, 102)
- 0008: A Mek cannot stand, step or turn and then jump, and cannot jump from prone (pp. 44-45, 51)
- 0011: A Mek that loses a leg during its move stops there (pp. 90, 127)
- 0013: Every paved hex counts as road when the cost of a level change is worked out (pp. 53, 122)
- 0014: A road no longer lets a Mek change three levels in one hex (pp. 46, 53, 142)
- 0019: A Mek cannot end its move in another Mek's hex, also when that one is prone (pp. 48-49)
- 0021: A Mek that jumped cannot drop to the ground in the same turn (p. 51)
- 0032: A prone Mek can declare a run and only stand up. MegaMek's movement controls do not offer this yet
  (pp. 44-45, 51, 63, 102)
- 0033: Every rubble hex is ordinary rubble, for all units: +1 MP and a roll at +0 (p. 122)
- 0034: A Mek may move through the hex of an immobile enemy Mek (p. 49)
- 0056: A Mek may jump into the hex it started in, for 1 MP (p. 50)
- 0062: MASC and superchargers are engaged before the Mek moves, not partway after a fall (p. 204)
- 0078: A failed MASC or supercharger roll leaves the normal Running MP. Its critical hits come at the end of the
  movement and are lost if the game is saved before then (p. 204)
- 0088: A Mek walking onto the map may enter by a Depth 1 water hex (p. 224)
- 0101: Ordinary ice costs no extra MP and needs no roll. It adds +1 to rolls made there for other reasons
  (pp. 48, 124, errata v0.2)
- 0102: Ordinary ice does not break under Meks or melt (p. 124)
- 0104: A failed backward climb keeps the distance moved before it (pp. 63, 115)
- 0112: A Mek whose gyro is destroyed during its move may still turn one hexside (pp. 46, 98)
- 0200: A Mek whose MASC or supercharger roll failed is still running this turn (pp. 44-45, 204; new in 0.1.1)
- 0201: MASC, supercharger or both can be named for a move. MegaMek's movement controls do not offer this yet, so the
  distance still decides (p. 204; new in 0.1.1)
- 0202: When MASC or a supercharger is lost during the move, one that was not activated no longer replaces it
  (p. 204; new in 0.1.1)
- 0203: Walking onto the map into water costs no level change: 2 MP for Depth 1 and 3 for Depth 2
  (pp. 52, 224; new in 0.1.1)
- 0204: Running onto the map into water, or entering rubble there, needs the usual Piloting Skill Roll
  (pp. 52, 224; new in 0.1.1)
- 0205: Minimum Movement is only for a Mek that has spent no MP this turn (p. 49; new in 0.1.1)
- 0243: A swamp costs a Mek 1 more MP, also under water, and nothing else: no bogging down and no harder rolls
  (p. 127; new in 0.1.2)
- 0333: A Mek rolls at +0 when it walks or runs into sand with a level change. Sand no longer makes other rolls harder
  (pp. 48, 113, 122; new in 0.1.2)
- 0334: Light and heavy jungle cost a Mek what woods cost, and no longer make its rolls harder (pp. 48, 122; new in 0.1.2)
- 0244: Mud costs a Mek no MP and no longer makes its rolls harder. A running Mek that changes its facing in mud rolls at
  -1 (p. 124; new in 0.1.2)
- 0270: Snow costs a Mek no MP, does not hold it and does not make its rolls harder. In the Heat Phase it takes off 1 heat
  for each leg, or 4 if the Mek is prone (pp. 103, 125; new in 0.1.3)
- 0271: Gravity changes no MP and no target numbers. The damage of a fall is multiplied by it and rounded up, and outside
  Terran standard every jump needs a roll at -1 (p. 121; new in 0.1.3)
- 0272: Rough, rubble, woods and jungle on the bottom of water cost a Mek their MP too, and rubble, sand and mud there call for
  their rolls (pp. 47, 48, 123; new in 0.1.3)
- 0190: A jump into rubble needs its roll also when the Mek turns after landing. A Mek that fails the roll for rubble falls
  in the rubble, for no levels (pp. 50, 113, 115; new in 0.1.2)
- 0192: A Mek that falls into an ultra sublevel is destroyed, as one that walks in, under every rules system (p. 231; new in
  0.1.2)
- 0193: A prone Mek in hazardous liquid no longer stops the game, under every rules system (new in 0.1.2)
- 0196: Magma does not modify piloting rolls. Its heat is not capped and counts only for hexes entered this turn. A prone Mek
  also burns on its rear torsos (Tactical Operations: Advanced Rules pp. 34-35; new in 0.1.2)
- 0197: A Mek that fell in liquid magma needs three rolls to get out: free, up, and free again (Tactical Operations: Advanced
  Rules p. 60; new in 0.1.2)
- 0198: Hazardous liquid hits only the legs of a Mek that stands at Depth 1, and any location deeper or prone. Its damage can be
  0 (Tactical Operations: Advanced Rules p. 47; new in 0.1.2)
- 0262: A turn without MASC or a supercharger lowers its count of turns in use by one, not two (p. 180; new in 0.1.2)
- 0263: The leg hit by a failed MASC is rolled on the Kick Location Table. A failed MASC or supercharger hits slots that are
  still intact at the end of the movement (pp. 81, 204; new in 0.1.2)
- 0264: A Mek that walks onto the map into a hex dearer than its Running MP does so by Minimum Movement, which is a run. It
  counted as standing still (pp. 49, 224; new in 0.1.2)
- 0276: A Mek with a destroyed gyro cannot walk onto the map: it is destroyed in its turn to enter instead of waiting forever
  (pp. 98, 224; new in 0.1.3)
- 0265: A Mek that jumps onto the map through water jumps with the jets that are dry there. The move was offered with all
  jets and then lost (pp. 50, 224; new in 0.1.2)
- 0266: A burning hex heats a Mek that enters the map through it (pp. 102, 224; new in 0.1.2)

### Falls and displacement

- 0003: A Mek that falls in another Mek's hex must leave it if it can. The domino effect follows only if it cannot
  (pp. 49, 114, errata v0.2)
- 0004: The domino effect follows the errata: the Mek in the hex rolls at once, and stepping aside costs no MP
  (pp. 113-115, errata v0.2)
- 0010: The pilot is hurt automatically in a fall that destroys the second leg (pp. 90, 117)
- 0028: Being displaced into water needs no water-entry roll (p. 113)
- 0046: A Mek destroyed by a charge or death from above is not displaced. The attacker still advances or lands
  (pp. 78, 80, 114)
- 0057: The fall die decides between front and rear for a Mek that falls in the hex it was leaving (p. 115)
- 0058: A Mek that turns and then falls keeps the facing it turned to (pp. 46, 115)
- 0059: A failed backward step into or out of water ends in the lower hex, and only hexes entered count as moved
  (pp. 33, 46, 51, 63, 115)
- 0064: A Mek standing in Depth 1 can be displaced into deeper water (pp. 51, 113-114)
- 0065: Falling out of water onto dry ground makes no hull breach check (p. 127)
- 0066: After an accidental fall from above misses, the pilot gets the usual roll to avoid injury (pp. 116-117)
- 0079: A unit that a charged or pushed Mek falls on is not moved into the hex the attacker advances into, unless no
  other hex is legal (pp. 76-78, 116)
- 0080: A charger's advance into water, and a landing in water after a death from above, keep their water-entry rolls
  (pp. 45, 50, 76-78, 80, 113)
- 0087: A Mek that fell in an occupied hex and cannot leave may turn and try to stand there
  (pp. 51, 114, errata v0.2)
- 0103: A Mek that fails the roll for running into water falls in the hex it entered (pp. 51, 113, 115)
- 0113: Moving backward over a level change needs a roll also when the Mek fell and stood up earlier in the turn,
  under every rules system (pp. 46, 115)
- 0118: Dropping prone at the end of a run no longer avoids the roll for a damaged gyro or leg
  (pp. 51, 113; new in 0.1.1)

### Physical attacks

- 0001: A torso twist can be declared with a physical attack. MegaMek dropped the punch (pp. 61-62, 82)
- 0002: A Mek that needs its unused torso twist to punch gets its physical attack turn (pp. 61-62, 82)
- 0015: A charge reaches a Mek at most one level higher or lower (pp. 77-78)
- 0030: A charge at a Mek in Depth 1 ignores the water's partial cover and uses the standard hit table (pp. 66, 77-78)
- 0036: Spotting adds no modifier to the spotter's physical attacks (pp. 70, 76)
- 0037: Physical damage is halved when the location struck is under water (pp. 77-78, 127)
- 0047: A fully submerged Mek cannot be the target of a death from above (pp. 77, 127)
- 0061: A club cannot be swung from above the water at a fully submerged Mek (pp. 77, 127)
- 0067: If the target of a death from above is destroyed before the Physical Attack Phase, the attacker lands as from a
  normal jump and may make another attack (pp. 79-80)
- 0068: A Mek that is not under water cannot charge a fully submerged one (pp. 51, 77)
- 0069: A Mek that stood up earlier in its move may charge (pp. 51, 78)
- 0071: The attacker's own damage from a death from above makes no breach check for water it jumped from (pp. 79, 127)
- 0075: A push at a Mek in Depth 1 takes +1 for the water, not +3 (pp. 66, 77)
- 0076: The attacker's own damage from a death from above comes after landing. 0086 replaces this between Meks
  (pp. 77, 80, 127)
- 0077: Pushed Meks move only after all physical attacks of the phase (pp. 76, 114)
- 0082: A Mek blinded by the loss of all sensors with a torso-mounted cockpit makes physical attacks at +4 (p. 203)
- 0083: A Mek in any rubble hex finds a girder club without a roll (p. 79)
- 0085: The approach of a charge may include backward steps (pp. 63, 78)
- 0086: Charges and deaths from above also move their units only after all physical attacks (pp. 76, 78-80, 114)
- 0096: A punch at a prone Mek one level higher uses the Punch Location Table (p. 77)
- 0097: A Mek cannot push the Mek that is pushing it (p. 83, errata v0.2)
- 0098: Whether Depth 1 water gives cover from a punch, kick or club depends on the hit table used, and hits on a covered
  leg do nothing (pp. 77, 127)
- 0107: A charging Mek with a damaged gyro or hip rolls for its run after the charge, in one roll with the charge's own
  (pp. 78, 110-111)
- 0108: A death from above needs enough Jumping MP to clear the target's height (p. 79)
- 0109: A Mek with a damaged gyro or legs also rolls for that damage when it lands from a death from above
  (pp. 80, 110-111)
- 0115: A picked-up club beside a fully submerged Mek no longer stops the game. This corrects 0061, under every rules
  system (p. 77; new in 0.1.1)
- 0180: A Mek that has lost an arm can no longer pick up a club, under every rules system (p. 79; new in 0.1.1)
- 0191: A charger that advances and a death from above attacker that lands roll for rubble, and the charger for sand with a
  level change (pp. 46, 50, 78-80, 122; new in 0.1.2)
- 0335: Foliage, one level high, gives no tree to use as a club (pp. 79, 122; new in 0.1.2)
- 0183: A charger whose target was destroyed by weapons fire gets its turn for another physical attack (p. 78; new in 0.1.3)
- 0184: A Mek that lands from a death from above stands on the ground of its new hex. After a jump out of water, or into
  water that is not at level 0, it stood above or below it and could only jump from then on, under every rules system
  (pp. 50, 80; new in 0.1.3)
- 0211: A hand missing by design does not stop a hatchet, sword or mace. A destroyed hand stops every physical weapon
  but the retractable blade, and a claw stands in only for the hand of its own arm (pp. 79, 82, 195; new in 0.1.2)
- 0212: A retractable blade is always ready and no longer rules out punches and pushes (pp. 194-195; new in 0.1.2)
- 0213: Reversed arms cannot use a physical weapon (p. 62; new in 0.1.2)
- 0214: A lance and a club always use the standard hit table (pp. 79, 81, 194; new in 0.1.2)
- 0215: A physical weapon may choose its hit table for +4 also against a prone Mek one level higher (pp. 77, 81; new in
  0.1.2)
- 0216: Talons round the damage of a death from above up (p. 80; new in 0.1.2)
- 0217: A Mek with a built-in physical weapon may pick up a club (p. 79; new in 0.1.2)
- 0218: A deactivated vibroblade deals no more than an activated one (p. 196; new in 0.1.2)
- 0219: A vibroblade is activated or not with each attack. MegaMek asks when the attack is declared (p. 196; new in
  0.1.2)
- 0220: A vibroblade makes heat only when it attacks activated (p. 196; new in 0.1.2)
- 0221: A raised shield also bars kicks, pushes, clubs and physical weapons with the limbs behind it (p. 195; new in
  0.1.2)
- 0222: The locations in which a punch extends a retractable blade can be chosen (p. 195; new in 0.1.2)
- 0223: Weapons and anti-missile systems mounted to the rear work behind a raised shield (p. 195; new in 0.1.2)
- 0224: The armor-piercing check of a lance follows the damage, also when that takes the last armor. In a charge each
  lance makes its own (p. 194; new in 0.1.2)
- 0230: A shield covers its arm, and raised also the center torso and its side, never the head or the rear. What it
  absorbs forces no roll, a worn-out one costs no MP, and only one can be raised (pp. 195-196; new in 0.1.2)
- 0231: Spikes break only when used in a charge, which uses either a lance or spikes, named with it. A claw takes no
  damage from spikes (pp. 78, 196; new in 0.1.2)
- 0232: Actuator enhancement systems help charges and pushes (p. 206; new in 0.1.2)
- 0233: Firing TAG does not bar physical attacks with that arm (p. 200; new in 0.1.2)
- 0234: A Mek that needs its unused torso twist to use a club or physical weapon gets its physical attack turn (pp.
  61-62; new in 0.1.2)
- 0235: Mines ignore shields. Shields and spikes work in a breached location (pp. 195-196; new in 0.1.2)
- 0277: A hull breach of the arm by water takes no points from its shield. A small or medium shield stopped working
  (pp. 127, 195-196; new in 0.1.3)

### Ranged attacks

- 0005: Indirect fire ignores the target's partial cover, except cover from water or a building (p. 66)
- 0006: The spotter is named together with the indirect attack and no longer has to act first (pp. 62, 70)
- 0054: An Ultra autocannon with one round left may make an aimed shot (pp. 70, 182-183)
- 0060: A round allotted to an anti-missile system counts as fired at once, also if its bin then explodes (pp. 95, 206)
- 0090: An anti-missile system needs a round for each missile attack it engages (pp. 72, 206)
- 0091: An anti-missile system does not fire if the pilot has fallen unconscious (pp. 72, 206)
- 0092: A Streak attack against an anti-missile system uses row 7 of the cluster table without a roll (pp. 187, 206)
- 0093: An Ultra autocannon that fires its last round makes the heat of one shot (pp. 72, 182-183)
- 0094: An aimed shot at an exposed location ignores partial cover, and a covered location cannot be aimed at (p. 70)
- 0095: Aiming with a targeting computer takes +3 only at a mobile target. Aimed shots at the head or with pulse weapons
  get no bonus from it (pp. 70, 185, 200)
- 0100: Underwater fire at a Mek standing in Depth 1 hits its legs (pp. 62, 67, 81, 127)
- 0273: Aimed shots follow the same rules under water, and one from under water at a Mek standing in Depth 1 can only name a leg
  (pp. 67, 70, 127, 200; new in 0.1.3)
- 0274: Leg weapons fired between two Meks standing in Depth 1 get no +1 for partial cover and cannot fire across Depth 0 or dry
  ground (pp. 62, 67, 127; new in 0.1.3)
- 0275: Under water a snub-nose PPC and variable-speed pulse lasers deal the damage of the next range bracket, and the lasers take
  its pulse modifier (p. 127; new in 0.1.3)
- 0111: For a shot along a hex border, the side hit matches the line of sight used. MegaMek still chooses the line
  (pp. 56, 73)
- 0182: A prone Mek counts a breached arm as destroyed when it fires: it must prop itself up on the other arm
  (pp. 67, 127; new in 0.1.1)
- 0225: An ECM suite acts only on its own side of the water surface (p. 196; new in 0.1.1)
- 0227: An ECM suite in a location blown off this phase works until the phase ends (pp. 86, 95; new in 0.1.1)
- 0229: The expected damage of guided missiles looks for ECM at their target, not at an unrelated unit. Anti-missile
  systems choose their targets by it, under every rules system (pp. 192, 200, 206; new in 0.1.1)
- 0194: Night has no effect on Meks: no modifier, no MP, no rolls (p. 121; new in 0.1.2)
- 0195: Fog and blowing sand add 1 to every ranged attack and do nothing else. At the start of the Ranged Attack Phase each
  Mek makes a sensor check to ignore this for the turn. An active probe ignores it within its range (pp. 113, 121; new in
  0.1.2)
- 0260: A weapon whose bin runs empty reloads only with the ammunition its attack was declared with. If none is left, the
  attack is not made (pp. 72, 190; new in 0.1.2)
- 0261: An attack cannot be declared with a round that an earlier attack of the Mek already uses (pp. 61, 72; new in 0.1.2)

### Damage and critical hits

- 0009: Heat sinks in a lost limb stop cooling (pp. 88, 90, 99, 102)
- 0012: A Mek that is immobile and has no working ranged weapon is destroyed (pp. 49, 99)
- 0016: A destroyed location is checked for critical hits only if it holds something that can explode (pp. 87-88, 91)
- 0017: A location destroyed by its own explosion is checked again only if something explosive is left (pp. 87, 91, 95)
- 0018: A through-armor critical hit on a side torso that is already lost moves inward with the damage
  (p. 91, errata v0.2)
- 0020: All critical hits of a destroyed location's check count, also after a first explosion (pp. 87, 91)
- 0022: Critical hits on a location destroyed by the damage never move inward (pp. 91, 95)
- 0029: The check of a destroyed location is the same for every kind of damage, and no longer blows off a limb that is
  already destroyed (pp. 87, 89, 91, 191)
- 0055: Equipment in a flooded location does not explode when hit. Ammunition still does (p. 127)
- 0110: Two actuator hits on one leg in a phase count together in one roll (pp. 110-111, 245)
- 0181: A heavy-duty gyro is destroyed by its fourth critical hit, not its third (pp. 98, 204; new in 0.1.1)

### Heat

- 0023: A heat shutdown does not force a Piloting Skill Roll by itself (pp. 105, 111)
- 0024: Heat causes no ammunition roll when no live explosive ammunition is left, for all units (p. 107)
- 0025: Pilot hits in the Heat Phase get their own consciousness roll (pp. 40, 98, 107, 117)
- 0026: A heat ammunition explosion of 20 or more points forces a Piloting Skill Roll in the Heat Phase
  (pp. 96, 107, 110, 117)
- 0063: A voluntary shutdown or restart takes effect in the Heat Phase. It is still declared during movement
  (pp. 104-105, errata v0.2)
- 0236: Each critical hit on a partial wing takes 1 point of its cooling, not all of it at once (p. 204; new in 0.1.2)

### Fire and smoke

- 0027: Smoke and woods together count at most +2 for a hex, for all units (p. 124)
- 0035: Woods and jungle catch fire at the end of a phase in which they took 4 heat or 4 inferno missiles, without a
  roll. MegaMek's map menu offers this only with the option TacOps Starting Fires on (p. 123)
- 0038: Fire stays in its hex: it does not spread, burn down woods or blow smoke downwind (pp. 123-124, 135)
- 0039: A burning hex counts as light smoke (p. 124)
- 0040: A Mek takes 2 heat for each burning hex it enters, not for those it leaves (pp. 102, 124)
- 0048: One of MegaMek's own tests, for accidental fires, now runs under Total Warfare. Nothing changes in play (p. 123)
- 0049: An active probe also ignores smoke in the target's hex within its range (p. 124)
- 0050: Inferno IV sets its hexes on fire without fail. Where nothing can burn, the fire goes out two turns later
  (pp. 123-124, 190, errata v0.2)
- 0051: A fire on the map at the start heats Meks from the first turn (pp. 102, 123-124)
- 0052: A hidden Mek is revealed when its hex is set on fire (pp. 123, 230)
- 0081: A jump in place in a burning hex takes the 2 heat for landing there (pp. 50, 102)
- 0226: In indirect fire the firing Mek's own probe decides which smoke is ignored, not the spotter's
  (pp. 70, 124; new in 0.1.1)

### Turns and the server

- 0031: A move with a step off the map no longer stops the game, under every rules system
- 0099: The game is a draw when the last two Meks are prone, without legs and without weapons (pp. 41, 77)
- 0105: A Mek that is shut down or has an unconscious pilot gets no attack turn (pp. 39-41, 44, 49)
- 0106: A pilot knocked out during movement loses the turn still to come (pp. 39-41, 49, 117)
- 0114: A picked-up pilot no longer stops the game when the Mek carrying them is forced off the map, under every rules
  system
- 0116: A connection lost while a phase starts no longer stops the game, under every rules system (new in 0.1.1)
- 0117: A player who joins or returns no longer ends the current phase, under every rules system (new in 0.1.1)
- 0119: A unit forced off the map takes the pilots it picked up with it, under every rules system (new in 0.1.1)
- 0207: A destroyed Gauss rifle or other explosive equipment no longer lowers a Mek's Battle Value during the game, under
  every rules system (new in 0.1.2)
- 0208: Equipment on a blown-off limb or in a breached location no longer counts for a Mek's Battle Value during the game,
  under every rules system (new in 0.1.2)
- 0240: A unit that skips walking onto the map no longer uses up the turns of the player's other units, under every rules
  system (new in 0.1.2)
- 0241: A bot that joins in the End Phase, or has an error there, no longer stops the game, under every rules system (new
  in 0.1.2)

## Known limits

Buildings keep MegaMek's rules.
