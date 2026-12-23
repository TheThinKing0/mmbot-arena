package megamek.client.bot.princess;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import java.util.TreeSet;

import megamek.common.Hex;
import megamek.common.Player;
import megamek.common.board.Board;
import megamek.common.board.Coords;
import megamek.common.compute.Compute;
import megamek.common.equipment.WeaponMounted;
import megamek.common.equipment.WeaponType;
import megamek.common.game.Game;
import megamek.common.units.BipedMek;
import megamek.common.units.Entity;
import megamek.common.units.Terrains;

/**
 * Places a unit on the legal dry hex nearest the map centre. With the zone "Any" that would be the middle of the map, so
 * there the force stands together near an edge: see {@link #anywhere}.
 */
final class NativeDeployment {
    record Placement(int actor, Coords hex, int board, int facing, int elevation) { }

    private NativeDeployment() { }

    static boolean legal(Game game, Entity unit, Coords site, int boardId) {
        if (!(unit instanceof BipedMek) || unit.isDeployed() || unit.isOffBoard() || unit.isAirborne()
                || unit.getBoardId() != boardId) {
            return false;
        }
        var board = game.getBoard(boardId);
        if (board == null || !board.contains(site)) {
            return false;
        }
        var hex = board.getHex(site);
        return hex != null && !hex.containsTerrain(Terrains.WATER)
                && board.isLegalDeployment(site, unit) && !unit.isLocationProhibited(site, boardId, 0)
                && Compute.stackingViolation(game, unit, 0, site, boardId, null, unit.climbMode(), false) == null;
    }

    /** A place for the unit, or null if Princess Fixed has to find one. */
    static Placement choose(Game game, Entity unit) {
        if (!(unit instanceof BipedMek)) {
            return null;
        }
        if (unit.getStartingPos() == Board.START_ANY) {
            return anywhere(game, unit);
        }
        int boardId = unit.getBoardId();
        var board = game.getBoard(boardId);
        if (board == null || board.getWidth() == 0 || board.getHeight() == 0) {
            return null;
        }
        var center = new Coords(board.getWidth() / 2, board.getHeight() / 2);
        Coords best = null;
        int distance = Integer.MAX_VALUE;
        for (int x = 0; x < board.getWidth(); x++) {
            for (int y = 0; y < board.getHeight(); y++) {
                var site = new Coords(x, y);
                int candidate = site.distance(center);
                if (candidate < distance && legal(game, unit, site, boardId)) {
                    best = site;
                    distance = candidate;
                }
            }
        }
        if (best == null) {
            return null;
        }
        int facing = best.equals(center) ? unit.getFacing() : best.direction(center);
        return new Placement(unit.getId(), best, boardId, facing, 0);
    }

    // ---- the zone "Any"

    /** How far from the map's edge the force may stand. On small maps a quarter of the shorter side. */
    private static final int DEEPEST = 6;
    /** The enemy's longest range beyond this (artillery) does not push the force further away. */
    private static final int FARTHEST_RANGE = 25;

    /** What stays the same for every hex a unit could stand on. */
    private record Plan(Board board, List<Coords> threats, int range, int homeEdge, List<Coords> friends, int forward) { }

    /**
     * A place anywhere on the map. The first unit picks the region and the others join it, one or two hexes apart.
     * Enemies on the map, or a zone they have to enter in, keep the force away: just outside their longest range, or on
     * the far side if the map is too small for that. If nothing is known, each side has its own edge, by team number.
     * Always near an edge of the map, slow and long-range units behind, and woods or a rise in front if there is one
     * close by. The same position gives the same answer.
     */
    private static Placement anywhere(Game game, Entity unit) {
        int boardId = unit.getBoardId();
        var board = game.getBoard(boardId);
        if (board == null || board.getWidth() == 0 || board.getHeight() == 0) {
            return null;
        }
        var sites = sites(game, unit, board);
        if (sites.isEmpty()) {
            return null;
        }
        var threats = new ArrayList<Coords>();
        int range = threats(game, unit, board, threats);
        var plan = new Plan(board, threats, range, homeEdge(game, unit, board), friends(game, unit), forward(unit));

        // The distance from the enemy that this map allows, without its corners, where a force would be penned in.
        var open = sites.stream().filter(site -> !corner(board, site)).toList();
        int reach = (open.isEmpty() ? sites : open).stream().mapToInt(site -> nearest(threats, site)).max().orElse(0);
        Coords best = null;
        double least = Double.MAX_VALUE;
        for (Coords site : sites) {
            double cost = cost(plan, site, reach);
            if (cost < least) {
                best = site;
                least = cost;
            }
        }
        var target = target(plan, best);
        int facing = best.equals(target) ? unit.getFacing() : best.direction(target);
        return new Placement(unit.getId(), best, boardId, facing, 0);
    }

