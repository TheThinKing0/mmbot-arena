package megamek.client.bot.princess;

import java.util.Comparator;
import java.util.List;
import java.util.StringJoiner;

import megamek.common.board.Board;
import megamek.common.board.Coords;
import megamek.common.compute.Compute;
import megamek.common.game.Game;
import megamek.common.options.OptionsConstants;
import megamek.common.units.BipedMek;
import megamek.common.units.Entity;
import megamek.common.units.Terrains;

/**
 * Asks the bot program for a deployment on the map ("Any", the center, zones drawn on the board): which unit, its hex and
 * its facing. Units with an edge or a corner walk on in the Movement Phase instead.
 */
final class DeployWire {
    private DeployWire() { }

    private static boolean there(Game game, Entity unit) {
        return Wire6.mek(unit) && !unit.isDeployed() && !unit.isOffBoard() && !unit.isTransported()
              && !unit.isDestroyed() && !unit.isDoomed() && !unit.getCrew().isDead()
              && !game.getOutOfGameEntitiesVector().contains(unit);
    }

    private static boolean edge(Entity unit) {
        return Game.rulesManager.getRulesGame().restrictDeploymentWidth(unit.getOwner(), unit.getStartingPos());
    }

    /** In a deployment phase: the unit walks on in the Movement Phase that follows. */
    static boolean walksOnNext(Game game, Entity unit) {
        return game.getPhase().isDeployment() && there(game, unit) && edge(unit)
              && unit.getDeployRound() <= Math.max(1, game.getCurrentRound());
    }

    /** In a deployment phase: the unit is still to be placed on the map in it. */
    static boolean placing(Game game, Entity unit) {
        return game.getPhase().isDeployment() && there(game, unit) && !edge(unit)
              && unit.getDeployRound() <= game.getCurrentRound();
    }

    /** How deep the unit would stand in this hex, or -1 if it may not be placed there. Other units are not looked at. */
    private static int depth(Board board, Entity unit, Coords site) {
        var hex = board.getHex(site);
        if (hex == null || !board.isLegalDeployment(site, unit)
              || hex.containsAnyTerrainOf(Terrains.BUILDING, Terrains.BRIDGE)) {
            return -1;
        }
        int depth = hex.containsTerrain(Terrains.ICE) ? 0 : Math.max(0, hex.terrainLevel(Terrains.WATER));
        return depth <= 1 && !unit.isLocationProhibited(site, unit.getBoardId(), -depth)
              && !unit.isLocationDeadly(site, unit.getBoardId()) ? depth : -1;
    }

    /** PLACE id kind hexes. Kind: 0 the whole map, 1 "Any" with a frame, 2 another zone. Hexes: one bit each, row by row from
     *  the north, four to a digit. */
    static String row(Game game, Entity unit) {
        var board = game.getBoard(unit.getBoardId());
        boolean whole = unit.getStartingAnyNWx() == Entity.STARTING_ANY_NONE && unit.getStartingAnyNWy() == Entity.STARTING_ANY_NONE
              && unit.getStartingAnySEx() == Entity.STARTING_ANY_NONE && unit.getStartingAnySEy() == Entity.STARTING_ANY_NONE;
        int kind = unit.getStartingPos() != Board.START_ANY ? 2 : whole ? 0 : 1;
        var bits = new StringBuilder();
        boolean mixed = MixedUnits.active(game);
        int digit = 0;
        int count = board.getWidth() * board.getHeight();
        for (int i = 0; i < count; i++) {
            var site = new Coords(i % board.getWidth(), i / board.getWidth());
            int level = depth(board, unit, site);
            boolean legal = level >= 0 && (!mixed || Compute.stackingViolation(game, unit, -level, site,
                  unit.getBoardId(), null, unit.climbMode(), false) == null);
            digit = digit * 2 + (legal ? 1 : 0);
            if (i % 4 == 3) {
                bits.append(Character.forDigit(digit, 16));
                digit = 0;
            }
        }
        if (count % 4 != 0) {
            bits.append(Character.forDigit(digit << (4 - count % 4), 16));
        }
        return "PLACE\t" + unit.getId() + "\t" + kind + "\t" + bits + "\n";
    }

    private static List<Entity> pool(UnifiedNativeBot bot) {
        return pool(bot.getGame(), bot.getLocalPlayer().getId());
    }
    static List<Entity> pool(Game game, int owner) {
        var turn = game.getTurn();
        return game.getEntitiesVector().stream().filter(unit -> placing(game, unit) && MixedUnits.commanded(unit) && MixedTurns.available(game, unit) && turn.isValidEntity(unit, game)
              && unit.getOwnerId() == owner).sorted(Comparator.comparingInt(Entity::getId)).toList();
    }

    private static String request(UnifiedNativeBot bot, List<Entity> pool) {
        var game = bot.getGame();
        var ids = new StringJoiner("\t", "POOL\t", "\n");
        pool.forEach(unit -> ids.add(Integer.toString(unit.getId())));
        // Team 0 of a request is the bot's own; the row says which of the two it is by team number.
        int own = bot.getLocalPlayer().getTeam();
        boolean second = WirePhase.seats(game).stream().anyMatch(player -> player.getTeam() < own);
        return BotWire.snapshot(game, pool.getFirst(), "DEPLOY", BotWire.policyFor(bot))
              .append(BotWire.slots(game, pool.getFirst())).append(LeagueSeat.seed()).append(ids)
              .append(Sides.seat(game, pool.stream().map(Entity::getId).toList()))
              .append("SIDE\t").append(second ? 1 : 0).append("\nEND\n").toString();
    }

    /** The bot program's choice, or null if it has nothing to go by: no enemy is known yet. */
    static NativeDeployment.Placement choose(UnifiedNativeBot bot) throws Exception {
        var game = bot.getGame();
        require(OptionsConstants.RULES_CORE.equals(game.getOptions().stringOption(OptionsConstants.RULES_SYSTEM))
              && game.getTurn() != null && !game.getPhase().isSimultaneous(game), "nonstandard deployment");
        var pool = pool(bot);
        if (pool.isEmpty() || !MixedUnits.active(game) && game.getEntitiesVector().stream().noneMatch(unit -> unit.isEnemyOf(pool.getFirst())
              && (placing(game, unit) || walksOnNext(game, unit) || unit.isDeployed() && unit.getPosition() != null && !unit.isDestroyed()))) {
            return null;
        }
        String asked = request(bot, pool);
        String[] reply = LiveBot.ask(BotWire.exe(), asked).split("\t", -1);
        require(reply.length == 5 && reply[0].equals("DEPLOY"), "invalid reply: " + String.join(" ", reply));
        require(pool.equals(pool(bot)) && request(bot, pool).equals(asked), "stale DEPLOY request");
        int id = Integer.parseInt(reply[1]), facing = Integer.parseInt(reply[4]);
        var unit = pool.stream().filter(own -> own.getId() == id).findFirst().orElse(null);
        var site = new Coords(Integer.parseInt(reply[2]), Integer.parseInt(reply[3]));
        require(unit != null && facing >= 0 && facing < 6, "invalid reply: " + String.join(" ", reply));
        int depth = depth(game.getBoard(unit.getBoardId()), unit, site);
        require(depth >= 0 && Compute.stackingViolation(game, unit, -depth, site, unit.getBoardId(), null, unit.climbMode(), false) == null,
              "the unit cannot be placed in " + site.getBoardNum());
        return new NativeDeployment.Placement(id, site, unit.getBoardId(), facing, -depth);
    }

    private static void require(boolean condition, String reason) {
        if (!condition) throw new IllegalArgumentException(reason);
    }
}
