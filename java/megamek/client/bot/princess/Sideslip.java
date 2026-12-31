package megamek.client.bot.princess;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import megamek.common.ToHitData;
import java.util.List;
import java.util.Map;
import megamek.common.Hex;
import megamek.common.actions.ChargeAttackAction;
import megamek.common.board.Coords;
import megamek.common.compute.Compute;
import megamek.common.enums.BuildingType;
import megamek.common.game.Game;
import megamek.common.moves.MovePath;
import megamek.common.moves.MoveStep;
import megamek.common.options.OptionsConstants;
import megamek.common.rolls.TargetRoll;
import megamek.common.units.*;

/**
 * Public, per-menu sideslip forecast. CoreRulesMovement disables ordinary skids,
 * including ice and paved turns. MovePathHandler still checks hovercraft and
 * VTOLs separately (TW pp.67-68). Never roll dice or move a real unit here.
 */
final class Sideslip {
    private final Game game;
    private final Map<Check, String> cache = new HashMap<>();
    private record Check(int id, Coords start, Coords attempted, int height, int direction, int entered,
                         EntityMovementType mode, int tn, boolean lateral, boolean pavement, int stepFacing) {}
    Sideslip(Game g) { game = g; }

    static void append(StringBuilder b, Game g, List<GroundVehicles.Order> orders) {
        var forecast = KitCapabilities.sideslip() && g.getPhase().isMovement()
              ? new Sideslip(g) : null;
        for (var order : orders) {
            b.append(order.row());
            if (forecast != null && order.path() != null && order.actor() instanceof Tank tank) {
                b.append(forecast.fields(tank, order.path()));
            }
            b.append('\n');
        }
    }

    String fields(Tank tank, MovePath path) {
        if (!(tank instanceof VTOL) && tank.getMovementMode() != EntityMovementMode.HOVER) return "";
        var at = tank.getPosition();
        if (at == null || path.length() == 0) return "";
        var mode = path.getLastStepMovementType();
        int facing = tank.getFacing(), height = tank.getElevation();
        MoveStep previous = null;
        var suffix = new StringBuilder();
        for (var step : path.getStepVector()) {
            var next = step.getPosition();
            if (!at.equals(next)) {
                boolean lateral = switch (step.getType()) {
                    case LATERAL_LEFT, LATERAL_RIGHT, LATERAL_LEFT_BACKWARDS, LATERAL_RIGHT_BACKWARDS -> true;
                    default -> false;
                };
                int distance = step.getDistance();
                // A turn on entry two can fail, but its displacement cap is zero.
                if (lateral || distance > 2 && facing != step.getFacing()) {
                    var check = tank.checkSideSlip(step.getMovementType(path.isEndStep(step)), game.getBoard(tank).getHex(at),
                          mode, previous, facing, step.getFacing(), at, next, distance, path.hasActiveMASC());
                    if (check.getValue() > 2) {
                        var key = new Check(tank.getId(), lateral ? next : at, next,
                              lateral ? step.getElevation() : height, lateral ? at.direction(next) : facing,
                              lateral ? distance : distance - 1, mode, check.getValue(), lateral,
                              previous != null && previous.isPavementStep(), contextFacing(previous, step));
                        MoveStep context = previous == null ? step : previous;
                        suffix.append(suffix.isEmpty() ? "\tS4=" : ";")
                              .append(cache.computeIfAbsent(key, k -> event(tank, k, context)));
                    }
                }
                facing = step.getFacing();
                at = next;
            }
            height = step.getElevation();
            previous = step;
        }
        return suffix.toString();
    }

    private static int contextFacing(MoveStep previous, MoveStep step) {
        return (previous == null ? step : previous).getFacing();
    }

