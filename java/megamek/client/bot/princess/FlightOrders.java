package megamek.client.bot.princess;

import java.util.*;
import megamek.common.LosEffects;
import megamek.common.board.Coords;
import megamek.common.enums.MoveStepType;
import megamek.common.game.Game;
import megamek.common.actions.WeaponAttackAction;
import megamek.common.compute.Compute;
import megamek.common.equipment.WeaponMounted;
import megamek.common.equipment.WeaponType;
import megamek.common.moves.MovePath;
import megamek.common.units.Entity;
import megamek.common.units.Mek;
import megamek.common.units.Terrains;
import megamek.common.units.VTOL;
import static megamek.common.enums.MoveStepType.*;

/** Full-sheet ground-map VTOL paths. No mutation of the actor for LOS forecasts. */
final class FlightOrders {
    private FlightOrders() {}
    // TAG acts in its own phase, and defensive AMS is resolved by the server.
    static boolean auxiliary(WeaponMounted w) {
        return w.getEntity() instanceof VTOL &&
            (w.getType().hasFlag(WeaponType.F_TAG) || w.getType().hasFlag(WeaponType.F_AMS));
    }
    static int range(WeaponMounted w) {
        return w.getEntity() instanceof VTOL ? w.getType().getRanges(w)[3] : w.getType().getLongRange();
    }
    static int launcherPower(WeaponMounted w) {
        if (!(w.getEntity() instanceof VTOL)) return 0;
        // Linked ammunition determines the band. Approximate cluster yield
        // only for the move forecast. Actual volleys use Compute.
        return switch (w.getType().getAmmoType()) {
            case ROCKET_LAUNCHER, EXLRM -> Math.round(w.getType().getRackSize()*.65f);
            case TBOLT_5, TBOLT_10, TBOLT_15, TBOLT_20 -> w.getType().getRackSize();
            case PLASMA -> 10;
            case ATM -> Math.round(w.getType().getRackSize() * (range(w)>15 ? .65f : range(w)<=9 ? 1.95f : 1.3f));
            case MML -> Math.round(w.getType().getRackSize() * (range(w)>9 ? .65f : 1.3f));
            default -> 0;
        };
    }
    static int damage(Game g, WeaponAttackAction shot, WeaponMounted w, Entity target) {
        int power=Math.round(100*Compute.getExpectedDamage(g,shot,true));
        if (!(w.getEntity() instanceof VTOL)) return power;
        // Compute sometimes returns a damage sentinel for a special weapon.
        // PlasmaCannonHandler rolls 3d6 against units without heat. For a
        // heat tracker estimate the marginal value of heat above its sinks.
        if ("CLPlasmaCannon".equals(w.getType().getInternalName())) {
            if (!target.tracksHeat()) return 1050;
            int heat=target.getHeat();
            for (var gun:target.getWeaponList()) if (!gun.isDestroyed() && !gun.isMissing())
                heat+=Math.max(0,gun.getType().getHeat());
            return 100*Math.clamp(heat+7-target.getHeatCapacity(),0,7);
        }
        return power>0 ? power : 100*launcherPower(w);
    }
    // Use a public mount's nominal bands for threats. Linked ammunition
    // belongs to the acting seat and must not reveal a future enemy choice.
    static String bands(WeaponMounted w, boolean own) {
        var type=w.getType();
        int[] ranges=own ? type.getRanges(w) : type.getRanges(w,null);
        int damage=own ? GroundVehicles.power(w) : type.getDamage();
        if (!own && damage<=0) damage=switch(type.getAmmoType()) {
            case SRM, SRM_STREAK, ATM -> Math.round(type.getRackSize()*1.3f);
            case LRM, LRM_STREAK, EXLRM, MML, ROCKET_LAUNCHER -> Math.round(type.getRackSize()*.65f);
            case TBOLT_5, TBOLT_10, TBOLT_15, TBOLT_20 -> type.getRackSize();
            default -> 0;
        };
        if (damage<=0 || ranges[3]<=0) return "";
        return Math.max(0,ranges[0])+":"+ranges[1]+":"+ranges[2]+":"+ranges[3]+":"+damage;
    }

    static void threat(StringBuilder b, Game game, Entity e) {
        var guns=new StringJoiner(",").setEmptyValue("-");
        for (var w:e.getWeaponList()) {
            if (w.isDestroyed() || w.isMissing() || w.isBreached() || w.isJammed()
                    || w.getType().hasFlag(WeaponType.F_AMS) || w.getType().hasFlag(WeaponType.F_TAG)) continue;
            String profile=bands(w,false);
            if (!profile.isEmpty()) guns.add(profile);
        }
        b.append("AIR1\t").append(e.getId()).append('\t').append(e.isDone() || e.isImmobile()?0:e.getRunMP())
            .append('\t').append(Math.clamp(Compute.getAttackerMovementModifier(game,e.getId()).getValue(),0,6))
            .append('\t').append(game.getBoard().getHex(e.getPosition()).getLevel()+e.relHeight())
            .append('\t').append(guns).append('\n');
    }

    private record Point(Coords at, int elevation) {}
    private record End(Point point, int facing, boolean reverse) {}

