# Core patch: changes to MegaMek's Core Rules

The Core patch brings MegaMek closer to the 2026 Core Rulebook with errata v0.2, in 404 small changes. MMBot Arena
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
- 0034: A Mek may move through the hex of an immobile enemy Mek unless the enemy is superheavy (pp. 49, 240)
- 0056: A Mek may jump into the hex it started in, for 1 MP (p. 50)
- 0062: MASC and superchargers are engaged before the Mek moves, not partway after a fall (p. 204)
- 0078: A failed MASC or supercharger roll leaves the normal Running MP. Its critical hits come at the end of the
  movement (p. 204)
- 0088: A Mek walking onto the map may enter by a Depth 1 water hex (p. 224)
- 0101: Ordinary ice costs no extra MP and needs no roll. It adds +1 to rolls made there for other reasons
  (pp. 48, 124, errata v0.2)
- 0102: Ordinary ice does not break or melt, whatever unit is on it or shoots at it (p. 124)
- 0104: A failed backward climb keeps the distance moved before it (pp. 63, 115)
- 0112: A Mek whose gyro is destroyed during its move may still turn one hexside (pp. 46, 98)
- 0200: A Mek whose MASC or supercharger roll failed is still running this turn (pp. 44-45, 204; new in 0.1.1)
- 0201: MASC, the supercharger or both can be named for a move (p. 204; new in 0.1.1)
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
- 0337: ProtoMeks again use their own terrain modifiers and roll against bogging down in deep snow and swamp
  (pp. 48, 111, 122, 124-125, 127; new in 0.1.4)
- 0340: Units other than Meks keep their own rules for jumps, reversing before a charge, displacement into water
  and physical damage under water (pp. 44-45, 51, 63, 77-78, 113, 127; new in 0.1.4)
- 0341: QuadVees on wheels or tracks and Land-Air Meks in flight use the road, ice, mud and gravity rules for that
  mode (pp. 46, 48, 53, 121, 124, 142, errata v0.2; new in 0.1.4)
- 0411: A Mek may unjam a rotary autocannon while standing still or using Walking MP, even in a charge. A fall no
  longer cancels the attempt (p. 183; new in 0.1.4)
- 0412: A quad that has lost a leg can no longer shift sideways (p. 238; new in 0.1.4)
- 0413: Before moving, use the Boosters button to choose MASC, the supercharger, both or neither, or let the
  distance decide (p. 204; new in 0.1.4)
- 0422: Triple-strength myomer still adds Walking MP to a biped or quad with at least one leg left
  (pp. 90, 238; new in 0.1.4)
- 0447: A quad that has to roll to stand up gets the usual -1 (pp. 51, 111, 238; new in 0.1.4)
- 0455: A quad with three legs destroyed still makes Piloting Skill Rolls at +4 but cannot try to stand
  (pp. 90, 238; new in 0.1.4)
- 0456: A Mek rolls for its boosters before walking onto the map. If a roll fails, the player plots the run again
  from off the map (pp. 37, 49, 204, 224; new in 0.1.4)
- 0206: A Mek may walk or jump onto the map through a hex that a friend or an immobile enemy Mek stands in.
  The restriction on walking past a superheavy Mek applies here too (pp. 48-50, 224, 240; new in 0.2)
- 0991: The movement window lets the player choose such a hex and move on from it (pp. 48-50, 224; new in 0.2)
- 0560: A Mek that falls in snow beside a lower hex slides down. Snow also cools a Mek on a roof, but not one inside a
  building (pp. 103, 121, 125, errata v0.2; new in 0.2)
- 0968: A swamp costs a tripod 1 more MP, not 2 (p. 127; new in 0.2)
- 1351: A superheavy Mek blocks Meks and vehicles even when immobile. It cannot walk through friendly Meks or
  vehicles, even at the map edge (pp. 48-49, 224, 240; new in 0.3)
- 1361: A unit on another board, or far enough above or below a moving unit, no longer blocks its way (pp. 48-49,
  240-241; new in 0.3)
- 1353: A tripod that has lost a leg cannot step sideways, even when backing up (pp. 236-237; new in 0.3)
- 1364: A prone Mek cannot stand up under intact ice in Depth 1 water (pp. 51, 124, 127, errata v0.2; new in 0.3)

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
- 0442: The target of a death from above can be asked where to move after a miss or to break a tie after a hit.
  MegaMek chooses by default (p. 80; new in 0.1.4)
- 0445: Quads and other Meks now follow the same displacement rules, including the free step aside in a domino
  effect and falls into water (pp. 80, 113-114, 238; new in 0.1.4)
- 1300: Queen and Council can choose to step aside in a domino effect (p. 114; new in 0.3)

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
- 0338: If the target of a death from above is destroyed, the attacker still rolls at -1 for landing in unusual
  gravity (pp. 80, 121; new in 0.1.4)
