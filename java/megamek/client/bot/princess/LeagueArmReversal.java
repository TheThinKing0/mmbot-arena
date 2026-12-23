package megamek.client.bot.princess;

import java.util.List;

import megamek.common.actions.EntityAction;
import megamek.common.actions.FlipArmsAction;
import megamek.common.units.Entity;

/** Tries an arm flip on the local unit. The order itself is sent with the volley. */
final class LeagueArmReversal implements AutoCloseable {
    static final int WIRE_VALUE = 4;

    private final Entity actor;
    private final int facing;
    private final boolean locked;
    private final boolean reversed;

    private LeagueArmReversal(Entity actor) {
        this.actor = actor;
        this.facing = actor.getSecondaryFacing();
        this.locked = actor.getAlreadyTwisted();
        this.reversed = actor.getArmsFlipped();
    }

    static LeagueArmReversal preview(Entity actor, List<EntityAction> commands) {
        if (!actor.getGame().getPhase().isFiring() || !actor.canFlipArms() || !actor.getCrew().isActive()
                || actor.isHidden() || actor.getAlreadyTwisted() || actor.getArmsFlipped()
                || actor.getSecondaryFacing() != actor.getFacing() || !commands.isEmpty()) {
            throw new IllegalArgumentException("arm reversal unavailable in this firing posture");
        }
        var scope = new LeagueArmReversal(actor);
        actor.setArmsFlipped(true, false);
        if (!actor.getArmsFlipped() || actor.getSecondaryFacing() != scope.facing
                || actor.getAlreadyTwisted() != scope.locked) {
            scope.close();
            throw new IllegalArgumentException("arm reversal preview did not preserve facing or lock");
        }
        commands.add(new FlipArmsAction(actor.getId(), true));
        return scope;
    }

    @Override public void close() {
        actor.setArmsFlipped(reversed, false);
        if (actor.getSecondaryFacing() != facing || actor.getAlreadyTwisted() != locked) {
            throw new IllegalArgumentException("arm reversal preview changed the Core facing or phase lock");
        }
    }
}
