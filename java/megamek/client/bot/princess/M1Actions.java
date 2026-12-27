package megamek.client.bot.princess;

import java.util.*;
import megamek.common.HexTarget;
import megamek.common.actions.*;
import megamek.common.board.Coords;
import megamek.common.compute.ComputeArc;
import megamek.common.equipment.EquipmentTypeLookup;
import megamek.common.equipment.WeaponMounted;
import megamek.common.equipment.WeaponType;
import megamek.common.game.Game;
import megamek.common.units.*;

/** Extra firing actions, such as shots at a hex. */
final class M1Actions {
    private static void check(boolean ok, String message) {
        if (!ok) throw new IllegalArgumentException(message);
    }

    static String source(Game g, Entity a) {
        var h = g.getHex(a.getBoardLocation());
        check(h != null, "no hex");
        // The server takes a limb first.
        if (h.terrainLevel(Terrains.ARMS) > 0 || h.terrainLevel(Terrains.LEGS) > 0) return "LIMB";
        var rules = Game.rulesManager.getRulesPhysical();
        if (rules.isGirderClubFoundInRubbleWithoutRoll()
              && h.terrainLevel(Terrains.RUBBLE) >= rules.getClubFindInRubble()) return "GIRDER";
        check(h.terrainLevel(Terrains.WOODS) > 0 || h.terrainLevel(Terrains.JUNGLE) > 0, "no tree");
        return "TREE";
    }

    static FindClubAction find(Game game, Entity actor, String requested) {
        check(!actor.isSpotting(), "a unit cannot both spot and pick up a club");
        check(FindClubAction.canMekFindClub(game, actor.getId()) && requested.equals(source(game, actor)),
              "unavailable club");
        return new FindClubAction(actor.getId());
    }

    static void held(StringBuilder rows, Entity actor) {
        for (var club : actor.getClubs()) {
            String name = club.getType().getInternalName();
            String kind = EquipmentTypeLookup.TREE_CLUB.equals(name) ? "TREE"
                  : EquipmentTypeLookup.GIRDER_CLUB.equals(name) || EquipmentTypeLookup.LIMB_CLUB.equals(name) ? "CLUB" : null;
            if (kind != null) rows.append("HELD\t").append(actor.getId()).append('\t').append(kind).append('\n');
        }
    }

    static boolean secondary(Entity a, HexTarget target, int twist, boolean unitShots) {
        return unitShots;
    }

    static WeaponAttackAction hexShot(Game g, Entity actor, String value, int twist, boolean unitShots, Set<Integer> used) {
        String[] v = value.split(":", -1);
        check(v.length == 5 && (v[3].equals("0") || v[3].equals("1")) && Integer.parseInt(v[4]) == twist
              && Math.abs(twist) <= 1, "XHEX fields");
        int eq = Integer.parseInt(v[0]);
        var pos = new Coords(Integer.parseInt(v[1]), Integer.parseInt(v[2]));
        var board = g.getBoard(actor);
        check(board.contains(pos) && !pos.equals(actor.getPosition()), "XHEX target");
        var h = board.getHex(pos);
        check((h.containsTerrain(Terrains.WOODS) || h.containsTerrain(Terrains.JUNGLE))
              && !h.containsTerrain(Terrains.FIRE) && !h.containsTerrain(Terrains.BUILDING)
              && !h.containsTerrain(Terrains.ICE) && h.terrainLevel(Terrains.WATER) <= 0, "XHEX terrain");
        check(eq >= 0 && eq < actor.getEquipment().size() && actor.getEquipment(eq) instanceof WeaponMounted w
              && w.getType().hasFlag(WeaponType.F_FLAMER) && BotWire.ready(w) && !used.contains(eq), "XHEX weapon");
        var weather = g.getPlanetaryConditions().getWeather();
        check(!h.containsTerrain(Terrains.BLACK_ICE) && !h.containsTerrain(Terrains.MUD)
              && !h.containsTerrain(Terrains.SNOW) && !h.containsTerrain(Terrains.SWAMP)
              && !weather.isLightRain() && !weather.isModerateRain() && !weather.isHeavyRainOrDownpour()
              && !weather.isGustingRain() && !weather.isLightningStorm(), "unsupported ignition conditions");
        var target = new HexTarget(pos, actor.getBoardId(), Targetable.TYPE_HEX_IGNITE);
        check(secondary(actor, target, twist, unitShots) == v[3].equals("1"), "XHEX secondary");
        used.add(eq);
        return new WeaponAttackAction(actor.getId(), Targetable.TYPE_HEX_IGNITE, target.getId(), eq);
    }

    // For units already in the accepted action list.
    static String extras(Game g, Entity a, int twist, boolean unitShots) {
        var rows = new StringBuilder();
        for (var action : Collections.list(g.getActions())) {
            if (action.getEntityId() != a.getId()) continue;
            if (action instanceof FindClubAction) {
                check(!unitShots && !a.isSpotting(), "conflicting club order");
                rows.append("XFIND\t").append(a.getId()).append('\t').append(source(g, a)).append('\n');
            } else if (Wire6.atHex(action)) {
                rows.append(Wire6.hexRow(g, a, action, twist));
            } else if (action instanceof WeaponAttackAction w && w.getTargetType() == Targetable.TYPE_HEX_IGNITE) {
                var target = (HexTarget) w.getTarget(g);
                var mount = a.getEquipment(w.getWeaponId());
                check(mount instanceof WeaponMounted && mount.getType().hasFlag(WeaponType.F_FLAMER), "unsupported hex attack");
                int loc = BotWire.loc(mount.getLocation()), slot = BotWire.slot(a, mount);
                check(loc >= 0 && slot >= 0 && target != null, "XHEX mapping");
                var mod = megamek.common.compute.Compute.getSecondaryTargetMod(g, a, target);
                boolean secondary = mod != null && mod.getValue() > 0;
                // Beside shots at a unit the hex is primary if only the hex is in the forward arc (Core p.64)
                check(!secondary || unitShots, "unsupported accepted hex order");
                rows.append("XHEX\t").append(a.getId()).append('\t').append(loc).append(':').append(slot)
                    .append('\t').append(target.getPosition().getX()).append('\t').append(target.getPosition().getY())
                    .append('\t').append(secondary ? 1 : 0).append('\t').append(twist).append('\n');
            }
        }
        return rows.toString();
    }
}