- 0339: Vibrabombs and mines set off while clearing a minefield now bypass a raised shield (p. 195; new in 0.1.4)
- 0410: Punching a standing quad in Depth 1 takes +1 for partial cover. A punch that hits a leg does nothing
  (p. 238; new in 0.1.4)
- 0428: On landing after a successful death from above, the total penalty for a damaged heavy-duty gyro is +2
  (pp. 80, 111, 204; new in 0.1.4)
- 0439: If the target of a death from above is destroyed, the landing belongs to the Ranged Attack Phase. A pilot hurt in
  both makes one Consciousness Roll, at the end of that phase (pp. 80, 117; new in 0.1.4, changed in 0.2)
- 0590: A charge or death from above fails if its target has been moved out of its hex. The charger stays where it is.
  The jumper falls 2 levels in the hex it aimed at (pp. 78, 80, 114; new in 0.2)
- 0450: A death from above ignores the cover penalty for Depth 1 water but does no damage on a hit to a standing
  quad's leg (pp. 80, 238; new in 0.1.4)
- 0453: On a quad's Kick Location Table, 1-3 hits a right leg from the front or rear and a front leg from either
  side (pp. 80, 239; new in 0.1.4)
- 0464: A hit on a missing limb moves inward before a lance check. In a charge between Meks, the charger takes its
  own damage on the raised shield arm before checking spikes (pp. 78, 89, 194-196; new in 0.1.4)
- 0465: Spikes cannot break twice or on a hit reduced to zero. Half a pip of damage counts for spikes and lance
  checks (pp. 90, 194, 196, 201-202, 205; new in 0.1.4)
- 0962: Tripod crews and superheavy targets modify charges, deaths from above and other physical attacks as Core says
  (pp. 236, 240; new in 0.2)
- 0964: Physical attacks at a superheavy Mek use its own table for different levels. A superheavy attacker reaches as
  far as any Mek (pp. 77, 240; new in 0.2)
- 0840: A successful death from above adds its +2 to the separate roll for unusual gravity (pp. 79-80, 121; new in 0.2)

### Ranged attacks

- 0005: Indirect fire ignores the target's partial cover, except cover from water or a building (p. 66)
- 0006: The spotter is named together with the indirect attack and no longer has to act first. Any
  unit of the same player that MegaMek lets spot can be named (pp. 62, 70, 145)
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
- 0111: For a shot along a hex border, the side hit matches the line of sight used. MegaMek chooses the line by
  default (pp. 56, 73)
- 0182: A prone Mek counts a breached arm as destroyed when it fires: it must prop itself up on the other arm
  (pp. 67, 127; new in 0.1.1)
- 0225: An ECM suite acts only on its own side of the water surface (p. 196; new in 0.1.1)
- 0227: An ECM suite in a location blown off this phase works until the phase ends (pp. 86, 95; new in 0.1.1)
- 0229: The expected damage of guided missiles looks for ECM at their target, not at an unrelated unit. Anti-missile
  systems choose their targets by it, under every rules system (pp. 192, 200, 206; new in 0.1.1)
- 0194: Night has no effect on Meks: no modifier, no MP, no rolls (p. 121; new in 0.1.2)
- 0591: At night conventional infantry cannot attack at long range or spot past its medium range, unless it has the
  implant "Sensory Implants (IR/EM Optical)" (p. 121; new in 0.2)
- 0592: All players see a minefield that is laid during play. Only fields placed before the game are hidden
  (p. 156; new in 0.2)
- 0195: Fog and blowing sand add 1 to every ranged attack and do nothing else. At the start of the Ranged Attack Phase each
  Mek makes a sensor check to ignore this for the turn. An active probe ignores it within its range (pp. 113, 121; new in
  0.1.2)
- 0260: A weapon whose bin runs empty reloads only with the ammunition its attack was declared with. If none is left, the
  attack is not made (pp. 72, 190; new in 0.1.2)
- 0261: An attack cannot be declared with a round that an earlier attack of the Mek already uses (pp. 61, 72; new in 0.1.2)
- 0401: A Thunderbolt may aim at an immobile target. An M-pod or a weapon firing flak ammunition cannot aim
  (pp. 70, 187, 189, 192, 200; new in 0.1.4)
- 0406: A Mek may fire several TAGs in one turn, all at the same target (pp. 190, 200; new in 0.1.4)
- 0408: A Mek with a Haywire pod cannot spot for indirect fire. A TAG hit still designates the target
  (p. 193; new in 0.1.4)
- 0409: Torpedoes fired at a Mek standing in Depth 1 use the standard hit table instead of the Kick Location Table
  (pp. 127, 187; new in 0.1.4)
- 0414: A rotary autocannon firing two shots jams on a roll of 2. With caseless ammunition the feed fails instead
  (p. 183; new in 0.1.4)
- 0419: A rifle does full damage to a bare facing. Any armor left reduces the whole hit by 3, to a minimum of 0
  (p. 190, errata v0.2; new in 0.1.4)