    // Counts conditional on this roll failing. The worker weights them
    // by the probability that all earlier checks succeeded.
    private String event(Tank tank, Check check, MoveStep context) {
        int ways = 0;
        double lost = 0, immobile = 0;
        var groups = new LinkedHashMap<Strike, Double>();
        int previous = -1;
        End end = null;
        for (int roll = 2; roll <= 12 && roll < check.tn; roll++) {
            int n = 6 - Math.abs(7 - roll);
            int drift = check.lateral ? 1 : Math.min(check.tn - roll, check.entered - 1);
            if (drift != previous) {
                end = endpoint(tank, check.start, check.height, check.direction, drift, check.entered, context, check.mode, check.attempted);
                previous = drift;
            }
            ways += n;
            lost += n * end.lost;
            immobile += n * end.immobile;
            for (var hit : end.hits) groups.merge(hit.strike, n * hit.chance, Double::sum);
        }
        var row = new StringBuilder().append(ways).append(':').append(Math.round(lost * 1000000 / ways))
              .append(':').append(Math.round(immobile * 1000000 / ways)).append(":0");
        for (var pair : groups.entrySet()) {
            var hit = pair.getKey();
            long share = Math.round(pair.getValue() * 1000000 / ways);
            if (share == 0) continue;
            row.append('/').append(share).append(',').append(hit.side).append(',').append(hit.kind)
                  .append(',').append(hit.points).append(',').append(hit.before)
                  .append(',').append(hit.stopped).append(',').append(hit.flags);
        }
        return row.toString();
    }

    // Public actor state only. Damage groups stay together until after the
    // location and critical rolls. A building impact is one indivisible hit.
    static final int TERRAIN = 0, BUILDING = 1, COLLISION = 2, CRASH = 3, FALL = 4;
    record Strike(int side, int kind, int points, int before, long stopped, int flags) {}
    record Hit(Strike strike, double chance) {}
    record End(Coords at, String cause, double lost, double immobile, List<Hit> hits) {
        double damage() {
            return hits.stream().mapToDouble(h -> h.chance * (h.strike.points + h.strike.before)).sum();
        }
    }

    private static int face(int side) {
        return switch (side) {
            case ToHitData.SIDE_RIGHT -> 2;
            case ToHitData.SIDE_LEFT -> 3;
            case ToHitData.SIDE_REAR -> 4;
            default -> 1;
        };
    }

    // Same relative bearing as TWGameManager.getTable. The step before
    // the failed entry, not the unit's planned final facing, sets this side.
    static int crashFace(MoveStep step, int direction) {
        return switch (Math.floorMod(step.getFacing() - direction, 6)) {
            case 1, 2 -> 3;
            case 3 -> 4;
            case 4, 5 -> 2;
            default -> 1;
        };
    }

    private void strike(List<Hit> hits, Tank t, double mass, int side, int kind, int points,
                        int before, double stopped, Hex site) {
        if (mass <= 0 || points + before <= 0) return;
        int flags = (t.hasEngine() && t.getEngine().isFusion() ? 1 : 0)
              | (t.hasWorkingMisc(megamek.common.equipment.MiscType.F_ARMORED_MOTIVE_SYSTEM) ? 2 : 0)
              | (game.getOptions().booleanOption(OptionsConstants.ADVANCED_COMBAT_TAC_OPS_VEHICLE_EFFECTIVE) ? 4 : 0)
              | (site.hasDepth1WaterOrDeeper() && !site.containsTerrain(Terrains.ICE) ? 8 : 0);
        hits.add(new Hit(new Strike(side, kind, points, before, Math.round(stopped * 1000000), flags), mass));
    }
    private static double hit(int tn) {
        if (tn == TargetRoll.CHECK_FALSE || tn > 12) return 0;
        int ways = 0;
        for (int r = Math.max(2, tn); r <= 12; r++) ways += 6 - Math.abs(7 - r);
        return ways / 36.;
    }

