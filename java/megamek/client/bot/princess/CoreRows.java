package megamek.client.bot.princess;

import java.util.List;

import megamek.common.board.Coords;
import megamek.common.enums.MoveStepType;
import megamek.common.game.Game;
import megamek.common.moves.MovePath;
import megamek.common.units.Terrains;
import megamek.common.options.OptionsConstants;
import megamek.common.units.CrewType;
import megamek.common.units.Entity;

/** Optional Core pp.39, 203. Public state only. A pending exchange is private. */
final class CoreRows {
    private CoreRows() {}

    static boolean enabled() {
        return KitCapabilities.enabled("BOT_ROWS");
    }

    static void state(StringBuilder out, Game game, Entity actor, List<Entity> alive) {
        if (!enabled()) return;
        initiative(out, game, actor);
        for (Entity unit : alive) console(out, unit);
    }

    static void initiative(StringBuilder out, Game game, Entity actor) {
        var teams = game.getTeams().stream().filter(t -> !t.isObserverTeam()).toList();
        if (teams.size() != 2) return;
        var own = game.getTeamForPlayer(actor.getOwner());
        if (!teams.contains(own)) return;
        var other = teams.get(1 - teams.indexOf(own));
        boolean die = game.getOptions().booleanOption(OptionsConstants.INIT_INITIATIVE_STREAK_COMPENSATION);
        int a = own.getTotalInitBonus(false);
        int b = other.getTotalInitBonus(false);
        if (!die && a == 0 && b == 0) return;
        // During play forecast the next roll. Round zero is deployment.
        int loss = -1;
        if (die && game.getRoundCount() > 0 && own.getInitiative().size() > 0 && other.getInitiative().size() > 0) {
            int cmp = own.getInitiative().compareTo(other.getInitiative());
            if (cmp != 0) loss = cmp < 0 ? 0 : 1;
        }
        out.append("INIT1\t").append(a).append('\t').append(b).append('\t')
              .append(die ? own.getInitCompensationBonus() : -1).append('\t')
              .append(die ? other.getInitCompensationBonus() : -1).append('\t').append(loss).append('\n');
    }

    // Crew.getHits() returns the minimum across seats, which may be the commander.
    static int pilotHits(megamek.common.units.Crew crew) {
        return enabled() && crew.getCrewType() == CrewType.COMMAND_CONSOLE
              ? crew.getHits(crew.getCurrentPilotIndex()) : crew.getHits();
    }

    static void console(StringBuilder out, Entity unit) {
        var crew = unit.getCrew();
        if (crew == null || crew.getCrewType() != CrewType.COMMAND_CONSOLE) return;
        int pilot = crew.getCurrentPilotIndex();
        int second = 1 - pilot;
        out.append("CONSOLE1\t").append(unit.getId()).append('\t').append(pilot).append('\t')
              .append(crew.getSkillModifiers().adjustGunnery(crew.getGunnery(second))).append('\t').append(crew.getSkillModifiers().adjustPiloting(crew.getPiloting(second))).append('\t')
              .append(crew.isDead(second) || crew.isMissing(second) ? 6 : crew.getHits(second)).append('\t')
              .append(crew.isUnconscious(second) ? 1 : 0).append('\t').append(crew.isKoThisRound(second) ? 1 : 0).append('\n');
    }

    /** The same free steps and legality check as ClientGUI. A tie keeps displacement.
     *  This prompt can arrive during another order, with the two Meks overlapping.
     *  Do not send that transient position to the ordinary movement reader. */
    static MovePath dodge(Game game, Entity unit, int direction) {
        var rules = Game.rulesManager.getRulesMovement();
        if (rules.getDominoDisplacementCostsMP() || direction < 0 || direction >= 6) return null;
        var origin = unit.getPosition();
        if (origin == null) return null;
        double best = loss(game, unit, origin.translated(direction));
        MovePath chosen = null;
        for (boolean forward : new boolean[] {true, false}) {
            var path = new MovePath(game, unit);
            path.addStep(forward ? MoveStepType.FORWARDS : MoveStepType.BACKWARDS, true);
            path.compile(game, unit, false);
            if (!rules.isDominoMoveLegal(direction, unit, path, forward)) continue;
            var dest = path.getFinalCoords();
            // The host legality check above includes end stacking at the final elevation.
            // A Mek on the deck need not exclude a step underneath it.
            if (!game.getBoard(unit).contains(dest)) continue;
            double cost = loss(game, unit, dest);
            if (cost < best) {
                chosen = path;
                best = cost;
            }
        }
        return chosen;
    }

    // Estimate fall damage, environmental heat and exposure to another push.
    private static double loss(Game game, Entity unit, Coords dest) {
        var board = game.getBoard(unit);
        if (!board.contains(dest)) return Double.POSITIVE_INFINITY;
        var hex = board.getHex(dest);
        int drop = board.getHex(unit.getPosition()).floor() - hex.floor();
        if (drop <= -3 || hex.containsTerrain(Terrains.IMPASSABLE)
              || hex.containsTerrain(Terrains.ULTRA_SUBLEVEL)) return Double.POSITIVE_INFINITY;
        double damage = drop >= 2 ? Math.round(unit.getWeight() / 10.0) * (drop + 1) : 0;
        if (hex.containsTerrain(Terrains.FIRE)) damage += 2;
        for (int side = 0; side < 6; side++) {
            if (!board.contains(dest.translated(side))) damage += unit.getWeight() / 60.0;
        }
        return damage;
    }

    static boolean schedule(Entity unit, boolean swap) {
        var crew = unit.getCrew();
        if (crew.getCrewType() != CrewType.COMMAND_CONSOLE || !crew.isActive(0) || !crew.isActive(1)
              || crew.getSwapConsoleRoles() == swap) return false;
        crew.setSwapConsoleRoles(swap);
        return true;
    }
}