- 0438: Each group of torpedoes that would hit above water on a Mek standing in Depth 1 rolls again until it hits a
  leg (p. 187; new in 0.1.4)
- 0440: If asked, the defender chooses which hex the line of sight passes through at each border. The choice holds
  both ways for the turn (pp. 56, 73; new in 0.1.4)
- 0441: The server can ask about a line of sight before a shot or when direct fire is declared. MegaMek chooses by
  default and on a timeout (p. 56; new in 0.1.4)
- 0443: An enemy Nemesis pod on a friendly Mek in sight along the line of fire can divert Artemis IV, Narc-capable
  and semi-guided missiles fired directly (pp. 192, 194; new in 0.1.4)
- 0444: The same hex border choice applies to all Meks, even under water. Only the chosen hexes count for water
  depth (pp. 56, 62, 238; new in 0.1.4)
- 0446: A Mek can aim any Narc or iNarc pod at an immobile target (pp. 70, 188, 193, 200; new in 0.1.4)
- 0448: When firing at several targets, a Mek counts the arc of a turned turret as forward unless all its weapons
  are destroyed (pp. 61, 64; new in 0.1.4)
- 0449: With a hip hit or one or two legs lost, a prone quad can prop itself on any remaining leg. It cannot fire
  leg weapons (pp. 67, 238; new in 0.1.4)
- 0452: Missiles diverted to a friendly Mek by a Nemesis pod make just one attack roll and heat the launcher only
  once (p. 194; new in 0.1.4)
- 0575: The nearest visible friendly Mek with an enemy Nemesis pod on the line of fire draws the missiles. Ties are
  random. A miss ends the attack (p. 194; new in 0.1.4)
- 0960: A prone superheavy Mek is two levels tall (p. 240; new in 0.2)
- 0961: A prone superheavy Mek gets no partial cover (p. 240; new in 0.2)
- 0965: Woods, jungle and smoke of two levels cover a superheavy Mek (p. 240; new in 0.2)
- 0966: A superheavy tripod's technical officer spots without a modifier (pp. 203, 236; new in 0.2)
- 1355: A tripod's leg weapons keep their arcs when the torso twists. Partial cover protects the center leg too
  (p. 236; new in 0.3)

### Artillery

- 0470: A cannon miss scatters half its margin of failure, stopping at the edge of the firing arc (pp.
  155, 181-182; new in 0.2)
- 0471: A blast reaches Meks at the level struck, one level above or tall enough to reach it. Use the normal hit table
  (pp. 73, 181-182, 197; new in 0.2)
- 0473: A cannon clears mines in the hit hex on 5 or more. Roll once per player who laid mines there (p. 156; new in 0.2)
- 0572: Artillery cannons follow the ordinary rules for indirect fire and cannot make aimed shots (pp. 62, 70, 183, 200,
  248; new in 0.2)
- 0474: A missed Arrow IV scatters by the range it was launched from and stops at the edge of the firing arc (pp. 156,
  182; new in 0.2)
- 0573: An artillery cannon keeps the target, line of sight and spotter it was declared with (pp. 56-57, 62, 64, 66, 70,
  72-74, 122-123, 181, 183, 238-239; new in 0.2)
- 0475: A homing Arrow IV deals its blast to the target's hex, also on a miss. Anti-missile systems cannot engage it
  (pp. 182, 190; new in 0.2)
- 0476: A Nemesis pod beside the target can draw a homing Arrow IV (p. 194; new in 0.2)
- 0477: Meks launch Arrow IV with every type of ammunition in the Ranged Attack Phase. At 18 hexes or more the missile
  lands a turn later, and the target hex stays secret until then. A refused launch gives its player the reason (p. 182;
  new in 0.2)
- 0478: The cannon's attack announcement omits the ammunition bin (pp. 56, 61-62, 72; new in 0.2)
- 0479: Every attack is resolved in a method of its own, so that a test can watch it. It changes no rule (pp. 72-74,
  181-183, 190-191; new in 0.2)
- 0480: A spotter for a distant Arrow IV no longer gives the target hex away (p. 182; new in 0.2)
- 0481: Arrow IV takes the ordinary modifiers for a prone or spotting attacker (pp. 67, 70, 182; new in 0.2)
- 0482: A blast damages a building once. A shot at the hex hits units inside. A shot at a rooftop unit hits those
  on the roof (pp. 135-136, 181-183, 190; new in 0.2)
- 1230: Smoke and Inferno Arrow IV change the terrain after all attacks of the phase. Heavy smoke thins in the End Phase
  of the next turn and is gone a turn later (pp. 86, 121, 124, 182, 190-191; new in 0.2)
- 1231: The player chooses the spotter for an Arrow IV at a hex out of sight (pp. 62, 70, 182; new in 0.2)
- 1233: The blast of a homing Arrow IV is centered on the hex of the designated target (pp. 182, 190, 194; new in 0.2)
- 1234: An Arrow IV's target hex and a unit always count as two targets for the penalty on a second target (pp. 64, 182;
  new in 0.2)
