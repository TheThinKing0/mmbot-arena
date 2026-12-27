package megamek.client.bot.princess;

import java.util.List;
import megamek.common.units.Entity;

/** Game-side counterpart of contact::Counter. Only the client knows which
 * snapshots belong together. Restarting a native worker must not reset this. */
final class QuietRounds {
    record Mark(int id, int body, int shots) {
        static Mark of(Entity unit, Entity actor) {
            int shots = 0;
            if (!actor.isEnemyOf(unit)) {
                for (var bin : unit.getAmmo()) {
                    if (BotWire.loc(bin.getLocation()) >= 0 && BotWire.slot(unit, bin) >= 0) {
                        shots += Math.max(0, bin.getHittableShotsLeft());
                    }
                }
            }
            return new Mark(unit.getId(), unit.getTotalArmor() + unit.getTotalInternal(), shots);
        }
    }

    private List<Mark> previous;
    private int round;
    private int loud;

    /** The live Meks are in ID order. A loss changes the list. ACT, MOVE and
     * the client's stale-position checks can all see the same snapshot. */
    synchronized int note(int now, List<Mark> marks) {
        if (previous == null || now < round) {
            loud = now - 1;
        } else if (!previous.equals(marks)) {
            loud = now == round ? now : now - 1;
        }
        previous = List.copyOf(marks);
        round = now;
        return Math.max(0, now - 1 - loud);
    }
}