    // TWGameManager.processSkid consumes terrain MP, not just hex count.
    // A vehicle that evades, or a missed charge, leaves the route open.
    // Average over those branches without consulting any future move.
    End endpoint(Tank tank, Coords at, int z, int dir, int distance, int entered,
                 MoveStep step, EntityMovementType mode, Coords attempted) {
        var board = game.getBoard(tank);
        var start = at;
        // doSkillCheckWhileMoving installs the attempted position before
        // processSkid starts. A first-cell impact need not move it again.
        var placed = attempted;
        boolean air = tank instanceof VTOL;
        double reach = 1, sunk = 0, disabled = 0;
        var hits = new ArrayList<Hit>();
        int moved = 0;
        var from = board.getHex(at);
        while (distance > 0 && reach > 0) {
            Coords next = at.translated(dir);
            if (!board.contains(next)) {
                boolean gone = game.getOptions().booleanOption(OptionsConstants.BASE_PUSH_OFF_BOARD);
                return new End(placed, gone ? "edge" : "boundary", sunk + (gone ? reach : 0), disabled, hits);
            }
            Hex hex = board.getHex(next);
            distance -= 1 + hex.movementCost(tank);
            int alt = z + from.getLevel(), floor = hex.floor();
            int roof = hex.containsTerrain(Terrains.BLDG_ELEV)
                  ? hex.getLevel() + hex.terrainLevel(Terrains.BLDG_ELEV) : Integer.MIN_VALUE;
            var building = roof == Integer.MIN_VALUE ? null : board.getBuildingAt(next);
            boolean wall = building != null && (building.getBuildingType() == BuildingType.WALL
                  || building.getBldgClass() == IBuilding.GUN_EMPLACEMENT);
            int level = floor;
            if (air) level = Math.max(floor, alt);
            else {
                if (building != null && alt >= floor) level = Math.min(alt, roof);
                if (hex.containsTerrain(Terrains.BRIDGE) &&
                      (hex.getTerrain(Terrains.BRIDGE).getExits() & (1 << ((dir + 3) % 6))) != 0) {
                    int deck = hex.getLevel() + hex.terrainLevel(Terrains.BRIDGE_ELEV);
                    if (deck <= alt) level = Math.clamp(level, deck, alt);
                }
                if (level <= hex.getLevel() && alt >= from.getLevel()
                      && hex.containsAnyTerrainOf(Terrains.WATER, Terrains.ICE)) level = hex.getLevel();
            }
            int elevation = level - hex.getLevel();
            boolean trees = air && hex.containsAnyTerrainOf(Terrains.WOODS, Terrains.JUNGLE)
                  && elevation <= hex.terrainLevel(Terrains.FOLIAGE_ELEV);
            var occupants = game.getEntitiesVector(next).stream().filter(e -> e != tank && !e.isHidden()
                  && e.getBoardId() == tank.getBoardId() && MixedUnits.live(e)).toList();
            if (air) {
                boolean obstacle = z > 0 && (roof >= alt || occupants.stream().anyMatch(e ->
                      (e instanceof Infantry || (e instanceof Dropship || e instanceof LargeSupportTank) && !e.isAirborne())
                            && hex.getLevel() + e.relHeight() + 1 >= alt));
                if (trees || wall || floor > alt || obstacle) {
                    // A building/large unit stops the aircraft before entry. Terrain
                    // impact leaves it in the collision hex for the landing check.
                    boolean before = obstacle && !trees && !wall && floor <= alt;
                    Hex site = before ? board.getHex(placed) : hex;
                    int points = (int) Math.ceil(tank.getWeight() * (entered + moved + 1) / 10.);
                    int charge = before && building != null ? ChargeAttackAction.getDamageTakenBy(tank, building, next) : 0;
                    boolean gone = !tank.canLandIn(site);
                    if (!gone) strike(hits, tank, reach, crashFace(step, dir), CRASH, points, charge, 0, site);
                    return new End(before ? placed : next, "crash", sunk + (gone ? reach : 0), disabled, hits);
                }
            } else if (wall || level > alt) {
                strike(hits, tank, reach, face(tank.sideTable(next, false, tank.getFacing(), placed)),
                      TERRAIN, (int) Math.ceil(tank.getWeight() / 20.), 0, 0, board.getHex(placed));
                return new End(placed, wall ? "wall" : "rise", sunk, disabled, hits);
            } else if (alt - level > tank.getMaxElevationChange() || alt > level && from.hasCliffTopTowards(hex)) {
                // Core p.115 rolls a side once per fall, not once per cluster.
                strike(hits, tank, reach, 0, FALL, (int) Math.round(tank.getWeight() / 10.) * (1 + alt - level),
                      0, 0, hex);
                return new End(next, "drop", sunk, disabled, hits);
            }
            for (var target : occupants) {
                if (!(target instanceof Mek || target instanceof Tank || target instanceof Aero)
                      || target.getElevation() > elevation + tank.getHeight()
                      || target.relHeight() + (air && z > 0 ? 1 : 0) < elevation) continue;
                double avoid = target.isDone() ? 0 : hit(target.getBasePilotingRoll().getValue());
                var attack = new ChargeAttackAction(tank, target);
                double stop = (1 - avoid) * hit(attack.toHit(game, target, placed, z, tank.moved, true, false).getValue());
                // A successful involuntary charge rolls for motive damage
                // before the collision is resolved, at the attacker's position.
                double drown = 0, motionLost = 0;
                if (!air && stop > 0) {
                    int side = tank.sideTable(next, false, tank.getFacing(), placed);
                    int mod = 3 + tank.getMotiveSideMod(side);
                    if (game.getOptions().booleanOption(OptionsConstants.ADVANCED_COMBAT_TAC_OPS_VEHICLE_EFFECTIVE))
                        mod = Math.max(0, mod - 1);
                    if (tank.hasWorkingMisc(megamek.common.equipment.MiscType.F_ARMORED_MOTIVE_SYSTEM)) mod -= 2;
                    double halted = hit((tank.getWalkMP() <= 1 ? 8 : 12) - mod);
                    var here = board.getHex(placed);
                    if (here.hasDepth1WaterOrDeeper() && !here.containsTerrain(Terrains.ICE)) {
                        drown = halted;
                        sunk += reach * stop * drown;
                    } else {
                        disabled += reach * stop * halted;
                        motionLost = halted;
                    }
                }
                strike(hits, tank, reach * stop * (1 - drown),
                      face(tank.sideTable(next, false, tank.getFacing(), placed)), COLLISION,
                      ChargeAttackAction.getDamageTakenBy(tank, target, false, entered), 0, motionLost, board.getHex(placed));
                // The hit branch stops on a surviving target. Secondary destruction
                // and displacement are left to the server.
                reach *= 1 - stop;
            }
            if (reach == 0) return new End(next, "collision", sunk, disabled, hits);
            if (building != null && level < roof) {
                strike(hits, tank, reach, face(tank.sideTable(next, false, tank.getFacing(), placed)),
                      BUILDING, ChargeAttackAction.getDamageTakenBy(tank, building, next), 0, 0, hex);
                int dealt = ChargeAttackAction.getBuildingChargeDamage(tank, ChargeAttackAction.getDamageFor(tank, false, entered));
                if (building.getCurrentCF(next) > dealt) return new End(next, "building", sunk, disabled, hits);
            }
            if ((tank.isLocationProhibited(start, tank.getBoardId(), elevation)
                  || tank.isLocationProhibited(next, tank.getBoardId(), elevation))
                  && !Compute.canMoveOnPavement(game, at, next, step)) {
                if (air && hex.hasDepth1WaterOrDeeper()) return new End(next, "water", sunk + reach, disabled, hits);
                strike(hits, tank, reach, 1, TERRAIN, (int) Math.ceil(tank.getWeight() / 5.), 0, 1, hex);
                return new End(next, "prohibited", sunk, disabled + reach, hits);
            }
            if (air && hex.hasDepth1WaterOrDeeper()) return new End(next, "water", sunk, disabled, hits);
            if (tank.checkBogDown(step, mode, hex, at, next, step.getElevation(), Compute.canMoveOnPavement(game, at, next, step)).getValue() != TargetRoll.CHECK_FALSE)
                return new End(next, "bog", sunk, disabled + reach, hits);
            placed = next;
            z = elevation;
            from = hex;
            at = next;
            moved++;
        }
        return new End(at, "slide", sunk, disabled, hits);
    }
}
