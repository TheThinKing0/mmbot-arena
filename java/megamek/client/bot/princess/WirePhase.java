package megamek.client.bot.princess;

import java.security.SecureRandom;
import java.util.*;
import megamek.common.actions.*;
import megamek.common.game.Game;
import megamek.common.units.Entity;
import megamek.common.options.OptionsConstants;

/** PHASE, USED and declaration rows of a request. */
final class WirePhase {
    private static final Map<Game, Long> sessions = new IdentityHashMap<>();
    private static final SecureRandom nonce = new SecureRandom();
    private static synchronized long session(Game g) {
        return sessions.computeIfAbsent(g, unused -> nonce.nextLong(1, Long.MAX_VALUE));
    }
    private static void require(boolean ok, String problem) {
        if (!ok) throw new IllegalArgumentException(problem);
    }
    /** The players of the match. Someone who watches, or a game master without units, is not one. */
    static java.util.List<megamek.common.Player> seats(Game g) {
        return g.getPlayersList().stream().filter(p -> !p.isObserver()
              && (!p.isGameMaster() || g.getEntitiesOwnedBy(p) > 0)).toList();
    }
    private static int team(Game g, int player, Entity actor) {
        if (!Sides.two(g)) return Sides.of(g, player, actor);
        var sides = seats(g).stream()
              .map(p -> p.getTeam()).distinct().sorted().toList();
        require(sides.size() == 2 && g.getPlayer(player) != null, "two public teams required");
        int t = sides.indexOf(g.getPlayer(player).getTeam());
        require(t >= 0, "unrecognized side");
        return t;
    }
    static String current(Game g, Entity actor) {
        var turns = g.getTurnsList();
        int idx = g.getTurnIndex();
        require(g.getPhase().isFiring() && !g.getPhase().isSimultaneous(g)
              && !g.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND)
              && idx >= 0 && idx < turns.size(), "inactive public firing turn");
        int observer = team(g, actor.getOwnerId(), actor);
        require(turns.get(idx).playerId() == actor.getOwnerId(), "wrong actor seat");
        int[] used = {0, 0};
        for (int j = 0; j < idx; j++) used[team(g, turns.get(j).playerId(), actor)]++;
        for (var crew : BotWire.crews(g)) if (crew.isDone()) used[team(g, crew.getOwnerId(), actor)]--;
        return session(g) + "," + g.getCurrentRound() + "," + observer + ","
              + team(g, turns.getFirst().playerId(), actor) + "," + used[0] + "," + used[1];
    }
    static void append(StringBuilder b, Game g, Entity actor) {
        String[] phase = current(g, actor).split(",");
        b.append("PHASE\t").append(phase[0]).append('\t').append(phase[1]).append('\t')
              .append(phase[2]).append('\t').append(phase[3]).append('\n');
        b.append("USED\t").append(phase[4]).append('\t').append(phase[5]).append('\n');
        for (var tag : g.getTagInfo()) {
            if (!tag.missed && tag.target instanceof megamek.common.units.Mek && g.getEntity(tag.attackerId) instanceof megamek.common.units.Mek by
                  && !Sides.among(actor, by, (Entity) tag.target)) {
                b.append("TAGGED\t").append(tag.attackerId).append('\t').append(tag.target.getId()).append('\n');
            }
        }
        var actions = Collections.list(g.getActions());
        var spotters = new HashSet<Integer>();
        for (var ea : actions) {
            if (ea instanceof SpotAction spot && spotters.add(spot.getEntityId())) {
                // Target -1 is not a 'Mek, such as a hex.
                b.append("XSPOT\t").append(spot.getEntityId()).append('\t')
                      .append(spot.getTarget(g) instanceof megamek.common.units.Mek seen && !Sides.among(actor, g.getEntity(spot.getEntityId()), seen) ? spot.getTargetId() : -1).append('\n');
            }
            if (!(ea instanceof WeaponAttackAction shot)) continue;
            Entity a = g.getEntity(shot.getEntityId());
            if (a == null || a.isEnemyOf(actor)) continue;
            // Shots of the own side only, by weapon and bin slot.
            if (shot.getAmmoId() < 0) continue;
            require(shot.getAmmoCarrier() == a.getId(), "external ammo carrier");
            var w = a.getEquipment(shot.getWeaponId());
            var bin = a.getAmmo(shot.getAmmoId());
            require(w != null && bin != null, "missing own mount");
            b.append("OWNBIN\t").append(a.getId()).append('\t').append(BotWire.loc(w.getLocation()))
                  .append(':').append(BotWire.slot(a, w)).append('\t').append(BotWire.loc(bin.getLocation()))
                  .append(':').append(BotWire.slot(a, bin)).append('\n');
        }
    }
    static String check(Game g, Entity actor, String policy, Set<Integer> excluded, List<Entity> pool, String supplied) {
        String now = BotWire.fireSnapshot(g, actor, policy, excluded, pool);
        require(now.equals(supplied), "public view changed before dispatch");
        return now;
    }

    /** The number with the modifier of a second target. Primary is the first target in the forward arc, else the first
     *  one (Core p.64). The actor already has its torso twist. */
    static int secondTarget(Entity a, Entity target, List<Entity> targets, int n) {
        java.util.function.Predicate<Entity> front = t -> t != null && megamek.common.compute.ComputeArc.isInArc(
              a.getPosition(), a.getSecondaryFacing(), t, a.getForwardArc());
        if (targets.stream().distinct().count() < 2
              || target == targets.stream().filter(front).findFirst().orElse(targets.getFirst())) return n;
        var rules = Game.rulesManager.getRulesTarget();
        return Math.addExact(n, front.test(target) ? rules.getSecondaryTargetModifier() : rules.getSecondaryArcModifier());
    }

    // The first unit target is the primary one. The secondary modifier is worked out without changing the client game.
    static int hexNumber(Game g, Entity a, WeaponAttackAction shot, List<EntityAction> prior) {
        int base = shot.toHit(g).getValue();
        if (base > 12) return base;
        Entity first = null;
        for (var action : prior) {
            if (action instanceof WeaponAttackAction w && w.getTargetType() == megamek.common.units.Targetable.TYPE_ENTITY) {
                require(first == null || first.getId() == w.getTargetId(), "multiple unit targets plus hex");
                first = g.getEntity(w.getTargetId());
            }
        }
        if (first == null) return base;
        var hex = shot.getTarget(g);
        boolean front = megamek.common.compute.ComputeArc.isInArc(a.getPosition(), a.getSecondaryFacing(),
              hex, a.getForwardArc());
        require(!front || megamek.common.compute.ComputeArc.isInArc(a.getPosition(), a.getSecondaryFacing(),
              first, a.getForwardArc()), "unsupported primary hex reversal");
        require(!a.getCrew().hasDedicatedGunner() && !a.hasAbility(OptionsConstants.GUNNERY_MULTI_TASKER)
              && !a.hasQuirk(OptionsConstants.QUIRK_POS_MULTI_TRAC), "unsupported secondary modifier");
        var rules = Game.rulesManager.getRulesTarget();
        return Math.addExact(base, front ? rules.getSecondaryTargetModifier() : rules.getSecondaryArcModifier());
    }
}
