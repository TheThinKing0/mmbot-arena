/*
 * Copyright (C) 2001-2004 Ben Mazur (bmazur@sev.org)
 * Copyright (C) 2025-2026 The MegaMek Team. All Rights Reserved.
 *
 * This file is part of MegaMek.
 *
 * MegaMek is free software: you can redistribute it and/or modify
 * it under the terms of the GNU General Public License (GPL),
 * version 3 or (at your option) any later version,
 * as published by the Free Software Foundation.
 *
 * MegaMek is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty
 * of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
 * See the GNU General Public License for more details.
 *
 * A copy of the GPL should have been included with this project;
 * if not, see <https://www.gnu.org/licenses/>.
 *
 * NOTICE: The MegaMek organization is a non-profit group of volunteers
 * creating free software for the BattleTech community.
 *
 * MechWarrior, BattleMech, `Mech and AeroTech are registered trademarks
 * of The Topps Company, Inc. All Rights Reserved.
 *
 * Catalyst Game Labs and the Catalyst Game Labs logo are trademarks of
 * InMediaRes Productions, LLC.
 *
 * MechWarrior Copyright Microsoft Corporation. MegaMek was created under
 * Microsoft's "Game Content Usage Rules"
 * <https://www.xbox.com/en-US/developers/rules> and it is not endorsed by or
 * affiliated with Microsoft.
 */

package megamek.common.actions;

import java.io.Serial;
import java.util.OptionalInt;

import megamek.client.ui.Messages;
import megamek.common.CriticalSlot;
import megamek.common.Hex;
import megamek.common.ToHitData;
import megamek.common.compute.Compute;
import megamek.common.compute.ComputeArc;
import megamek.common.compute.ComputeSideTable;
import megamek.common.equipment.MiscMounted;
import megamek.common.equipment.MiscType;
import megamek.common.equipment.Mounted;
import megamek.common.equipment.enums.MiscTypeFlag;
import megamek.common.game.Game;
import megamek.common.interfaces.ILocationExposureStatus;
import megamek.common.options.OptionsConstants;
import megamek.common.rolls.TargetRoll;
import megamek.common.rules.RulesPhysical;
import megamek.common.units.Entity;
import megamek.common.units.Mek;
import megamek.common.units.Targetable;
import megamek.logging.MMLogger;

/**
 * The attacker makes a club attack on the target. This also covers mek melee weapons like hatchets.
 *
 * @author Ben
 * @since April 3, 2002, 2:37 PM
 */
public class ClubAttackAction extends PhysicalAttackAction {
    private static final MMLogger LOGGER = MMLogger.create(ClubAttackAction.class);

    @Serial
    private static final long serialVersionUID = -8744665286254604559L;
    private MiscMounted club;
    private final int aiming;
    private boolean zweihandering;
    private boolean isVibrobladeActive;

    /**
     * Creates new ClubAttackAction
     */
    public ClubAttackAction(int entityId, int targetId, MiscMounted club,
          int aimTable) {
        super(entityId, targetId);
        this.club = club;
        aiming = aimTable;
        isVibrobladeActive = isInActiveMode(club);
    }

    /**
     * Creates a new club attack
     *
     * @param entityId      - id of entity performing the attack
     * @param targetType    - type of target
     * @param targetId      - id of target
     * @param club          - The <code>Mounted</code> of the weapon doing the attack
     * @param zweihandering - a boolean indicating whether the attacker is zweihandering (using both hands)
     */
    public ClubAttackAction(int entityId, int targetType, int targetId, MiscMounted club, int aimTable,
          boolean zweihandering) {
        super(entityId, targetType, targetId);
        this.club = club;
        aiming = aimTable;
        this.zweihandering = zweihandering;
        isVibrobladeActive = isInActiveMode(club);
    }

    private static boolean isInActiveMode(MiscMounted club) {
        return (club != null) && club.getType().isVibroblade() && club.curMode().equals("Active");
    }

    public void setVibrobladeActive(boolean isActive) {
        isVibrobladeActive = isActive;
    }

    /** With this attack under Core Rules (p.196), otherwise by the blade's mode. */
    public boolean isVibrobladeActive() {
        return Game.rulesManager.getRulesPhysical().declaresPhysicalWeapons()
              ? isVibrobladeActive : isInActiveMode(club);
    }

