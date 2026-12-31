package megamek.client.bot.princess;

import java.math.BigDecimal;
import java.nio.charset.StandardCharsets;
import java.util.HexFormat;
import megamek.common.battleArmor.BattleArmor;
import megamek.common.equipment.Mounted;
import megamek.common.interfaces.ILocationExposureStatus;
import megamek.common.options.OptionsConstants;
import megamek.common.units.ConvInfantry;
import megamek.common.units.Entity;
import megamek.common.units.Tank;
import megamek.common.units.VTOL;

/** Canonical UNITS 1 rows for live, located, visible full sheets only. */
final class TargetSheets {
    private TargetSheets() {}
    static String header(boolean effective) {
        return effective ? "UNITS\t1\ttacops_vehicle_effective=1\n" : "UNITS\t1\n";
    }
    static String header(Entity a) {
        return header(a.getGame().getOptions().booleanOption(OptionsConstants.ADVANCED_COMBAT_TAC_OPS_VEHICLE_EFFECTIVE));
    }
    private static String hex(String s) {
        return HexFormat.of().formatHex(s.getBytes(StandardCharsets.UTF_8));
    }
    private static void fields(StringBuilder out, Object... pairs) {
        for (int i = 0; i < pairs.length; i += 2) {
            Object v = pairs[i + 1];
            out.append('\t').append(pairs[i]).append('=').append(v instanceof Boolean b ? (b ? 1 : 0) : v);
        }
    }
    /** The load of a one-shot launcher has no place of its own, and a platoon is one place with its field guns. */
    private static int place(Entity e, Mounted<?> m) {
        return e instanceof ConvInfantry ? 0 : Math.max(0, m.getLocation());
    }
    private static void state(StringBuilder out, Mounted<?> m) {
        fields(out, "hits", m.isHit() ? 1 : 0, "jam", m.isJammed(), "disabled", m.isMissing() || m.isBreached(),
              "dead", m.isDestroyed(), "pending", m.isHit() && !m.isDestroyed());
        out.append('\n');
    }
    static void append(StringBuilder out, Entity e, boolean enemy) {
        append(out, e, enemy, !enemy);
    }

