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

/** A tree, limb or girder found on the field, with an ordinary swing: no aim, no zweihander. */
final class LeagueTreeClub {
    private LeagueTreeClub() {}

    private static void require(boolean okay, String problem) {
        if (!okay) throw new IllegalArgumentException(problem);
    }

    static boolean found(MiscMounted club) {
        return club != null && (EquipmentTypeLookup.TREE_CLUB.equals(club.getType().getInternalName())
                || EquipmentTypeLookup.LIMB_CLUB.equals(club.getType().getInternalName())
                || EquipmentTypeLookup.GIRDER_CLUB.equals(club.getType().getInternalName()));
    }

    private static MiscMounted held(Entity actor) {
        var clubs = actor.getClubs().stream().filter(LeagueTreeClub::found).toList();
        require(clubs.size() == 1 && clubs.getFirst().getLocation() == Entity.LOC_NONE
                && !clubs.getFirst().isInoperable() && actor.getEquipmentNum(clubs.getFirst()) >= 0,
                "missing or ambiguous club");
        return clubs.getFirst();
    }

    /** The name of the attack with a hatchet, sword, mace or retractable blade: its arm, and the called table if it counts. */
    static String weaponKind(Game game, ClubAttackAction action) {
        var actor = game.getEntity(action.getEntityId());
        var target = game.getEntity(action.getTargetId());
        var mount = action.getClub();
        require(game.getPhase().isPhysical() && actor instanceof Mek && target instanceof Mek && actor.isEnemyOf(target)
                && action.getTargetType() == Targetable.TYPE_ENTITY && !action.isZweihandering() && mount != null
                && (mount.getLocation() == Mek.LOC_LEFT_ARM || mount.getLocation() == Mek.LOC_RIGHT_ARM
                    || mount.getLocation() == Mek.LOC_LEFT_TORSO || mount.getLocation() == Mek.LOC_RIGHT_TORSO),
                "unsupported physical weapon attack");
        // At a standing Mek on another level the level gives the table (Core p. 77).
        boolean call = level(game, actor) == level(game, target) || target.isProne();
        String table = switch (action.getLeagueAimingTable()) {
            case ToHitData.HIT_PUNCH -> call ? "Punch" : "";
            case ToHitData.HIT_KICK -> call ? "Kick" : "";
            default -> "";
        };
        boolean left = mount.getLocation() == Mek.LOC_LEFT_ARM || mount.getLocation() == Mek.LOC_LEFT_TORSO;
        return (left ? "WeaponLeft" : "WeaponRight") + table + Wire6.activeSuffix(action);
    }

    private static int level(Game game, Entity unit) {
        return unit.getElevation() + game.getHexOf(unit).getLevel();
    }

    static ClubAttackAction swing(Game game, int actorId, int targetId, String kind) {
        var actor = game.getEntity(actorId);
        boolean active = kind.endsWith("On");
        if (active) kind = kind.substring(0, kind.length() - 2);
        int arm = kind.startsWith("WeaponLeft") ? Mek.LOC_LEFT_ARM : Mek.LOC_RIGHT_ARM;
        int table = kind.endsWith("Punch") ? ToHitData.HIT_PUNCH : kind.endsWith("Kick") ? ToHitData.HIT_KICK : ToHitData.HIT_NORMAL;
        int torso = arm == Mek.LOC_LEFT_ARM ? Mek.LOC_LEFT_TORSO : Mek.LOC_RIGHT_TORSO;
        var mount = actor.getClubs().stream().filter(club -> !found(club) && !club.isInoperable()
                && (club.getLocation() == arm || club.getLocation() == torso))
                .findFirst().orElse(null);
        require(mount != null, "no physical weapon in this arm");
        var action = new ClubAttackAction(actorId, Targetable.TYPE_ENTITY, targetId, mount, table, false);
        Wire6.setActive(action, active);
        var roll = action.toHit(game);
        require(roll.getValue() != TargetRoll.CHECK_FALSE && roll.getValue() <= 12, "the physical weapon is unusable: " + roll.getDesc());
        return action;
    }

    static int accepted(Game game, ClubAttackAction action) {
        var actor = game.getEntity(action.getEntityId());
        var target = game.getEntity(action.getTargetId());
        var mount = action.getClub();
        require(game.getPhase().isPhysical() && actor instanceof Mek && target instanceof Mek
                && actor.isEnemyOf(target) && action.getTargetType() == Targetable.TYPE_ENTITY
                && !action.isZweihandering() && action.getLeagueAimingTable() == ToHitData.HIT_NORMAL
                && found(mount) && mount.getLocation() == Entity.LOC_NONE && !mount.isInoperable()
                && mount.getEntity().getId() == actor.getId(), "unsupported club attack");
        var live = held(actor);
        int equipment = actor.getEquipmentNum(live);
        require(equipment == mount.getEquipmentNum(), "club equipment identity differs");
        return equipment;
    }

    static ClubAttackAction order(Game game, int actorId, int targetId, int expectedTn, int expectedDamage) {
        var actor = game.getEntity(actorId);
        var target = game.getEntity(targetId);
        require(game.getPhase().isPhysical() && actor instanceof Mek && target instanceof Mek
                && actor.isEnemyOf(target) && !target.isDestroyed() && !target.isDoomed(),
                "unsupported club target");
        var club = held(actor);
        var action = new ClubAttackAction(actorId, Targetable.TYPE_ENTITY, targetId, club, ToHitData.HIT_NORMAL, false);
        int tn = action.toHit(game).getValue();
        require(tn != TargetRoll.CHECK_FALSE && tn <= 12, "the club is unusable");
        if (expectedTn >= 0) {
            require(tn == expectedTn && ClubAttackAction.getDamageFor(actor, club, false, false) == expectedDamage,
                    "native club swing differs from Java");
        }
        return action;
    }
}