- 1232: Tests of every Arrow IV ammunition. It changes no rule (pp. 182, 190-191; new in 0.2)
- 1235: The bots can follow the smoke and fire from Arrow IV from turn to turn (pp. 121, 124, 190-191, errata v0.2;
  new in 0.3)

### Mines and Thunder

- 0490: Thunder launchers of classes 10 to 15 lay ten points of mines. Class 20 lays twenty. Class 5 cannot fire
  Thunder (p. 193; new in 0.3)
- 0491: A missed Thunder shot scatters like a cannon shot and keeps its strength (pp. 181-182, 193; new in 0.3)
- 0492: A Mek entering a conventional minefield reveals it. Roll for each field, even your own. Each hit uses up one
  group (p. 156; new in 0.3)
- 0493: Thunder reinforces only the firing player's own fields. Each player can have up to six groups in a hex
  (pp. 156, 193; new in 0.3)
- 0494: To clear mines with missiles, a Mek needs a launcher that can do at least 15 damage. On a hit, roll once
  per player who laid mines there. A roll of 5 or more clears the hex (p. 156; new in 0.3)
- 0495: At the end of a Mek's move a working active probe reveals conventional minefields in range (p. 156, errata
  v0.2; new in 0.3)
- 0496: Conventional minefields in one hex stay separate as they are found, hit and cleared. A fall in place does
  not count as entering again (pp. 156, 200; new in 0.3)
- 0497: If you have several conventional minefields in a hex, you choose which one to reinforce with Thunder
  (pp. 156, 193; new in 0.3)
- 0498: The game announces Thunder IV in flight. It delivers 30 points of mines on impact (pp. 190-191, 193;
  new in 0.3)
- 1164: When you rejoin, you see the minefields you knew about. If the game refuses a placement you can try again.
  Infantry, hovercraft and VTOLs do not set off conventional mines (p. 156; new in 0.3)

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
- 0336: If a fully submerged Mek has a torso-mounted cockpit, loss of life support in either side torso gives the
  pilot one hit each End Phase (pp. 98, 127, 203; new in 0.1.4)
- 0416: Heavy flamer ammunition explodes for 5 damage per round left. An unused coolant pod explodes for 2
  (pp. 184, 208; new in 0.1.4)
- 0420: On an attack roll of 2 with caseless ammunition, the shot misses and the autocannon breaks down. Check the
  weapon for critical hits (pp. 191-192, 207; new in 0.1.4)
- 0429: Each pip lost from composite structure counts towards the 20 points of damage that force a Piloting Skill
  Roll (pp. 111, 205; new in 0.1.4)
- 0432: Equipment in a location breached during the Ranged or Physical Attack Phase keeps working until the phase
  ends (pp. 86, 127; new in 0.1.4)
- 0433: If only reactive armor slots remain in a location that survived the hit, a critical hit transfers inward
  unless the armor roll is 2 (p. 202; new in 0.1.4)
- 0460: A critical hit from a MASC failure can set off reactive armor in the leg on a roll of 2. It never transfers
  to the torso (pp. 202, 204; new in 0.1.4)
- 0467: An armored hip or shoulder can save the limb from being blown off only if the joint is undamaged
  (pp. 90, 191-192, 204-205, 207; new in 0.1.4)
- 0468: With a torso-mounted cockpit, reroll hits on a missing head. Rear kicks on quads transfer to rear armor.
  Shields cannot stop fall damage (pp. 77-81, 86-90, 115, 195-196, 203, 238-239; new in 0.1.4)
- 0963: Ammunition that shares one critical slot explodes once (pp. 96, 107, 240; new in 0.2)
- 0841: With Floating Criticals the second roll chooses the location, and a 2 there means the torso. A raised shield
  takes the critical hit for what it covers (pp. 95, 196; new in 0.2)
- 1000: A weapon split between the center and one side torso keeps working when damage from the other, destroyed side
  torso passes into the center (pp. 88-89, 99, 184; new in 0.2)

### Heat

- 0023: A heat shutdown does not force a Piloting Skill Roll by itself (pp. 105, 111)
- 0024: Heat causes no ammunition roll when no live explosive ammunition is left, for all units (p. 107)
- 0025: Pilot hits in the Heat Phase get their own consciousness roll (pp. 40, 98, 107, 117)
- 0026: A heat ammunition explosion of 20 or more points forces a Piloting Skill Roll in the Heat Phase
  (pp. 96, 107, 110, 117)
- 0063: A voluntary shutdown or restart takes effect in the Heat Phase. It is still declared during movement
  (pp. 104-105, errata v0.2)
- 0236: Each critical hit on a partial wing takes 1 point of its cooling, not all of it at once (p. 204; new in 0.1.2)
- 0415: A rotary autocannon short of ammunition makes heat only for the shots it fires (p. 182; new in 0.1.4)
- 0418: A bombast laser set to 12 damage makes 9 heat (p. 185; new in 0.1.4)
- 0421: A Mek with an XXL engine and improved jump jets makes 1 heat per hex jumped, with a minimum of 3
  (pp. 45, 102, 204; new in 0.1.4)