    /**
     * Damage for the club attack
     *
     * @param entity         - the entity performing the attack
     * @param club           - The <code>Mounted</code> of the weapon doing the attack
     * @param targetInfantry - whether this attack targets infantry
     * @param zweihandering  - a boolean indicating whether the attacker is zweihandering (using both hands)
     *
     * @return an integer of the damage dealt
     */
    public static int getDamageFor(Entity entity, MiscMounted club, boolean targetInfantry, boolean zweihandering) {
        return getDamageFor(entity, club, targetInfantry, zweihandering, isInActiveMode(club));
    }

    public static int getDamageFor(Entity entity, MiscMounted club, boolean targetInfantry, boolean zweihandering,
          boolean isVibrobladeActive) {
        return getDamageFor(entity, club, targetInfantry, zweihandering, isVibrobladeActive,
              !targetInfantry && Game.rulesManager.getRulesPhysical().isPhysicalDamageHalvedByStruckLocation());
    }

    public static int getDamageFor(Entity entity, MiscMounted club, Targetable target, boolean zweihandering) {
        return getDamageFor(entity, club, target, zweihandering, isInActiveMode(club));
    }

    public static int getDamageFor(Entity entity, MiscMounted club, Targetable target,
          boolean zweihandering, boolean isVibrobladeActive) {
        return getDamageFor(entity, club, target.isConventionalInfantry(), zweihandering,
              isVibrobladeActive,
              Game.rulesManager.getRulesPhysical().isPhysicalDamageHalvedByStruckLocation(target));
    }

    private static int getDamageFor(Entity entity, MiscMounted club, boolean targetInfantry,
          boolean zweihandering, boolean isVibrobladeActive, boolean byLocation) {
        MiscType mType = club.getType();
        int nDamage = (int) Math.floor(entity.getWeight() / 5.0);
        if (mType.hasFlag(MiscTypeFlag.S_SWORD)) {
            nDamage = (int) (Math.ceil(entity.getWeight() / 10.0) + 1.0);
        } else if (mType.hasFlag(MiscTypeFlag.S_RETRACTABLE_BLADE)) {
            nDamage = (int) Math.ceil(entity.getWeight() / 10.0);
        } else if (mType.hasFlag(MiscTypeFlag.S_MACE)) {
            nDamage = (int) Math.ceil(entity.getWeight() / 4.0);
        } else if (mType.hasFlag(MiscTypeFlag.S_PILE_DRIVER)) {
            // Pile Drivers have constant damage, not variable like most.
            nDamage = 10;
        } else if (mType.hasFlag(MiscTypeFlag.S_FLAIL)) {
            // Flails have constant damage, not variable like most.
            nDamage = 9;
        } else if (mType.hasFlag(MiscTypeFlag.S_DUAL_SAW)) {
            if (targetInfantry) {
                nDamage = Compute.d6();
            } else {
                // Saws have constant damage, not variable like most.
                nDamage = 7;
            }
        } else if (mType.hasFlag(MiscTypeFlag.S_CHAINSAW)) {
            if (targetInfantry) {
                nDamage = Compute.d6();
            } else {
                // Saws have constant damage, not variable like most.
                nDamage = 5;
            }
        } else if (mType.hasFlag(MiscTypeFlag.S_BACKHOE)) {
            // Backhoes have constant damage, not variable like most.
            nDamage = 6;
        } else if (mType.hasFlag(MiscTypeFlag.S_MINING_DRILL)) {
            // Mining drills have constant damage, not variable like most.
            nDamage = 4;
        } else if (mType.hasFlag(MiscTypeFlag.S_WRECKING_BALL)) {
            // Wrecking Balls have constant damage, not variable like most.
            nDamage = 8;
        } else if (mType.hasFlag(MiscTypeFlag.S_BUZZSAW)) {
            // buzzsaw does 2d6 damage, not weight dependant
            nDamage = Compute.d6(2);
        } else if (mType.isVibroblade()) {
            int activeDamage = mType.hasFlag(MiscTypeFlag.S_VIBRO_LARGE) ? 14
                  : (mType.hasFlag(MiscTypeFlag.S_VIBRO_MEDIUM) ? 10 : 7);
            if (isVibrobladeActive) {
                nDamage = activeDamage;
            } else {
                // when not active a vibro blade does normal sword damage
                nDamage = (int) (Math.ceil(entity.getWeight() / 10.0) + 1.0);
                nDamage = Game.rulesManager.getRulesPhysical().getInactiveBladeDamage(nDamage, activeDamage);
            }
        } else if (mType.hasFlag(MiscTypeFlag.S_CHAIN_WHIP)) {
            nDamage = 3;
        } else if (mType.hasFlag(MiscTypeFlag.S_COMBINE)) {
            if (targetInfantry) {
                nDamage = Compute.d6();
            } else {
                nDamage = 3;
            }
        } else if (mType.hasFlag(MiscTypeFlag.S_ROCK_CUTTER)) {
            nDamage = 5;
        } else if (mType.hasFlag(MiscTypeFlag.S_SPOT_WELDER)) {
            nDamage = 5;
        }

        // SMASH! CamOps, pg. 82
        if (zweihandering) {
            nDamage += (int) Math.floor(entity.getWeight() / 10.0);
        }

        // TSM doesn't apply to some weapons, including Saws.
        if ((entity instanceof Mek) && ((Mek) entity).hasActiveTSM()
              && !(mType.hasFlag(MiscTypeFlag.S_DUAL_SAW)
              || mType.hasFlag(MiscTypeFlag.S_CHAINSAW)
              || mType.hasFlag(MiscTypeFlag.S_PILE_DRIVER)
              || mType.hasFlag(MiscTypeFlag.S_WRECKING_BALL)
              || mType.hasFlag(MiscTypeFlag.S_FLAIL)
              || (mType.isVibroblade() && isVibrobladeActive)
              || mType.hasFlag(MiscTypeFlag.S_BUZZSAW)
              || mType.hasFlag(MiscTypeFlag.S_MINING_DRILL)
              || mType.hasFlag(MiscTypeFlag.S_ROCK_CUTTER)
              || mType.hasFlag(MiscTypeFlag.S_SPOT_WELDER)
              || mType.hasFlag(MiscTypeFlag.S_CHAIN_WHIP) || mType.hasFlag(MiscTypeFlag.S_COMBINE))) {
            nDamage *= 2;
        }
        int clubLocation = club.getLocation();
        // tree clubs don't have a location--use right arm (is this okay?)
        if (clubLocation == Entity.LOC_NONE) {
            clubLocation = Mek.LOC_RIGHT_ARM;
        }

        if ((entity.getLocationStatus(clubLocation) == ILocationExposureStatus.WET) && !byLocation) {
            nDamage /= 2;
        }

        if (targetInfantry) {
            nDamage = Math.max(1, nDamage / 10);
        }

        return nDamage + entity.modifyPhysicalDamageForMeleeSpecialist();
    }