    // Cache per point, independent of bearing. Return fire uses this same
    // approximation. Actual declarations always use WeaponAttackAction.toHit.
    private static String sight(Game g, VTOL t, Point point, List<Entity> enemies) {
        var values = new StringJoiner(",");
        for (var e : enemies) {
            var info = LosEffects.prepLosAttackInfo(g, t, e, point.at(), e.getPosition(), 0, false, e instanceof Mek);
            info.attackerId = t.getId();
            info.targetId = e.getId();
            info.attackHeight = t.height();
            info.targetHeight = e.height();
            info.attackAbsHeight = g.getBoard().getHex(point.at()).getLevel() + point.elevation() + t.height();
            info.targetAbsHeight = g.getBoard().getHex(e.getPosition()).getLevel() + e.relHeight();
            info.attOnLand = true;
            info.targetOnLand = e.getElevation() >= 0;
            info.targetUnderWater = e.relHeight() < 0;
            var los = LosEffects.calculateLos(g, info);
            values.add("" + (los.canSee() ? Math.clamp(los.losModifiers(g).getValue(), 0, 99) : 99));
        }
        return values.toString();
    }

    private static MovePath extend(Game g, MovePath p, MoveStepType type) {
        int turn = switch (type) {
            case FORWARDS -> 0;
            case BACKWARDS -> 3;
            case LATERAL_LEFT -> 5;
            case LATERAL_RIGHT -> 1;
            case LATERAL_LEFT_BACKWARDS -> 2;
            case LATERAL_RIGHT_BACKWARDS -> 4;
            default -> -1;
        };
        if (turn >= 0 && !g.getBoard().contains(p.getFinalCoords().translated((p.getFinalFacing()+turn)%6)))
            return null;
        var q = p.clone().addStep(type);
        if (q.length() != p.length()+1 || !q.isMoveLegal()) return null;
        var h = g.getBoard().getHex(q.getFinalCoords());
        // Bridge clearance and roof contact need the urban surface adapter.
        if (h.containsTerrain(Terrains.BRIDGE_ELEV) ||
                h.containsTerrain(Terrains.BLDG_ELEV) && q.getFinalElevation() <= h.terrainLevel(Terrains.BLDG_ELEV))
            return null;
        return q;
    }

    static void paths(Game g, VTOL t, List<Entity> enemies, List<GroundVehicles.Order> out) {
        var queue = new ArrayDeque<MovePath>();
        var seen = new HashSet<End>();
        var sight = new HashMap<Point,String>();
        var start = new MovePath(g,t);
        queue.add(start);
        boolean mobile = !t.isImmobile() && t.getWalkMP()>0 && !t.hasCrashedThisTurn();
        int limit = Math.min(48, t.getRunMP());
        // Seed straight passes at speed before the local search fills the budget.
        // Include runs with a final turn so a forward gun can bear after passing.
        if (mobile) for (int rise : new int[]{0,1,-1,2,3}) {
            var base = start;
            for (int i=0; i<Math.abs(rise) && base!=null; i++)
                base = extend(g,base,rise>0 ? UP : DOWN);
            if (base==null) continue;
            for (int turn : new int[]{0,1,-1,2,-2,3}) {
                var p = base;
                for (int i=0; i<Math.abs(turn) && p!=null; i++)
                    p = extend(g,p,turn>0 ? TURN_RIGHT : TURN_LEFT);
                while (p!=null && p.length()<limit) {
                    p = extend(g,p,FORWARDS);
                    if (p!=null) queue.add(p);
                }
            }
        }
        for (int count=0; !queue.isEmpty() && seen.size()<1200 && count<12000; count++) {
            var p=queue.remove();
            var point=new Point(p.getFinalCoords(),p.getFinalElevation());
            var end=new End(point,p.getFinalFacing(),p.contains(BACKWARDS));
            if (!seen.add(end)) continue;
            var steps=new StringJoiner(",").setEmptyValue("-");
            for (var step:p.getStepVector()) {
                String code=switch(step.getType()) {
                    case FORWARDS -> "F"; case BACKWARDS -> "B";
                    case TURN_LEFT -> "L"; case TURN_RIGHT -> "R";
                    case UP -> "U"; case DOWN -> "D";
                    case LATERAL_LEFT -> "A"; case LATERAL_RIGHT -> "X";
                    case LATERAL_LEFT_BACKWARDS -> "Z"; case LATERAL_RIGHT_BACKWARDS -> "Y";
                    default -> throw new IllegalStateException("unexpected flight step");
                };
                steps.add(code+":"+step.getElevation()+":"+g.getBoard().getHex(step.getPosition()).getLevel());
            }
            int speed=switch(p.getLastStepMovementType()) {
                case MOVE_VTOL_RUN, MOVE_RUN -> 2;
                default -> p.length()==0 ? 0 : 1;
            };
            String row=String.join("\t","V1",""+t.getId(),""+point.at().getX(),""+point.at().getY(),
                ""+end.facing(),""+p.getMpUsed(),""+p.getHexesMoved(),""+speed,
                ""+g.getBoard().getHex(t.getPosition()).getLevel(),steps.toString(),
                sight.computeIfAbsent(point,k->sight(g,t,k,enemies)));
            out.add(new GroundVehicles.Order(t,p,List.of(),-1,row));
            if (!mobile || p.length()>=limit) continue;
            for (var type : List.of(FORWARDS,TURN_LEFT,TURN_RIGHT,UP,DOWN,BACKWARDS,
                    LATERAL_LEFT,LATERAL_RIGHT,LATERAL_LEFT_BACKWARDS,LATERAL_RIGHT_BACKWARDS)) {
                if (type.name().startsWith("LATERAL") && !p.canShift()) continue;
                var q=extend(g,p,type);
                if (q!=null) queue.add(q);
            }
        }
    }
}