- 0424: Stealth armor adds 10 heat only while active. It adds none during shutdown or without working ECM
  (pp. 102, 202; new in 0.1.4)
- 0427: Each idle turn lowers a radical heat sink system's count by one. If destroyed, it adds 1 heat for movement
  only when the Mek moves (pp. 180, 208-209; new in 0.1.4)
- 0436: When heat sets off the bin with the most damaging round, heavy flamer ammunition counts as 5 damage per
  round (pp. 107, 184; new in 0.1.4)
- 0451: One-shot launchers cause no roll for ammunition exploding from heat, even when loaded with infernos
  (p. 107; new in 0.1.4)
- 0454: Roll for shutdown before inferno ammunition and then other ammunition. Heat from an inferno explosion can
  force more rolls at once (pp. 95, 104, 107, 192; new in 0.1.4)

### Fire and smoke

- 0027: Smoke and woods together count at most +2 for a hex, for all units (p. 124)
- 0035: Woods and jungle catch fire at the end of a phase in which they took 4 heat or 4 inferno missiles, without a
  roll (p. 123)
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
- 0407: The map menu lets a Mek fire at woods or jungle to set the hex on fire without the Tactical Operations fire
  option (p. 123; new in 0.1.4)
- 1002: Low foliage and heavy smoke in one hex between attacker and target count together once, not the foliage twice
  (pp. 57, 122, 124; new in 0.2)

### Weather and temperature

- 1006: Core rain, snowfall, wind and extreme temperatures add no attack modifier. At setup, rain turns open ground to mud
  and snowfall covers it with snow. Both prevent fires. Wind from a light gale through a storm adds 1 to
  piloting rolls outside buildings, requires a roll after each jump and clears smoke. Each level of heat or cold
  changes a Mek's heat by 2 and its rolls against heat by 1. Fire, extreme heat and weapon hits together add at most 15
  heat a turn. Heat dries up water and clears ice and snow; cold freezes water.
  The lobby shows Normal, Cold 1-3 or Heat 1-3 beside the temperature
  (pp. 79-80, 103-107, 120-125; new in 0.2)
- 1350: Rain, snow, heat and cold change the ground at the start of a scenario too (pp. 120-125; new in 0.3)
- 1363: Snowfall at the start of a scenario leaves deep snow in place (pp. 121, 125; new in 0.3)

### Buildings and bridges

- 0500: A building follows its Core class, Light to Hardened: its Threshold, Destroy Check, roof support, and the forced
  or careful entry of a Mek. Before, Total Warfare's construction factor counted (pp. 66, 130-137; new in 0.2)
- 0501: Castle Brian buildings: no Mek forces its way in, and only 21 points or more from one attacker can bring one
  down (pp. 130-135; new in 0.2)
- 0502: Any entry or damage destroys a civilian building (pp. 130, 132, 135-136; new in 0.2)
- 0503: A civilian building gives no partial cover. A shot that hits a leg through it destroys it (p. 135; new in 0.2)
- 0504: A jump may end in a civilian building or go through one that is too high to clear. It destroys that building
  (pp. 79, 132, 224; new in 0.2)
- 0505: A building is attacked and destroyed hex by hex (pp. 135, 137; new in 0.2)
- 0506: A Mek pushed or charged into a wall makes the wall take a Destroy Check. If the wall holds, the Mek stays and
  may fall one level more (pp. 114, 131, 134; new in 0.2)
- 0507: A Mek can walk between a roof and the top of a wall (pp. 131, 134; new in 0.2)
- 0508: A bridge carries weight classes, not tons. A Mek too heavy for it makes it take a Destroy Check (pp. 53, 131,
  134-135, 137; new in 0.2)
- 1224: Vehicles and infantry never overload a bridge (p. 131; new in 0.2)
- 0509: Prepares the later building fixes. It changes no rule by itself (pp. 53, 131, 135-136; new in 0.2)
- 0510: The collapse of a burning building puts the fire out (p. 136; new in 0.2)
- 0511: Each hex of a bridge is attacked like a building of its class (pp. 53, 131, 135; new in 0.2)
- 0512: A bridge falls as a whole once more than half of its hexes are gone. A Mek below it takes the damage of one
  level (pp. 53, 58, 66, 131, 137; new in 0.2)
- 0513: Only a Mek that moves or is moved onto a roof or bridge tests its support, not one that stands or falls there
  (pp. 131, 134-135; new in 0.2)
- 0514: Gravity changes the damage of a collapse. The damage counts as a fall and as physical (pp. 121, 136-137; new in
  0.2)
- 0515: At phase end, piloting rolls come before collapses. A Mek rolls once per phase for 20 points of damage (pp. 78, 110, 113-114, 131, 136-137; new in 0.2)
- 0516: A Mek displaced into a building lands at ground level. A fall inside one is a fall of no levels (pp. 113-116,
  132-133, 137; new in 0.2)