    /** The legal hexes, without small parts of the map that the unit could not walk out of. */
    private static List<Coords> sites(Game game, Entity unit, Board board) {
        var legal = new ArrayList<Coords>();
        for (int x = 0; x < board.getWidth(); x++) {
            for (int y = 0; y < board.getHeight(); y++) {
                var site = new Coords(x, y);
                var hex = board.getHex(site);
                if (legal(game, unit, site, unit.getBoardId()) && !unit.isLocationDeadly(site, unit.getBoardId())
                        && !hex.containsAnyTerrainOf(Terrains.FIRE, Terrains.BUILDING, Terrains.BRIDGE)) {
                    legal.add(site);
                }
            }
        }
        var parts = new ArrayList<Set<Coords>>();
        for (Coords start : legal) {
            if (parts.stream().noneMatch(part -> part.contains(start))) {
                parts.add(walkable(unit, board, start));
            }
        }
        int largest = parts.stream().mapToInt(Set::size).max().orElse(0);
        parts.removeIf(part -> part.size() * 2 < largest);
        legal.removeIf(site -> parts.stream().noneMatch(part -> part.contains(site)));
        return legal;
    }

    private static Set<Coords> walkable(Entity unit, Board board, Coords start) {
        var part = new HashSet<Coords>(Set.of(start));
        var queue = new ArrayDeque<>(part);
        while (!queue.isEmpty()) {
            var from = queue.remove();
            for (int side = 0; side < 6; side++) {
                var to = from.translated(side);
                if (board.contains(to) && !part.contains(to) && passable(unit, board, from, to)) {
                    part.add(to);
                    queue.add(to);
                }
            }
        }
        return part;
    }

    private static boolean passable(Entity unit, Board board, Coords from, Coords to) {
        Hex here = board.getHex(from);
        Hex there = board.getHex(to);
        return !there.containsTerrain(Terrains.IMPASSABLE) && there.terrainLevel(Terrains.WATER) < 2
                && Math.abs(there.floor() - here.floor()) <= unit.getMaxElevationChange();
    }

    /** Adds the hexes the enemy stands on or enters from, as far as this player knows them; returns the longest range. */
    private static int threats(Game game, Entity unit, Board board, List<Coords> threats) {
        int range = 0;
        var zones = new HashSet<List<Integer>>();
        for (Entity enemy : game.getEntitiesVector()) {
            if (enemy.getOwner() == null || !enemy.isEnemyOf(unit) || enemy.isDestroyed() || enemy.isDoomed()
                    || enemy.isOffBoard() || enemy.isHidden() || enemy.getBoardId() != unit.getBoardId()) {
                continue;
            }
            if (enemy.isDeployed()) {
                if (enemy.getPosition() == null) {
                    continue;
                }
                threats.add(enemy.getPosition());
            } else {
                int zone = enemy.getStartingPos();
                var part = List.of(enemy.getStartingAnyNWx(), enemy.getStartingAnyNWy(), enemy.getStartingAnySEx(),
                      enemy.getStartingAnySEy());
                if (zone == Board.START_EDGE || zone == Board.START_NONE || (zone == Board.START_ANY
                        && part.stream().allMatch(side -> side == Entity.STARTING_ANY_NONE))) {
                    continue;  // it could come from any side
                }
                var key = new ArrayList<>(part);
                key.addAll(List.of(zone, enemy.getStartingWidth(), enemy.getStartingOffset()));
                if (zones.add(key)) {
                    for (int x = 0; x < board.getWidth(); x++) {
                        for (int y = 0; y < board.getHeight(); y++) {
                            var entry = new Coords(x, y);
                            if (board.isLegalDeployment(entry, zone, enemy.getStartingWidth(), enemy.getStartingOffset(),
                                    part.get(0), part.get(1), part.get(2), part.get(3))) {
                                threats.add(entry);
                            }
                        }
                    }
                }
            }
            for (WeaponMounted weapon : enemy.getWeaponList()) {
                if (!weapon.isDestroyed()) {
                    range = Math.max(range, weapon.getType().getLongRange());
                }
            }
        }
        return Math.min(range, FARTHEST_RANGE);
    }

    /** The units to stand with: the player's own on the map, or if there are none those of the same side. */
    private static List<Coords> friends(Game game, Entity unit) {
        var own = new ArrayList<Coords>();
        var allied = new ArrayList<Coords>();
        for (Entity other : game.getEntitiesVector()) {
            if (other.getId() == unit.getId() || other.getOwner() == null || other.isEnemyOf(unit) || !other.isDeployed()
                    || other.isOffBoard() || other.isDestroyed() || other.getPosition() == null
                    || other.getBoardId() != unit.getBoardId()) {
                continue;
            }
            (other.getOwnerId() == unit.getOwnerId() ? own : allied).add(other.getPosition());
        }
        return own.isEmpty() ? allied : own;
    }

    /** This side's edge if nothing is known of the enemy: 0 north, 1 south, 2 west, 3 east; first the two far apart. */
    private static int homeEdge(Game game, Entity unit, Board board) {
        var sides = new TreeSet<Integer>();
        for (Entity other : game.getEntitiesVector()) {
            if (other.getOwner() != null) {
                sides.add(side(other.getOwner()));
            }
        }
        int place = sides.headSet(side(unit.getOwner())).size() % 4;
        return board.getWidth() > board.getHeight() * 5 / 4 ? (place + 2) % 4 : place;
    }

