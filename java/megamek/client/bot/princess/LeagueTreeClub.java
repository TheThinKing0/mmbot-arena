package megamek.client.bot.princess;

import megamek.common.ToHitData;
import megamek.common.actions.ClubAttackAction;
import megamek.common.equipment.EquipmentTypeLookup;
import megamek.common.equipment.MiscMounted;
import megamek.common.game.Game;
import megamek.common.rolls.TargetRoll;
import megamek.common.units.Entity;
import megamek.common.units.Mek;
import megamek.common.units.Targetable;

/** One uprooted tree with an ordinary swing: no aim, no zweihander, no new torso twist. */
final class LeagueTreeClub {
    private LeagueTreeClub() {}

    private static void require(boolean okay, String problem) {
        if (!okay) throw new IllegalArgumentException(problem);
    }

    static boolean tree(MiscMounted club) {
        return club != null && EquipmentTypeLookup.TREE_CLUB.equals(club.getType().getInternalName());
    }

    private static MiscMounted held(Entity actor) {
        var clubs = actor.getClubs().stream().filter(LeagueTreeClub::tree).toList();
        require(clubs.size() == 1 && clubs.getFirst().getLocation() == Entity.LOC_NONE
                && !clubs.getFirst().isInoperable() && actor.getEquipmentNum(clubs.getFirst()) >= 0,
                "missing or ambiguous acquired tree");
        return clubs.getFirst();
    }

    static int accepted(Game game, ClubAttackAction action) {
        var actor = game.getEntity(action.getEntityId());
        var target = game.getEntity(action.getTargetId());
        var mount = action.getClub();
        require(game.getPhase().isPhysical() && actor instanceof Mek && target instanceof Mek
                && actor.isEnemyOf(target) && action.getTargetType() == Targetable.TYPE_ENTITY
                && !action.isZweihandering() && action.getLeagueAimingTable() == ToHitData.HIT_NORMAL
                && tree(mount) && mount.getLocation() == Entity.LOC_NONE && !mount.isInoperable()
                && mount.getEntity().getId() == actor.getId(), "unsupported acquired-tree attack");
        var live = held(actor);
        int equipment = actor.getEquipmentNum(live);
        require(equipment == mount.getEquipmentNum(), "acquired-tree equipment identity differs");
        return equipment;
    }

    static ClubAttackAction order(Game game, int actorId, int targetId, int expectedTn, int expectedDamage) {
        var actor = game.getEntity(actorId);
        var target = game.getEntity(targetId);
        require(game.getPhase().isPhysical() && actor instanceof Mek && target instanceof Mek
                && actor.isEnemyOf(target) && !target.isDestroyed() && !target.isDoomed(),
                "unsupported acquired-tree target");
        var club = held(actor);
        var action = new ClubAttackAction(actorId, Targetable.TYPE_ENTITY, targetId, club, ToHitData.HIT_NORMAL, false);
        int tn = action.toHit(game).getValue();
        require(tn != TargetRoll.CHECK_FALSE && tn <= 12, "acquired tree is unusable");
        if (expectedTn >= 0) {
            require(tn == expectedTn && ClubAttackAction.getDamageFor(actor, club, false, false) == expectedDamage,
                    "native tree swing differs from Java");
        }
        return action;
    }
}