- 0517: Deaths from above, domino effects and falls follow the wall rule of 0506 too (pp. 80, 114, 116, 131; new in 0.2)
- 0518: A Mek inside a building can be charged if the charger may enter the hex (pp. 66, 78, 132-136; new in 0.2)
- 0519: A Mek in a Level 1 building can be the target of a death from above. After an attack at a Mek on a roof the
  attacker lands on the roof (pp. 50, 76, 79-80, 135-136; new in 0.2)
- 0520: Buildings have no basements for Meks (pp. 130-137; new in 0.2)
- 0521: A Mek may start the game inside a building or on its roof, whatever its weight class. A civilian building is
  destroyed (pp. 131-134; new in 0.2)
- 0522: A Mek inside a building can be pushed. The pusher follows it in by a forced entry (pp. 83, 132-134, 136; new in
  0.2)
- 0523: A club that hits the legs of a Mek in a Level 1 building strikes the building (p. 136; new in 0.2)
- 0524: Meks cross level roofs and wall tops as pavement. They can go down one level moving forward. They cannot climb
  onto a roof from the ground (pp. 46-47, 131, 134-135; new in 0.2)
- 0525: Ground movement into a building ends inside, whatever the climb mode (pp. 46, 132; new in 0.2)
- 0526: New buttons: Careful Entry, and Destructive Entry, which fails the entry roll on purpose (p. 133; new in 0.2)
- 0527: A Mek that falls on its way in fails the entry roll. One that survives a collapse may go on with the MP it has
  left (pp. 46, 133; new in 0.2)
- 0528: Crossing the roof of a burning building gives 2 heat (pp. 102, 124, 136; new in 0.2)
- 0529: A Mek can walk between a roof and the deck of a bridge (pp. 53, 131, 134; new in 0.2)
- 0530: A jump out of a building cannot start through a wall or bridge, or end inside a civilian building (pp. 131-132;
  new in 0.2)
- 0531: No basement is rolled when a Mek enters a building (pp. 130-137; new in 0.2)
- 0532: A building burns once the heat dealt to it in a phase reaches the value of its class for each level. No option
  and no roll are needed (pp. 73, 121, 123, 131, 135-136, 184, 192, errata v0.2; new in 0.2)
- 0533: Plasma weapons deal buildings the damage and heat they deal Meks (pp. 135-136, 189; new in 0.2)
- 0534: Heat destroys a civilian building (pp. 130, 135-136; new in 0.2)
- 0535: A burning building heats Meks inside and on the roof in the turn the fire starts (pp. 102-103, 124, 136; new in
  0.2)
- 0536: Fire does not weaken a building (pp. 123-124, 135-136; new in 0.2)
- 0537: Cluster and rapid-fire weapons score their largest result against a building at any range (pp. 73, 135; new in
  0.2)
- 0538: A building hex between two Meks in the same building blocks their line of sight (pp. 58, 135; new in 0.2)
- 0539: The side of a line of sight to a building along a hex border is random, and the same for the whole turn (p. 56;
  new in 0.2)
- 0540: A burning building holds light smoke up to two levels above its roof (pp. 124, 135-136; new in 0.2)
- 0541: An attack to ignite a building also damages it (pp. 123, 135; new in 0.2)
- 0542: Swarm and improved ATM missiles at a Mek inside lose no damage to the building (p. 136; new in 0.2)
- 0543: Damage from any unit counts towards a Destroy Check, except from infantry, which never damages a building. Walls
  follow their class (pp. 131, 135, 146; new in 0.2)
- 0544: A bridge without a class is Medium (p. 53; new in 0.2)
- 0545: Walking onto the map into a building needs a forced entry (pp. 131-133, 224; new in 0.2)
- 0546: Charges, pushes, deaths from above and displacement treat roofs, wall tops and bridges alike (pp. 78, 83, 131,
  134-135; new in 0.2)
- 0547: A careful entry may use the Running MP of MASC and a supercharger (pp. 133, 204; new in 0.2)
- 0548: The building rules cover quads, which count as one weight class lighter on a roof or bridge (pp. 130-137,
  238-239, errata v0.2; new in 0.2)
- 0549: Indirect fire uses building cover. The building absorbs no damage meant for the Mek (pp. 70, 136, 193; new in 0.2)
- 0561: Tests of sand and a building in one hex. It changes no rule (pp. 47, 122, 133; new in 0.2)
- 0562: A burning bridge heats Meks on it and below it, and smokes (pp. 47, 53, 124, 136, 192; new in 0.2)
- 0563: A Mek that fails a backward climb into a building stays outside, and the building makes no Destroy Check (pp.
  46, 113, 133; new in 0.2)