    /**
     * Modifiers to the to-hit roll for specific weapons
     *
     * @param clubType A physical weapon
     *
     * @return The modifier to hit with the weapon
     */
    public static int getHitModFor(MiscType clubType) {
        if (clubType.hasFlag(MiscTypeFlag.S_PILE_DRIVER)) {
            return 2;
        } else if (clubType.hasFlag(MiscTypeFlag.S_BACKHOE)
              || clubType.hasFlag(MiscTypeFlag.S_ROCK_CUTTER)
              || clubType.hasFlag(MiscTypeFlag.S_WRECKING_BALL)
              || clubType.hasFlag(MiscTypeFlag.S_MACE)) {
            return 1;
        } else if (clubType.hasFlag(MiscTypeFlag.S_CHAINSAW)
              || clubType.hasFlag(MiscTypeFlag.S_DUAL_SAW)
              || clubType.hasFlag(MiscTypeFlag.S_FLAIL)) {
            return 0;
        } else if (clubType.hasFlag(MiscTypeFlag.S_HATCHET)
              || clubType.hasFlag(MiscTypeFlag.S_MINING_DRILL)) {
            return -1;
        } else if (clubType.hasFlag(MiscTypeFlag.S_COMBINE)
              || clubType.hasFlag(MiscTypeFlag.S_RETRACTABLE_BLADE)
              || clubType.hasFlag(MiscTypeFlag.S_SWORD)
              || clubType.hasFlag(MiscTypeFlag.S_CHAIN_WHIP)
              || clubType.isVibroblade()
              || clubType.hasFlag(MiscTypeFlag.S_COMBINE)) {
            return -2;
        } else if (clubType.hasFlag(MiscTypeFlag.S_LANCE)) {
            return clubType.getToHitModifier(null);
        } else {
            return -1;
        }
    }

    /**
     * @return true if the entity is zweihandering (attacking with both hands)
     */
    public boolean isZweihandering() {
        return zweihandering;
    }