    static void append(StringBuilder out, Entity e, boolean enemy, boolean ownLinks) {
        String kind = switch (e) {
            case VTOL v -> "vtol";
            case Tank t -> "ground";
            case BattleArmor ba -> "ba";
            case ConvInfantry p -> "infantry";
            default -> throw new IllegalArgumentException("unsupported sheet");
        };
        var crew = e.getCrew();
        int id = e.getId();
        var pos = e.getPosition();
        out.append("U1\t").append(id).append('\t').append(kind);
        fields(out, "owner", e.getOwnerId(), "team", enemy, "design", hex(e.getShortNameRaw()),
              "kg", Math.round(e.getWeight() * 1000), "gun", crew.getGunnery(), "pilot", crew.getPiloting(),
              "x", pos.getX(), "y", pos.getY(), "face", e.getFacing(), "elev", e.getElevation(),
              "height", e.height(), "base", e.getOriginalWalkMP(), "mp", e.getWalkMP(), "jump", e.getJumpMP(),
              "travel", e.moved.name(), "spent", e.mpUsed, "delta", Math.max(0, e.delta_distance), "moved", e.isDone());
        if (e instanceof Tank t) {
            if (t.isSupportVehicle() || t.isSuperHeavy() && !GroundVehicles.ground(t) || t instanceof megamek.common.equipment.GunEmplacement) throw new IllegalArgumentException("extended vehicle");
            if (!(t instanceof VTOL)) fields(out, "drive", t.getMovementMode().name());
            fields(out, "turrets", t.getTurretCount(), "loss", t.getMotiveDamage(), "penalty", t.getMotivePenalty(),
                  "minor", t.hasMinorMovementDamage(), "moderate", t.hasModerateMovementDamage(),
                  "heavy", t.hasHeavyMovementDamage(), "stopping", t.isMovementHitPending(), "stopped", t.isMovementHit(),
                  "hits", crew.getHits(), "stun", t.getStunnedTurns(), "driver", t.isDriverHit(),
                  "commander", t.isCommanderHit(), "casualties", Math.max(0, crew.getSize() - crew.getCurrentSize()),
                  "killed", crew.isDead(), "engine", t.isEngineHit(), "sensors", t.getSensorHits(), "hull", t.isHullDown());
            if (t instanceof VTOL) {
                fields(out, "air", t.isAirborneVTOLorWIGE());
                if (GroundVehicles.enabled() && t.hasCrashedThisTurn()) fields(out, "crashed1", true);
            }
        } else if (e instanceof BattleArmor ba) {
            if (ba.getImprovedMagneticPulseDisabledTroopers() > 0) throw new IllegalArgumentException("disabled suits");
            fields(out, "suits", ba.locations() - 1, "strength", ba.getShootingStrength(),
                  "anti", ba.canMakeAntiMekAttacks(), "movement", hex(ba.getMovementMode().name()));
        } else if (e instanceof ConvInfantry p) {
            var ratio = BigDecimal.valueOf(p.calcDamageDivisor()).stripTrailingZeros();
            int scale = Math.max(0, ratio.scale());
            fields(out, "initial", p.getOInternal(0), "men", p.getInternal(0), "strength", p.getShootingStrength(),
                  "armor", hex(p.getArmorDesc()), "num", ratio.movePointRight(scale).intValueExact(),
                  "den", BigDecimal.TEN.pow(scale).intValueExact(), "mech", p.isMechanized(),
                  "dug", p.getDugIn(), "cover", p.isTakingCover());
        }
        fields(out, "weapons", e.getWeaponList().size(), "bins", e.getAmmo().size());
        out.append('\n');
        if (!(e instanceof ConvInfantry)) for (int i = e instanceof BattleArmor ? 1 : 0; i < e.locations(); i++) {
            out.append("L1\t").append(id).append('\t').append(i);
            fields(out, "oa", Math.max(0, e.getOArmor(i)), "a", Math.max(0, e.getArmor(i)),
                  "type", Math.max(0, e.getArmorType(i)), "oi", Math.max(0, e.getOInternal(i)),
                  "i", Math.max(0, e.getInternal(i)), "breach", e.getLocationStatus(i) == ILocationExposureStatus.BREACHED,
                  "fire", e instanceof Tank t && t.isLocationBurning(i), "dead", e.isLocationTrulyDestroyed(i),
                  "pending", e.isLocationDoomed(i), "stab", e instanceof Tank t && t.isStabiliserHit(i));
            if (e instanceof Tank t && (i == t.getLocTurret() || i == t.getLocTurret2())) {
                // The first isTurretJammed read consumes a partial-repair flag. Never modify the client game.
                boolean jam = t.getPartialRepairs().booleanOption("veh_locked_turret") || t.isTurretJammed(i);
                fields(out, "face", i == t.getLocTurret() ? t.getSecondaryFacing() : t.getDualTurretFacing(),
                      "lock", jam || t.isTurretLocked(i), "jam", jam);
            }
            if (e instanceof BattleArmor) fields(out, "disabled", 0);
            out.append('\n');
        }
        for (var w : e.getWeaponList()) {
            out.append("W1\t").append(id).append('\t').append(e.getEquipmentNum(w));
            var bin = w.getLinkedAmmo();
            // Integral ammunition is part of the design. A selectable feed is a seat's private choice.
            if (!ownLinks && bin != null && bin.getLocation() != Entity.LOC_NONE) bin = null;
            int mask = 0;
            if (e instanceof BattleArmor ba) for (int i = 1; i < ba.locations(); i++) {
                if ((w.getLocation() == 0 || w.getLocation() == i) && !w.isMissingForTrooper(i)) mask |= 1 << (i - 1);
            }
            fields(out, "loc", place(e, w), "design", hex(w.getType().getInternalName()), "mode", hex(w.curMode().getName()),
                  "mount", w.getBaMountLoc() < 0 ? "-" : w.getBaMountLoc(), "mask", mask,
                  "bin", bin == null ? "-" : e.getEquipmentNum(bin), "spent", w.isFired(), "fired", w.isUsedThisRound());
            state(out, w);
        }
        for (var bin : e.getAmmo()) {
            out.append("B1\t").append(id).append('\t').append(e.getEquipmentNum(bin));
            if (GroundVehicles.enabled() && e instanceof Tank && bin.getLocation() == Entity.LOC_NONE) {
                fields(out, "loc", Entity.LOC_NONE, "builtin", true);
            } else {
                fields(out, "loc", place(e, bin));
            }
            fields(out, "design", hex(bin.getType().getInternalName()), "rounds", bin.getBaseShotsLeft());
            state(out, bin);
        }
        if (e.getSwarmTargetId() != Entity.NONE) {
            out.append("A1\t").append(id).append('\t').append(e.getSwarmTargetId());
            // Zero and empty mean the client joined after attachment or its start is unknown.
            fields(out, "kind", "swarm", "round", 0, "phase", "");
            out.append('\n');
        }
    }
}

