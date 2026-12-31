package megamek.client.bot.princess;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Vector;
import megamek.common.Player;
import megamek.common.enums.MoveStepType;
import megamek.common.equipment.MiscMounted;
import megamek.common.equipment.MiscType;
import megamek.common.moves.MovePath;
import megamek.common.units.Entity;
import megamek.common.board.Board;
import megamek.common.board.Coords;
import megamek.common.equipment.Minefield;
import megamek.common.game.Game;
import megamek.common.units.Terrains;

/** Core pp.156–157. The lobby grants a number of selections, with the same
 * choice of density at placement as the human client. No BSP purchases here.
 * Use only terrain and public deployment zones, never another player's fields. */
final class ConventionalMines {
    private ConventionalMines() {}

    static boolean supported(Game game, Player player) {
        if (!X6.mines(game) || player.getNbrMFConventional() <= 0) return false;
        for (int t = 0; t < Minefield.TYPE_SIZE; t++) {
            if (t != Minefield.TYPE_CONVENTIONAL && player.getMinefieldCount(t) != 0) return false;
        }
        return true;
    }

    // A dispenser costs the firing turn (ComputeToHitIsImpossible). Compare
    // the value of a light field at the chosen destination with holding it
    // for later and retaining short-range fire. Do not change the route.
    static MovePath dispense(Game game, Entity actor, MovePath move) {
        if (!X6.mines(game) || move == null || !actor.canLayMine() || move.getFinalProne()
              || move.contains(MoveStepType.LAY_MINE) || move.contains(MoveStepType.CHARGE)
              || move.contains(MoveStepType.DFA)) return move;
        Coords at = move.getFinalCoords();
        if (at == null || !game.getBoard(actor).contains(at) || game.getBoard(actor).getHex(at).depth() > 0) return move;
        for (MiscMounted bin : actor.getMisc()) {
            if (!bin.getType().hasFlag(MiscType.F_VEHICLE_MINE_DISPENSER) || bin.isInoperable()
                  || bin.getUsableShotsLeft() == 0 || bin.getMineType() != MiscMounted.MINE_CONVENTIONAL) continue;
            if (!worthLaying(game, actor, at)) return move;
            MovePath offered = move.clone();
            offered.addStep(MoveStepType.LAY_MINE, bin.getEquipmentNum());
            if (offered.isMoveLegal() && offered.getLastStep().getType() == MoveStepType.LAY_MINE
                  && offered.getMpUsed() == move.getMpUsed() && at.equals(offered.getFinalCoords())) return offered;
        }
        return move;
    }

    static boolean worthLaying(Game game, Entity actor, Coords at) {
        if (actor.getOwner().getMinefields().stream().anyMatch(f -> at.equals(f.getCoords()))) return false;
        double pressure = 0;
        int nearest = Integer.MAX_VALUE;
        for (Entity other : game.getEntitiesVector()) {
            if (other == actor || !other.isDeployed() || other.isDestroyed() || other.isHidden()
                  || other.getPosition() == null || !game.onTheSameBoard(actor, other)) continue;
            int distance = other.getPosition().distance(at);
            boolean enemy = actor.isEnemyOf(other);
            if (enemy) nearest = Math.min(nearest, distance);
            if (distance == 0 || distance > 3 || other.isImmobile() || !(other instanceof megamek.common.units.Mek)) continue;
            double approach = other.getPosition().direction(at) == other.getFacing() ? 0.55 : 0.16;
            pressure += (enemy ? approach : -approach) / distance;
        }
        double lostFire = 0;
        for (var gun : actor.getWeaponList()) {
            if (BotWire.ready(gun) && gun.getType().getLongRange() >= nearest)
                lostFire += Math.max(1, gun.getType().getDamage()) * 0.32;
        }
        return pressure * 10 * 10 / 36 > 0.35 + lostFire;
    }