    public ToHitData toHit(Game game) {
        return ClubAttackAction.toHit(game, getEntityId(),
              game.getTarget(getTargetType(), getTargetId()), getClub(),
              aiming, zweihandering);
    }

    /**
     * To-hit number for the specified club to hit
     *
     * @param game          The current {@link Game}
     * @param attackerId    - attacker id
     * @param target        <code>Targetable</code> of the target
     * @param club          - <code>Mounted</code> of the weapon
     * @param zweihandering - a boolean indicating whether the attacker is zweihandering (using both hands)
     *
     */
    public static ToHitData toHit(Game game, int attackerId,
          Targetable target, Mounted<?> club, int aimTable, boolean zweihandering) {
        final Entity ae = game.getEntity(attackerId);
        return toHit(game, attackerId, target, club, aimTable, zweihandering,
              (ae == null) ? 0 : ae.getSecondaryFacing());
    }

    /**
     * Can the attacker use the club or physical weapon after a torso twist it may still make this turn? The attacker is
     * not changed. Core pp.61-62
     */
    public static boolean canAttackAfterTorsoTwist(Game game, int attackerId, Targetable target, Mounted<?> club) {
        final Entity ae = game.getEntity(attackerId);
        if ((ae == null) || (target == null) || !game.getPhase().isPhysical()
              || !Game.rulesManager.getRulesPhysical().canTorsoTwistInPhysicalPhase()
              || ae.getArmsFlipped() || !ae.canChangeSecondaryFacing()) {
            return false;
        }
        for (int twist = 1; twist < 6; twist++) {
            int torsoFacing = (ae.getFacing() + twist) % 6;
            if (ae.isValidSecondaryFacing(torsoFacing) && (toHit(game, attackerId, target, club,
                  ToHitData.HIT_NORMAL, false, torsoFacing).getValue() != TargetRoll.IMPOSSIBLE)) {
                return true;
            }
        }
        return false;
    }