- 0564: A death from above cannot reach a Mek under a bridge (pp. 53, 79, 131, 136; new in 0.2)
- 0565: Hangars and fortresses follow their printed class, and gun emplacements the wall rules (pp. 130-131; new in 0.2)
- 0566: Rough, rubble or woods in a building hex add their cost and their rolls to those of the entry (pp. 47, 113,
  132-134, errata v0.2; new in 0.2)
- 0567: For punches and kicks, a Level 1 building gives +1 only if the hit table includes legs (pp. 66, 76, 136, 239;
  new in 0.2)
- 0568: The class of a bridge is read from the map before MegaMek converts it (p. 53; new in 0.2)
- 0569: Tests of where a Mek lands that falls with a roof and misses the one below. It changes no rule (pp. 113-116,
  137; new in 0.2)
- 0570: Units other than Meks keep MegaMek's basements (pp. 131-137; new in 0.2)
- 0571: Entering a burning bridge gives 2 heat at any height (pp. 53, 102, 136; new in 0.2)
- 0578: A Mek that lands on a bridge in a death from above or follows a push tests its support once, after the target
  has left (pp. 53, 80, 131, 134-135; new in 0.2)
- 0579: A direct hit on a leg behind a civilian building destroys it even without damage. A hit on a quad's leg in a
  Level 1 building strikes the building (pp. 50-51, 66, 70, 80, 125, 135-136, 239; new in 0.2)
- 0580: Wind does not affect a Mek inside a building (pp. 111, 121, 133; new in 0.2)
- 0581: Tests that count the dice of charges, deaths from above and wall entries. It changes no rule (pp. 78, 80,
  131-136; new in 0.2)
- 0582: A Mek cannot punch or kick the building it stands in (pp. 76, 135, 146; new in 0.2)
- 0583: A Mek can turn before it jumps out of a building that is taller than its Jumping MP (p. 132; new in 0.2)
- 0584: Armor that a map gives a building does not keep a Mek out (pp. 130-133; new in 0.2)
- 0585: A destroyed building leaves only rubble in its hex (p. 135; new in 0.2)
- 0586: A jump onto the map over a building counts as coming from outside (pp. 132, 224; new in 0.2)
- 0587: A unit on top of a wall cannot see into the building beside it (pp. 131, 135; new in 0.2)
- 0967: Tripods and superheavy Meks follow the building rules. A superheavy always fails a forced entry, and only a
  building as tall as the Mek hides it (pp. 236, 240-241; new in 0.2)
- 0588: A Narc or iNarc beacon can be fired at a Mek inside a building (pp. 188, 193; new in 0.2)
- 0589: A Mek that fails the roll of a domino effect falls before the building or wall it is pushed into collapses
  (pp. 114, 137; new in 0.2)
- 1220: A standing superheavy Mek needs two levels of clearance under a bridge (pp. 53, 241; new in 0.3)
- 1221: The same clearance counts when passing an enemy. Measure from the surface of intact ice (pp. 53, 124, 241;
  new in 0.3)
- 1222: A paved bridge deck counts as road for the cost of a level change. The deck gives no discount to a Mek
  passing below it (p. 53; new in 0.3)
- 1223: A Mek stepping onto a bridge deck at water level pays no extra MP for wading (pp. 53, 127; new in 0.3)

### Equipment

- 0403: A Mek projects no ECM field while its Null-Signature or Void-Signature System is on (p. 209; new in 0.1.4)
- 0404: Active stealth armor or a Void-Signature System jams the Mek's own electronics. Even a Bloodhound probe
  stops working (pp. 202, 209; new in 0.1.4)
- 0417: A machine gun array can draw the same ammunition from full-ton and half-ton bins in one attack
  (p. 72; new in 0.1.4)
- 0423: A breached PPC capacitor counts as uncharged. An intact one holds its charge without heat while the Mek is
  shut down (pp. 102, 127; new in 0.1.4)
- 0425: A Void-Signature System needs working ECM. Spending MP without leaving the hex counts as moving one hex
  (p. 209; new in 0.1.4)
- 0426: An active Blue Shield cancels the Mek's stealth systems and their heat. Its ECM field works again
  (pp. 207, 209; new in 0.1.4)
- 0430: Charging a PPC capacitor or bombast laser replaces firing that weapon. Charging must start by the end of
  the Ranged Attack Phase (pp. 185, 188; new in 0.1.4)
- 0431: A pilot cannot switch equipment or heat sinks while unconscious or in the End Phase of waking up
  (p. 117; new in 0.1.4)
- 0434: HarJel II and III split repairs as evenly as possible between a torso's front and rear when both are damaged
  (p. 208; new in 0.1.4)
- 0435: An Advanced Point Defense System can engage two flights a turn. Its cluster modifier varies with distance
  and adds to the anti-missile system's modifier (p. 206; new in 0.1.4)
- 0437: A turret turns when torso twists are declared. A critical hit locks it in place. Its weapons can still fire
  (pp. 61, 205; new in 0.1.4)
