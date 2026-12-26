package megamek.client.bot.princess;

import java.util.Comparator;

import megamek.common.Player;
import megamek.common.game.Game;
import megamek.common.options.OptionsConstants;
import megamek.common.units.Entity;

/** Initiative and turn order for a movement request. */
final class R1Movement {
    private R1Movement() {}

    static String context(Game g, Entity actor, Player local) {
        var phase = g.getPhase();
        require(phase.isMovement() && !phase.isSimultaneous(g)
                && !g.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND),
                "MOVECTX requires open sequential movement");
        var turn = g.getTurn();
        require(actor != null && turn != null && g.getEntity(actor.getId()) == actor
                && (BotWire.waiting(g, actor) || actor.isDeployed() && actor.getPosition() != null) && !actor.isHidden()
                && !actor.isDone() && !actor.isDestroyed() && !actor.isDoomed()
                && turn.isValid(actor.getOwnerId(), actor, g), "MOVECTX requires an active own turn");

        if (!Sides.two(g)) {
            require(local != null && actor.getOwnerId() == local.getId() && turn.playerId() == local.getId(), "MOVECTX actor has no local turn");
            return Sides.movement(g, actor);
        }
        var players = WirePhase.seats(g).stream().sorted(Comparator.comparingInt(Player::getTeam)).toList();
        require(players.size() == 2
                && players.get(0).getTeam() > Player.TEAM_NONE
                && players.get(0).getTeam() < players.get(1).getTeam(), "MOVECTX requires two distinct teams");
        var first = players.get(0);
        var second = players.get(1);
        int owner = actor.getOwnerId();
        require(local != null && owner == local.getId() && turn.playerId() == owner
                && (owner == first.getId() || owner == second.getId()), "MOVECTX actor has no local turn");
        var low = g.getTeamForPlayer(first);
        var high = g.getTeamForPlayer(second);
        require(low != null && high != null && low.getId() == first.getTeam() && high.getId() == second.getTeam(),
                "MOVECTX missing or ambiguous teams");

        // The team holds the server's public roll; compareTo applies bonuses and tiebreaks.
        var lowRoll = low.getInitiative();
        var highRoll = high.getInitiative();
        require(lowRoll != null && highRoll != null && lowRoll.size() > 0 && highRoll.size() > 0,
                "MOVECTX missing public initiative");
        int comparison = lowRoll.compareTo(highRoll);
        require(comparison != 0, "MOVECTX ambiguous public initiative");
        int observer = owner == first.getId() ? 0 : 1;
        int loser = comparison < 0 ? 0 : 1;
        return "MOVECTX\t" + observer + "\t" + loser + "\n";
    }

    private static void require(boolean condition, String reason) {
        if (!condition) {
            throw new IllegalArgumentException(reason);
        }
    }
}