    /** To-hit number for the specified club with the torso turned to the given facing */
    private static ToHitData toHit(Game game, int attackerId, Targetable target, Mounted<?> club, int aimTable,
          boolean zweihandering, int torsoFacing) {
        final Entity ae = game.getEntity(attackerId);
        MiscType clubType;
        // arguments legal?
        if (ae == null) {
            LOGGER.error("Attacker not valid");
            return new ToHitData(TargetRoll.IMPOSSIBLE, "Attacker not valid");
        }
        if (target == null) {
            LOGGER.error("target not valid");
            return new ToHitData(TargetRoll.IMPOSSIBLE, "target not valid");
        }
        if (club == null) {
            throw new IllegalArgumentException("Club is null");
        }
        if (club.getType() == null) {
            throw new IllegalArgumentException("Club type is null");
        } else {
            clubType = (MiscType) club.getType();
        }

        String impossible = PhysicalAttackAction.toHitIsImpossible(game, ae,
              target);
        if (impossible != null) {
            return new ToHitData(TargetRoll.IMPOSSIBLE, impossible);
        }

        // non-meks can't club
        if (!(ae instanceof Mek)) {
            return new ToHitData(TargetRoll.IMPOSSIBLE, "Non-meks can't club");
        }

        // if somehow carrying cargo while holding a club
        if (!ae.canFireWeapon(Mek.LOC_LEFT_ARM) || !ae.canFireWeapon(Mek.LOC_LEFT_ARM)) {
            return new ToHitData(TargetRoll.IMPOSSIBLE,
                  Messages.getString("WeaponAttackAction.CantFireWhileCarryingCargo"));
        }

        // Quads can't club...
        // except for torso mounted industrial tools of course!
        if (ae.entityIsQuad()
              && !(clubType.hasFlag(MiscTypeFlag.S_BACKHOE))
              && !(clubType
              .hasFlag(MiscTypeFlag.S_WRECKING_BALL))
              // && !(clubType.hasFlag(MiscTypeFlag.S_LANCE))
              // Not sure if Lance can be used on a quad, comment out for now.
              && !(clubType.hasFlag(MiscTypeFlag.S_BUZZSAW))
              && !(clubType.hasFlag(MiscTypeFlag.S_DUAL_SAW))
              && !(clubType.hasFlag(MiscTypeFlag.S_COMBINE))
              && !(clubType.hasFlag(MiscTypeFlag.S_CHAINSAW))) {
            return new ToHitData(TargetRoll.IMPOSSIBLE, "Attacker is a quad");
        }

        if (clubType.hasFlag(MiscTypeFlag.S_RETRACTABLE_BLADE)
              && !((Mek) ae).hasExtendedRetractableBlade()
              && !Game.rulesManager.getRulesPhysical().isRetractableBladeAlwaysReady()) {
            return new ToHitData(TargetRoll.IMPOSSIBLE, "Blade is Retracted.");
        }

        if ((ae.getGrappled() != Entity.NONE)
              && (ae.getGrappleSide() == Entity.GRAPPLE_LEFT)
              && (club.getLocation() == Mek.LOC_LEFT_ARM)) {
            return new ToHitData(TargetRoll.IMPOSSIBLE, "impossible");
        }

        if ((ae.getGrappled() != Entity.NONE)
              && (ae.getGrappleSide() == Entity.GRAPPLE_RIGHT)
              && (club.getLocation() == Mek.LOC_RIGHT_ARM)) {
            return new ToHitData(TargetRoll.IMPOSSIBLE, "impossible");
        }

        Hex attHex = game.getBoard().getHex(ae.getPosition());
        Hex targHex = game.getBoard().getHex(target.getPosition());
        final int attackerElevation = ae.getElevation() + attHex.getLevel();
        final int attackerHeight = attackerElevation + Game.rulesManager.getRulesPhysical().getPhysicalReach(ae);
        final int targetElevation = target.getElevation()
              + targHex.getLevel();
        final int targetHeight = targetElevation + target.getHeight();
        final boolean bothArms = (club.getType().hasFlag(MiscType.F_CLUB)
              && club.getType().hasFlag(MiscTypeFlag.S_CLUB))
              || zweihandering;
        // Cast is safe because non-'Meks never even get here.
        final boolean hasClaws = ((Mek) ae).hasClaw(Mek.LOC_RIGHT_ARM)
              || ((Mek) ae).hasClaw(Mek.LOC_LEFT_ARM);
        boolean needsHand = true;
        final boolean armMounted = (club.getLocation() == Mek.LOC_LEFT_ARM
              || club.getLocation() == Mek.LOC_RIGHT_ARM);

        final boolean checkEachArm = Game.rulesManager.getRulesPhysical().checksHandPerArm();
        if ((hasClaws && !checkEachArm)
              || (clubType.hasFlag(MiscTypeFlag.S_RETRACTABLE_BLADE)
                    && Game.rulesManager.getRulesPhysical().isRetractableBladeAlwaysReady())
              || (clubType.hasFlag(MiscTypeFlag.S_BACKHOE))
              || (clubType.hasFlag(MiscTypeFlag.S_BUZZSAW))
              || (clubType.hasFlag(MiscTypeFlag.S_CHAINSAW))
              || (clubType.hasFlag(MiscTypeFlag.S_COMBINE))
              || (clubType.hasFlag(MiscTypeFlag.S_DUAL_SAW))
              || (clubType.hasFlag(MiscTypeFlag.S_FLAIL))
              || (clubType.hasFlag(MiscTypeFlag.S_LANCE) && !checkEachArm)
              || (clubType.hasFlag(MiscTypeFlag.S_MINING_DRILL))
              || (clubType.hasFlag(MiscTypeFlag.S_PILE_DRIVER))
              || (clubType.hasFlag(MiscTypeFlag.S_ROCK_CUTTER))
              || (clubType.hasFlag(MiscTypeFlag.S_SPOT_WELDER))
              || (clubType
              .hasFlag(MiscTypeFlag.S_WRECKING_BALL))) {
            needsHand = false;
        }

        ToHitData toHit;

        if (bothArms) {
            // check if both arms are present & operational
            if (ae.isLocationBad(Mek.LOC_RIGHT_ARM)
                  || ae.isLocationBad(Mek.LOC_LEFT_ARM)) {
                return new ToHitData(TargetRoll.IMPOSSIBLE, "Arm missing");
            }
            // check if attacker has fired arm-mounted weapons
            if (ae.isBarredByFiring(Mek.LOC_RIGHT_ARM)
                  || ae.isBarredByFiring(Mek.LOC_LEFT_ARM)) {
                return new ToHitData(TargetRoll.IMPOSSIBLE,
                      "Weapons fired from arm this turn");
            }
            // need shoulder and hand actuators
            if (!ae.hasWorkingSystem(Mek.ACTUATOR_SHOULDER, Mek.LOC_RIGHT_ARM)
                  || !ae.hasWorkingSystem(Mek.ACTUATOR_SHOULDER,
                  Mek.LOC_LEFT_ARM)) {
                return new ToHitData(TargetRoll.IMPOSSIBLE,
                      "Shoulder actuator destroyed");
            }
            if (needsHand && (isHandLacking((Mek) ae, Mek.LOC_RIGHT_ARM, true, checkEachArm)
                  || isHandLacking((Mek) ae, Mek.LOC_LEFT_ARM, true, checkEachArm))) {
                return new ToHitData(TargetRoll.IMPOSSIBLE,
                      "Hand actuator destroyed");
            }
        } else {
            // check if location is present
            if (ae.isLocationBad(club.getLocation())) {
                return new ToHitData(TargetRoll.IMPOSSIBLE, "Arm missing");
            }
            // check if attacker has fired arm-mounted weapons
            if (ae.isBarredByFiring(club.getLocation()) && armMounted) {
                return new ToHitData(TargetRoll.IMPOSSIBLE,
                      "Weapons fired from arm this turn");
            }
            // need shoulder and hand actuators
            if (armMounted
                  && !ae.hasWorkingSystem(Mek.ACTUATOR_SHOULDER,
                  club.getLocation())) {
                return new ToHitData(TargetRoll.IMPOSSIBLE,
                      "Shoulder actuator destroyed");
            }
            if (armMounted
                  && needsHand
                  && isHandLacking((Mek) ae, club.getLocation(), false, checkEachArm)) {
                return new ToHitData(TargetRoll.IMPOSSIBLE,
                      "Hand actuator destroyed");
            }
        }

        if ((bothArms ? (ae.hasRaisedShield(Mek.LOC_RIGHT_ARM) || ae.hasRaisedShield(Mek.LOC_LEFT_ARM))
              : ae.hasRaisedShield(club.getLocation()))
              && Game.rulesManager.getRulesPhysical().isShieldCoverageByArm()) {
            return new ToHitData(TargetRoll.IMPOSSIBLE, "Arm is behind a raised shield");
        }

        if ((aimTable != ToHitData.HIT_NORMAL) && !hasHitTableChoice(clubType)
              && Game.rulesManager.getRulesPhysical().limitsHitTableChoice()) {
            return new ToHitData(TargetRoll.IMPOSSIBLE, "Weapon cannot choose a hit location table");
        }

        if ((bothArms || armMounted) && ae.getArmsFlipped()
              && Game.rulesManager.getRulesPhysical().blocksClubWithFlippedArms()) {
            return new ToHitData(TargetRoll.IMPOSSIBLE, "Arms are flipped to the rear");
        }

        // check for no/minimal arms quirk
        if (armMounted && ae.hasQuirk(OptionsConstants.QUIRK_NEG_NO_ARMS)) {
            return new ToHitData(TargetRoll.IMPOSSIBLE, "No/minimal arms");
        }

        // club must not be damaged
        if ((ae.getBadCriticalSlots(CriticalSlot.TYPE_EQUIPMENT,
              ae.getEquipmentNum(club), club.getLocation()) > 0)) {
            return new ToHitData(TargetRoll.IMPOSSIBLE, "Club is damaged");
        }

        OptionalInt levelTable = Game.rulesManager.getRulesPhysical().getDifferentLevelsTable(target,
              targetElevation - attackerElevation, RulesPhysical.LevelAttack.CLUB);

        // check elevation (target must be within one level, except for VTOL)
        if (target.isAirborneVTOLorWIGE()) {
            if (((targetElevation - attackerElevation) > 3)
                  || ((targetElevation - attackerElevation) < 0)) {
                return new ToHitData(TargetRoll.IMPOSSIBLE,
                      "Target elevation not in range");
            }
        } else if (levelTable.isPresent() ? levelTable.getAsInt() == TargetRoll.IMPOSSIBLE
              : (targetHeight < attackerElevation) || (targetElevation > attackerHeight)) {
            return new ToHitData(TargetRoll.IMPOSSIBLE,
                  "Target elevation not in range");
        }

        // check facing
        // Tripods can only club targets in front arc per IO:AE p.158
        int clubArc;
        if (bothArms || ae.isTripodMek()) {
            clubArc = Compute.ARC_FORWARD;
        } else {
            if (club.getLocation() == Mek.LOC_LEFT_ARM) {
                clubArc = Compute.ARC_LEFT_ARM;
            } else if (armMounted) {
                clubArc = Compute.ARC_RIGHT_ARM;
            } else if (club.isRearMounted()) {
                clubArc = Compute.ARC_REAR;
            } else {
                clubArc = Compute.ARC_FORWARD;
            }
        }
        if (!ComputeArc.isInArc(ae.getPosition(), torsoFacing, target,
              clubArc)) {
            return new ToHitData(TargetRoll.IMPOSSIBLE, "Target not in arc");
        }

        // can't club while prone
        if (ae.isProne()) {
            return new ToHitData(TargetRoll.IMPOSSIBLE, "Attacker is prone");
        }

        // Core p.77. A picked-up club doesn't have a location: use the right arm, as getDamageFor does
        int limb = (club.getLocation() == Entity.LOC_NONE) ? Mek.LOC_RIGHT_ARM : club.getLocation();
        if (Game.rulesManager.getRulesPhysical().blocksSubmergedTarget()
              && (target instanceof Mek submerged) && submerged.isUnderwater()
              && (ae.getLocationStatus(limb) != ILocationExposureStatus.WET)) {
            return new ToHitData(TargetRoll.IMPOSSIBLE, "Target is fully submerged");
        }

        // Can we club the prone mek?
        if (levelTable.isEmpty() && (target instanceof Entity) && ((Entity) target).isProne()) {
            if (Game.rulesManager.getRulesPhysical().cannotClubProne(targetElevation, attackerElevation)) {
                return new ToHitData(TargetRoll.IMPOSSIBLE,
                      Messages.getString("PhysicalAttackAction.ProneMekClub"));
            }
        }

        // Attacks against adjacent buildings automatically hit.
        if ((target.getTargetType() == Targetable.TYPE_BUILDING)
              || (target.getTargetType() == Targetable.TYPE_FUEL_TANK)
              || (target.isBuildingEntityOrGunEmplacement())) {
            return new ToHitData(TargetRoll.AUTOMATIC_SUCCESS,
                  "Targeting adjacent building.");
        }

        // Set the base BTH
        int base = ae.getCrew().getPiloting();

        // Various versions of physical weapons have different base bonuses and
        // penalties.
        toHit = new ToHitData(base, "base");
        toHit.addModifier(getHitModFor(clubType), clubType.getName());

        boolean deferCover = deferWaterCover(game, ae, target);
        setCommonModifiers(toHit, game, ae, target, deferCover);

        // damaged or missing actuators
        if (bothArms) {
            if (!ae.hasWorkingSystem(Mek.ACTUATOR_UPPER_ARM, Mek.LOC_RIGHT_ARM)) {
                toHit.addModifier(2, "Upper arm actuator destroyed");
            }
            if (!ae.hasWorkingSystem(Mek.ACTUATOR_UPPER_ARM, Mek.LOC_LEFT_ARM)) {
                toHit.addModifier(2, "Upper arm actuator destroyed");
            }
            if (!ae.hasWorkingSystem(Mek.ACTUATOR_LOWER_ARM, Mek.LOC_RIGHT_ARM)) {
                toHit.addModifier(2, "Lower arm actuator missing or destroyed");
            }
            if (!ae.hasWorkingSystem(Mek.ACTUATOR_LOWER_ARM, Mek.LOC_LEFT_ARM)) {
                toHit.addModifier(2, "Lower arm actuator missing or destroyed");
            }
            if (hasClaws) {
                toHit.addModifier(2, "Mek has claws");
            }
            if (ae.hasFunctionalArmAES(Mek.LOC_RIGHT_ARM)
                  && ae.hasFunctionalArmAES(Mek.LOC_LEFT_ARM)) {
                toHit.addModifier(-1, "AES modifier");
            }
        } else {
            if (armMounted && !ae.hasWorkingSystem(Mek.ACTUATOR_UPPER_ARM,
                  club.getLocation())) {
                toHit.addModifier(2, "Upper arm actuator destroyed");
            }
            if (armMounted && !ae.hasWorkingSystem(Mek.ACTUATOR_LOWER_ARM,
                  club.getLocation())) {
                toHit.addModifier(2, "Lower arm actuator missing or destroyed");
            }
            // Rules state +2 bth if your using a club with claws.
            if (hasClaws
                  && (clubType.hasFlag(MiscTypeFlag.S_CLUB))) {
                toHit.addModifier(2, "Mek has claws");
            }
            if (ae.hasFunctionalArmAES(club.getLocation())) {
                toHit.addModifier(-1, "AES modifier");
            }
        }

        // Overhead Arms quirk (BMM p.85): arm-mounted physical weapon attacks suffer a +2 to-hit penalty.
        if (armMounted && ae.hasQuirk(OptionsConstants.QUIRK_POS_OVERHEAD_ARMS)) {
            toHit.addModifier(2, Messages.getString("PhysicalAttackAction.OverheadArms"));
        }

        // elevation
        if (game.getOptions().booleanOption(OptionsConstants.ADVANCED_COMBAT_CLUBS_PUNCH)
              && (target instanceof Mek)) {
            toHit.setHitTable(ToHitData.HIT_PUNCH);
            if ((attackerHeight == targetElevation) && !ae.isHullDown()) {
                if (target.getHeight() == 0) {
                    toHit.setHitTable(ToHitData.HIT_NORMAL);
                } else {
                    toHit.setHitTable(ToHitData.HIT_KICK);
                }
            } else {
                if (ae.isHullDown()) {
                    toHit.setHitTable(ToHitData.HIT_KICK);
                } else {
                    toHit.setHitTable(ToHitData.HIT_PUNCH);
                }
            }
            if (isConvertedQuadVee(target, game)) {
                toHit.setHitTable(ToHitData.HIT_PUNCH);
            }
        } else if (levelTable.isPresent() && (attackerElevation != targetElevation)) {
            // As against other Meks: a hit location table may be chosen where the full one is used and the target is prone
            boolean chosen = (aimTable != ToHitData.HIT_NORMAL) && target instanceof Entity entity && entity.isProne()
                  && Game.rulesManager.getRulesPhysical().isHitTableChosenAgainstProneMekAbove();
            toHit.setHitTable(chosen ? aimTable : levelTable.getAsInt());
            if (chosen) {
                toHit.addModifier(4, "called shot");
            }
        } else {
            if (attackerElevation == targetElevation) {
                toHit.setHitTable(aimTable);
                if (aimTable != ToHitData.HIT_NORMAL) {
                    toHit.addModifier(4, "called shot");
                }
            } else if (attackerElevation < targetElevation) {
                if (target.getHeight() == 0) {
                    if (isConvertedQuadVee(target, game)) {
                        toHit.setHitTable(ToHitData.HIT_PUNCH);
                    } else if ((aimTable != ToHitData.HIT_NORMAL) && (target instanceof Mek)
                          && Game.rulesManager.getRulesPhysical().isHitTableChosenAgainstProneMekAbove()) {
                        toHit.setHitTable(aimTable);
                        toHit.addModifier(4, "called shot");
                    } else {
                        toHit.setHitTable(ToHitData.HIT_NORMAL);
                    }
                } else {
                    toHit.setHitTable(ToHitData.HIT_KICK);
                }
            } else {
                toHit.setHitTable(ToHitData.HIT_PUNCH);
            }
        }


        // factor in target side
        toHit.setSideTable(ComputeSideTable.sideTable(ae, target));

        // done!
        applyBuildingCover(toHit, game, ae, target);
        return deferCover ? applyWaterCover(toHit, ae, target, club.getLocation()) : toHit;
    }