    // A nearby heavy unit can set off a vibrabomb before reaching
    // it. Prefer a setting that catches enemy occupants and spares friends.
    static int sensitivity(Game game, Entity actor, Coords at) {
        double best = -Double.MAX_VALUE;
        int chosen = 20;
        for (int tons = 20; tons <= 100; tons += 10) {
            double score = 0;
            for (var unit : game.getEntitiesVector()) {
                if (!(unit instanceof megamek.common.units.Mek) || !unit.isDeployed() || unit.isDestroyed()
                      || unit.isHidden() || unit.getPosition() == null || !game.onTheSameBoard(actor, unit)) continue;
                int distance = at.distance(unit.getPosition()), mass = (int) unit.getWeight();
                if (mass <= tons - 10 || distance > 6) continue;
                double value = 1.0 / (1 + distance);
                if (distance > 0 && (mass - tons) / 10 >= distance) value *= 0.1;
                score += actor.isEnemyOf(unit) ? value : -value;
            }
            if (score > best) { chosen = tons; best = score; }
        }
        return chosen;
    }

    private record Site(Coords at, double traffic) {}

    static Vector<Minefield> choose(Game game, Player player) {
        Board board = game.getBoard();
        var planner = new MinefieldDeploymentPlanner(player, game);
        var terrain = planner.buildCoalescedMinefieldScores(Minefield.TYPE_CONVENTIONAL, board);
        return choose(board, player, game.getPlayersList(), terrain);
    }

    static Vector<Minefield> choose(Board board, Player player, List<Player> players, Map<Coords, Double> terrain) {
        var result = new Vector<Minefield>();
        var used = new HashMap<Coords, Integer>();
        for (var field : player.getMinefields()) {
            if (field.getPlayerId() == player.getId() && field.getType() == Minefield.TYPE_CONVENTIONAL)
                used.merge(field.getCoords(), field.getDensity(), Integer::sum);
        }
        var sites = new ArrayList<Site>();
        var centre = new Coords(board.getWidth() / 2, board.getHeight() / 2);
        int capacity = 0;
        for (int y = 0; y < board.getHeight(); y++) for (int x = 0; x < board.getWidth(); x++) {
            var at = new Coords(x, y);
            var hex = board.getHex(at);
            if (hex == null || hex.containsTerrain(Terrains.WATER)) continue;
            double quality = terrain.getOrDefault(at, 0.);
            if (!Double.isFinite(quality)) quality = 0;
            // Estimate enemy traffic minus friendly exposure. In unrestricted
            // deployment the two zones cancel, leaving terrain and centrality.
            double traffic = 1. + Math.tanh(quality / 4) + 1. / (1 + centre.distance(at));
            boolean friendly = false, enemy = false;
            for (var side : players) {
                if (board.isLegalDeployment(at, side)) {
                    if (side.isEnemyOf(player)) enemy = true;
                    else friendly = true;
                }
            }
            if (enemy != friendly) traffic += enemy ? 2. : -2.;
            if (hex.containsTerrain(Terrains.IMPASSABLE)) traffic = -1.;
            sites.add(new Site(at, traffic));
            capacity += Math.max(0, 30 - used.getOrDefault(at, 0)) / 10;
        }
        int count = Math.min(capacity, player.getNbrMFConventional());
        while (count > 0) {
            double best = Double.NEGATIVE_INFINITY;
            Coords selected = null;
            int strength = 0;
            for (var site : sites) {
                int here = used.getOrDefault(site.at(), 0);
                for (int density = 10; density + here <= 30 && density / 10 <= capacity - count + 1; density += 10) {
                    int successes = density == 10 ? 10 : density == 20 ? 15 : 21;
                    double score = site.traffic() * density * successes / 36. - here / 2.;
                    if (score > best) {
                        best = score;
                        selected = site.at();
                        strength = density;
                    }
                }
            }
            if (selected == null) throw new IllegalStateException("no legal mine selection");
            result.add(Minefield.createMinefield(selected, player.getId(), Minefield.TYPE_CONVENTIONAL, strength));
            used.merge(selected, strength, Integer::sum);
            capacity -= strength / 10;
            count--;
        }
        return result;
    }
}
