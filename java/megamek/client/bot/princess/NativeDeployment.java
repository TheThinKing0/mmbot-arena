package megamek.client.bot.princess;

import megamek.common.board.Board;
import megamek.common.board.Coords;
import megamek.common.compute.Compute;
import megamek.common.game.Game;
import megamek.common.units.BipedMek;
import megamek.common.units.Entity;
import megamek.common.units.Terrains;

/** Places a unit on the legal dry hex nearest the map centre. */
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

    /** A place for the unit, or null if Princess Fixed has to find one, as she does with the zone "Any". */
    static Placement choose(Game game, Entity unit) {
        if (!(unit instanceof BipedMek) || unit.getStartingPos() == Board.START_ANY) {
            return null;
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
}