    /** Core p.81, the weapons marked "Option" */
    public static boolean hasHitTableChoice(MiscType weapon) {
        return weapon.isVibroblade() || weapon.hasAnyFlag(MiscTypeFlag.S_HATCHET, MiscTypeFlag.S_MACE,
              MiscTypeFlag.S_RETRACTABLE_BLADE, MiscTypeFlag.S_SWORD);
    }

    private static boolean isHandLacking(Mek attacker, int arm, boolean bothArms, boolean checkEachArm) {
        if (attacker.hasWorkingSystem(Mek.ACTUATOR_HAND, arm)) {
            return false;
        }
        if (!checkEachArm) {
            return true;
        }
        // A club needs a grip on each side. A built-in weapon only needs a hand if the arm had one.
        return bothArms ? !attacker.hasClaw(arm) : attacker.hasSystem(Mek.ACTUATOR_HAND, arm);
    }

    public int getLeagueAimingTable() {
        return aiming;
    }

    public MiscMounted getClub() {
        return club;
    }

    public void setClub(MiscMounted club) {
        this.club = club;
    }

    @Override
    public String toSummaryString(final Game game) {
        final String roll = this.toHit(game).getValueAsString();
        final String club = this.getClub().getName();
        return Messages.getString("BoardView1.ClubAttackAction", club, roll);
    }
}
