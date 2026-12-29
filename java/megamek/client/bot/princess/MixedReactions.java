package megamek.client.bot.princess;

import java.util.Comparator;
import java.util.Vector;
import megamek.common.actions.*;
import megamek.common.compute.Compute;
import megamek.common.equipment.MiscType;
import megamek.common.equipment.WeaponType;
import megamek.common.game.Game;
import megamek.common.game.GameTurn;
import megamek.common.turns.*;
import megamek.common.units.Entity;
import megamek.common.units.Infantry;
import megamek.common.units.Mek;

/** Deal with reaction-only turns before BotClient can start its ordinary calculation. */
final class MixedReactions {
    private Object reports;
    private int round, index, actor;
    private Class<?> kind;

    boolean claim(Game g, GameTurn turn) {
        int slot = BlindFire.active(g) ? BlindFire.remaining(g, turn.playerId()) : g.getTurnIndex();
        int id = turn instanceof SpecificEntityTurn named ? named.getEntityNum() : Entity.NONE;
        if (reports == g.getAllReports() && round == g.getCurrentRound() && index == slot
              && kind == turn.getClass() && actor == id) return false;
        reports = g.getAllReports();
        round = g.getCurrentRound();
        index = slot;
        kind = turn.getClass();
        actor = id;
        return true;
    }

    static boolean eligiblePod(int location, boolean rear, String attack) {
        boolean lower = location == Mek.LOC_CENTER_TORSO || location == Mek.LOC_LEFT_LEG || location == Mek.LOC_RIGHT_LEG;
        return Infantry.LEG_ATTACK.equals(attack) ? lower : Infantry.SWARM_MEK.equals(attack) && !lower && !rear;
    }

    static Vector<EntityAction> actions(Game game, Entity a, GameTurn turn) {
        var result = new Vector<EntityAction>();
        if (turn instanceof CounterGrappleTurn) {
            var target = game.getEntity(a.getGrappled());
            if (target != null && a.isEnemyOf(target)) {
                var action = new GrappleAttackAction(a.getId(), target.getId());
                int tn = action.toHit(game).getValue();
                // Holding a stronger opponent is worth more when our own weapons are lost.
                double denial = target.getWeaponList().stream().filter(BotWire::ready).count() + 1;
                double lost = a.getWeaponList().stream().filter(BotWire::ready).count();
                if (tn <= 12 && Compute.oddsAbove(tn) * denial > 20 * lost) result.add(action);
            }
            return result;
        }
        if (a.getPosition() == null) return result;
        var adjacent = game.getEntitiesVector(a.getPosition()).stream()
              .filter(e -> e instanceof Infantry && !e.isHidden() && MixedUnits.onMap(game, e, a)).toList();
        if (turn instanceof TriggerAPPodTurn) {
            // A blast catches friendly infantry too. Retain unused pods for later attacks.
            int balance = adjacent.stream().mapToInt(e -> (a.isEnemyOf(e) ? 1 : -1)
                  * Math.min(3, Math.max(0, e.getTotalInternal()))).sum();
            for (var pod : a.getMisc()) {
                if (balance <= 0) break;
                if (pod.getType().hasFlag(MiscType.F_AP_POD) && pod.canFire()) {
                    result.add(new TriggerAPPodAction(a.getId(), a.getEquipmentNum(pod)));
                    balance -= 3;
                }
            }
        } else if (turn instanceof TriggerBPodTurn reaction) {
            var target = adjacent.stream().filter(a::isEnemyOf)
                  .max(Comparator.comparingInt(Entity::getTotalInternal)).orElse(null);
            if (target != null) {
                int remaining = target.getTotalInternal() + Math.max(0, target.getTotalArmor());
                for (var pod : a.getWeaponList()) {
                    if (remaining <= 0) break;
                    if (pod.getType().hasFlag(WeaponType.F_B_POD) && pod.canFire()
                          && eligiblePod(pod.getLocation(), pod.isRearMounted(), reaction.getAttackType())) {
                        result.add(new TriggerBPodAction(a.getId(), a.getEquipmentNum(pod), target.getId()));
                        remaining -= 7;
                    }
                }
            }
        }
        return result;
    }
}