    private static int side(Player player) {
        return player.getTeam() == Player.TEAM_NONE ? 1000 + player.getId() : player.getTeam();
    }

    /** Hexes ahead of the rear line: 1 for a slow or long-range unit, 3 for a quick one with short ranges, else 2. */
    private static int forward(Entity unit) {
        double weight = 0;
        double range = 0;
        for (WeaponMounted weapon : unit.getWeaponList()) {
            WeaponType type = weapon.getType();
            if (!weapon.isDestroyed()) {
                weight += weapon.getTonnage();
                range += weapon.getTonnage() * type.getLongRange();
            }
        }
        double mean = weight > 0 ? range / weight : 0;
        return unit.getWalkMP() <= 3 || mean >= 15 ? 1 : mean <= 10 ? 3 : 2;
    }

    private static double cost(Plan plan, Coords site, int reach) {
        Board board = plan.board();
        int depth = depth(board, site);
        int deepest = Math.max(plan.forward(), Math.min(DEEPEST, Math.min(board.getWidth(), board.getHeight()) / 4));
        double cost = 4.0 * Math.max(0, depth - deepest) + (depth == 0 ? 1 : 0);
        if (plan.threats().isEmpty()) {
            Coords middle = edgeMiddle(board, plan.homeEdge());
            cost += 3.0 * Math.abs(edgeDistance(board, site, plan.homeEdge()) - plan.forward()) + 0.6 * site.distance(middle);
        } else {
            int wanted = Math.min(reach, plan.range() + 4) - plan.forward();
            int distance = nearest(plan.threats(), site);
            cost += distance < wanted ? 3.0 * (wanted - distance) : 0.5 * (distance - wanted);
            cost += 0.25 * site.distance(centre(board));
        }
        if (!plan.friends().isEmpty()) {
            int gap = nearest(plan.friends(), site);
            cost += gap <= 1 ? 1.5 : 5.0 * (gap - 2);
            double sum = 0;
            for (Coords friend : plan.friends()) {
                sum += site.distance(friend);
            }
            cost += 1.5 * Math.max(0, sum / plan.friends().size() - 2);
        }
        return cost - cover(board, site, target(plan, site));
    }

    private static double cover(Board board, Coords site, Coords target) {
        Hex hex = board.getHex(site);
        double worth = 1.25 * Math.clamp(hex.terrainLevel(Terrains.WOODS), 0, 2);  // no woods is a negative level
        if (!site.equals(target)) {
            var front = site.translated(site.direction(target));
            if (board.contains(front) && board.getHex(front).getLevel() == hex.getLevel() + 1) {
                worth += 2;  // partial cover
            }
        }
        return worth;
    }

    /** Where the unit looks: the middle of the enemy's hexes, or the map's centre if nothing is known of the enemy. */
    private static Coords target(Plan plan, Coords site) {
        if (plan.threats().isEmpty()) {
            return centre(plan.board());
        }
        int x = 0;
        int y = 0;
        for (Coords threat : plan.threats()) {
            x += threat.getX();
            y += threat.getY();
        }
        return new Coords(x / plan.threats().size(), y / plan.threats().size());
    }

    private static Coords centre(Board board) {
        return new Coords(board.getWidth() / 2, board.getHeight() / 2);
    }

    private static int nearest(List<Coords> places, Coords site) {
        int least = Integer.MAX_VALUE;
        for (Coords place : places) {
            least = Math.min(least, site.distance(place));
        }
        return places.isEmpty() ? 0 : least;
    }

    private static int edgeDistance(Board board, Coords site, int edge) {
        return switch (edge) {
            case 0 -> site.getY();
            case 1 -> board.getHeight() - 1 - site.getY();
            case 2 -> site.getX();
            default -> board.getWidth() - 1 - site.getX();
        };
    }

    private static Coords edgeMiddle(Board board, int edge) {
        return switch (edge) {
            case 0 -> new Coords(board.getWidth() / 2, 0);
            case 1 -> new Coords(board.getWidth() / 2, board.getHeight() - 1);
            case 2 -> new Coords(0, board.getHeight() / 2);
            default -> new Coords(board.getWidth() - 1, board.getHeight() / 2);
        };
    }

    private static int depth(Board board, Coords site) {
        int least = Integer.MAX_VALUE;
        for (int edge = 0; edge < 4; edge++) {
            least = Math.min(least, edgeDistance(board, site, edge));
        }
        return least;
    }

    private static boolean corner(Board board, Coords site) {
        int near = Math.min(board.getWidth(), board.getHeight()) / 4;
        return Math.min(edgeDistance(board, site, 0), edgeDistance(board, site, 1)) < near
                && Math.min(edgeDistance(board, site, 2), edgeDistance(board, site, 3)) < near;
    }
}
