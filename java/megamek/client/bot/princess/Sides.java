package megamek.client.bot.princess;

import java.util.ArrayList;
import java.util.Collection;
import java.util.Collections;
import java.util.HashMap;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;

import megamek.common.Player;
import megamek.common.game.Game;
import megamek.common.options.OptionsConstants;
import megamek.common.units.Entity;
import megamek.common.units.Mek;

/**
 * Games with more than two sides, with several players on a side or without teams. The bot programs know two sides: the
 * bot's own is side 0 and every enemy is on side 1. They are told whose turns are still to come, and which units the bot
 * may order. What one enemy does to another is left out, except charges and pushes.
 */
final class Sides {
    private Sides() {}

    /** Two players on two teams. The programs work the turn order of such a game out themselves. */
    static boolean two(Game g) {
        if (MixedUnits.active(g)) return false;
        // A player whose last unit is gone may only watch from then on, but the game stays what it was.
        var players = new LinkedHashSet<Player>(WirePhase.seats(g));
        g.getEntitiesVector().forEach(u -> players.add(u.getOwner()));
        g.getOutOfGameEntitiesVector().forEach(u -> players.add(u.getOwner()));
        return players.size() == 2 && players.stream().allMatch(p -> p.getTeam() > Player.TEAM_NONE)
              && players.stream().map(Player::getTeam).distinct().count() == 2
              && !g.getOptions().booleanOption(OptionsConstants.RPG_INDIVIDUAL_INITIATIVE);
    }

    /** 0 for the player who owns the unit and for allies, 1 for enemies. */
    static int of(Game g, int player, Entity own) {
        var other = g.getPlayer(player);
        if (other == null) throw new IllegalArgumentException("a turn of no player");
        return other.isEnemyOf(own.getOwner()) ? 1 : 0;
    }

    /** One enemy acts against another. */
    static boolean among(Entity own, Entity actor, Entity target) {
        return actor != null && target != null && own.isEnemyOf(actor) && own.isEnemyOf(target);
    }

    /** Whether a physical order of a unit of one side against one of another is told. What two enemies do to each other is not, a torso
     *  twist included: to the programs such a unit may have nobody to attack. But nobody else may push either unit of a push. */
    static boolean told(boolean push, int actor, int target) {
        return push || actor == 0 || target == 0;
    }

    /** The players of this phase's turns in order, and the number of the present turn, without the turns of ejected crews. */
    record Turns(List<Integer> players, int index) {
        static Turns of(Game g) {
            if (MixedUnits.active(g)) return MixedUnits.turns(g);
            var players = new ArrayList<Integer>();
            g.getTurnsList().forEach(t -> players.add(t.playerId()));
            int index = g.getTurnIndex();
            for (var crew : BotWire.crews(g)) {
                int at = crew.isDone() ? players.subList(0, index).lastIndexOf(crew.getOwnerId()) : players.lastIndexOf(crew.getOwnerId());
                if (at < 0 || !crew.isDone() && at <= index) continue;
                players.remove(at);
                if (at < index) index--;
            }
            return new Turns(players, index);
        }
    }

    private static String row(String name, Collection<Integer> values) {
        var text = new StringBuilder(name);
        for (int value : values) text.append('\t').append(value);
        return text.append('\n').toString();
    }

    /** The units on the bot's side that another player moves. */
    static String allies(Game g, Entity own, Collection<Entity> units) {
        var ids = units.stream().filter(u -> MixedUnits.roster(u) && !own.isEnemyOf(u) && (u.getOwnerId() != own.getOwnerId() || Guests.is(u)))
              .map(Entity::getId).toList();
        return two(g) || ids.isEmpty() ? "" : row("ALLY", ids);
    }

    static String seat(Game g, Collection<Integer> ids) {
        return two(g) ? "" : row("SEAT", ids);
    }

    /** SEAT and TURNS rows of a firing or physical phase. */
    static String phase(Game g, Entity own, Collection<Integer> ids, List<Integer> turns) {
        return two(g) ? "" : seat(g, ids) + row("TURNS", turns.stream().map(p -> of(g, p, own)).toList());
    }

    /** The side that took the phase's first turn counts as the one that lost the initiative. */
    static int first(Game g, Entity own) {
        var turns = g.getTurnsList();
        if (MixedUnits.active(g)) {
            for (var turn : turns) if (!MixedTurns.special(turn)) return of(g, turn.playerId(), own);
            throw new IllegalArgumentException("no ordinary movement turn");
        }
        return of(g, turns.getFirst().playerId(), own);
    }

    /** MOVECTX and SEAT rows. */
    static String movement(Game g, Entity own) {
        var turn = g.getTurn();
        var ids = g.getEntitiesVector().stream().filter(e -> e == own || MixedUnits.commanded(e) && e.getOwnerId() == own.getOwnerId()
                    && MixedTurns.available(g, e) && !e.isDone() && !e.isOffBoard() && !e.isImmobile() && turn.isValid(e.getOwnerId(), e, g)
                    && (BotWire.waiting(g, e) || e.isDeployed() && e.getPosition() != null))
              .map(Entity::getId).sorted().toList();
        return "MOVECTX\t0\t" + first(g, own) + "\n" + seat(g, ids);
    }

    /** A Mek that is done may have had a turn in this attack phase. One that is shut down or whose MechWarrior is unconscious gets none. */
    static boolean tookTurn(Game g, Entity unit) {
        return MixedUnits.roster(unit) && unit.isDone() && unit.isEligibleFor(g.getPhase()) && !unit.isShutDown() && !unit.getCrew().isUnconscious();
    }

    /**
     * The firing turns of the bot's side that passed without an action: round, unit, number of actions before it. The
     * server does not say which unit took such a turn, only which player; any unit of that player that is done will do.
     */
    static List<int[]> holds(Game g, Entity own) {
        var actions = MixedUnits.ordinaryActions(g);
        var declared = new LinkedHashMap<Integer, Integer>();
        for (int k = 0; k < actions.size(); k++) {
            if (g.getEntity(actions.get(k).getEntityId()) instanceof Mek unit && MixedUnits.roster(unit)) declared.putIfAbsent(unit.getId(), k);
        }
        var idle = new HashMap<Integer, Iterator<Integer>>();
        var turns = Turns.of(g);
        var order = new ArrayList<>(declared.keySet());
        var out = new ArrayList<int[]>();
        int next = 0;
        for (int player : turns.players().subList(0, turns.index())) {
            if (next < order.size() && g.getEntity(order.get(next)).getOwnerId() == player) {
                next++;
                continue;
            }
            if (of(g, player, own) == 1) continue;
            var units = idle.computeIfAbsent(player, p -> g.getEntitiesVector().stream().filter(e -> tookTurn(g, e)
                  && e.getOwnerId() == p && !declared.containsKey(e.getId()))
                  .map(Entity::getId).sorted().iterator());
            if (!units.hasNext()) throw new IllegalArgumentException("a firing turn of no known unit");
            out.add(new int[] { g.getCurrentRound(), units.next(), next < order.size() ? declared.get(order.get(next)) : actions.size() });
        }
        if (next < order.size()) throw new IllegalArgumentException("declarations out of turn order");
        return out;
    }
}