- 0457: The lobby and automatic loadouts offer special ammunition that matches the Mek's tech base, or the weapon's
  on a Mixed Tech Mek, unless both tech bases are allowed (pp. 190-193, errata v0.2; new in 0.1.4)
- 0458: An autocannon cannot switch between caseless ammunition and any other ammunition (p. 192; new in 0.1.4)
- 0461: During shutdown a conscious pilot can change the number of active heat sinks but no other equipment settings
  (pp. 103-104, 117; new in 0.1.4)
- 0463: HarJel II and III can repair a bare torso facing if the other still has armor. Armor lost to CASE or CASE II
  counts too (pp. 96-97, 208; new in 0.1.4)
- 0466: Declaring a charge or death from above cancels orders to charge PPC capacitors and bombast lasers. They keep
  charges already held (pp. 61, 78-79, 185, 188; new in 0.1.4)
- 0574: A submerged anti-missile system or Advanced Point Defense System cannot fire. A laser anti-missile system
  can still shoot at torpedoes (pp. 127, 206; new in 0.1.4)
- 0576: While a charge or death from above is pending, the attacker cannot start charging a PPC capacitor or bombast
  laser (pp. 61, 78-79, 185, 188; new in 0.1.4)
- 1004: The critical hits of a failed MASC or supercharger survive saving and loading before the Mek has moved
  (p. 204; new in 0.2)
- 1352: A Mek loaded from a file can no longer fire special ammunition that does not match its tech base. On a Mixed
  Tech Mek the weapon's tech base counts (p. 190, errata v0.2; new in 0.3)
- 1362: The game checks the bin you choose for a shot as well as the one already feeding the gun (pp. 190-193,
  errata v0.2; new in 0.3)
- 1365: A Beagle active probe takes one critical slot. Older designs and saved games keep their two-slot probes
  (p. 250; new in 0.3)
- 1354: Tests of saving and loading after a failed supercharger roll. Nothing changes in play (p. 204; new in 0.3)

### C3

- 1160: If stealth armor or a Null-Signature or Void-Signature System is on at the start of a turn, the C3 link is
  cut for that turn (pp. 199, 209; new in 0.3)
- 1161: For direct fire both the shooter and the C3 spotter must see the target. The range modifier takes account of
  ECM and the weapon's range brackets (pp. 198-200; new in 0.3)
- 1162: A unit keeps its assigned C3 master and computer through a temporary loss of contact (pp. 198-199;
  new in 0.3)
- 1163: If the company master or its computer is destroyed, each surviving lance keeps its own links (pp. 198-199;
  new in 0.3)
- 1400: Vehicles, VTOLs and battle armor share C3 ranges with Meks. A vehicle can be the master. A shutdown no
  longer lowers the Battle Value of a C3 or C3i network (pp. 198-199, 220; new in 0.3)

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
- 0405: A Mek that is shut down or whose pilot is unconscious no longer gets an empty turn to fire TAG
  (pp. 104, 200; new in 0.1.4)
- 0462: An attached iNarc pod no longer gives a Mek a turn just to try to brush it off (pp. 188, 193; new in 0.1.4)
- 0469: A player rejoining during movement gets pending charges and deaths from above in declaration order, under
  every rules system (pp. 61, 78-80; new in 0.1.4)
- 0577: Joining or loading a game replaces old charges, pushes and deaths from above with those still pending, under
  every rules system (pp. 61, 78-80, 195-196; new in 0.1.4)
- 1250: With initiative streak compensation on, the side that comes last adds 1 to its Initiative Die, up to 6. The
  winner goes back to zero (p. 39; new in 0.3)
- 0811: At initiative the bots get each side's objective points through the previous round (MegaMek objectives;
  new in 0.3)
- 1377: When you load an older save, the game gives the bots the points earned before the current round (MegaMek
  objectives; new in 0.3)
- 1360: Kit setup only. The server reads the kit's settings for bridges, minefields and C3 (new in 0.3)
- 1376: A test of force numbering no longer depends on when the faction rules finish loading. Nothing changes in
  play (new in 0.3)

## Known limits

With a non-Mek in either possible blast, MegaMek handles the whole cannon shot, including mine clearance.

Units other than Meks keep MegaMek's rules at buildings, except that their damage counts by class. The choice of a hex for a
missed fall and the order of a collapse after a displacement follow our reading where the book is silent (0515, 0516).

MegaMek can still show an ECM range while a Null-Signature or Void-Signature System is on (0403).

The questions about sight lines and displacement after a death from above are off by default (0440-0442).
Even when enabled, the sight line question is skipped with simultaneous fire, double-blind play or the Tactical
Operations sight and cover options.

Sleet, hail, ice storms, lightning storms and tornadoes keep MegaMek's own effects. Core temperature and wind through
storm strength still count. Hover vehicles and VTOLs keep MegaMek's movement in wind (1006).

The lobby checks special ammunition when choosing a loadout. A Mek loaded from a file keeps its ammunition (0457).
The game checks it again before firing (1352, 1362).
