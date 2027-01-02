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
    static synchronized void release(Game game) { sessions.remove(game); }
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
        if (BlindFire.active(g)) return BlindFire.phase(g, actor, session(g), team(g, actor.getOwnerId(), actor));
        var turns = g.getTurnsList();
        int idx = g.getTurnIndex();
        require(g.getPhase().isFiring() && !g.getPhase().isSimultaneous(g)
              && !g.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND)
              && idx >= 0 && idx < turns.size(), "inactive public firing turn");
        int observer = team(g, actor.getOwnerId(), actor);
        require(turns.get(idx).playerId() == actor.getOwnerId(), "wrong actor seat");
        if (MixedUnits.active(g)) {
            var projected = MixedUnits.turns(g);
            var prior = projected.players().subList(0, projected.index());
            long ours = prior.stream().filter(p -> Sides.of(g, p, actor) == 0).count();
            return session(g) + "," + g.getCurrentRound() + ",0," + Sides.of(g, projected.players().getFirst(), actor)
                  + "," + ours + "," + (prior.size() - ours);
        }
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
            if (!tag.missed && tag.target instanceof megamek.common.units.Mek
                  && g.getEntity(tag.attackerId) instanceof megamek.common.units.Mek by
                  && MixedUnits.publicMek(g, by, actor) && MixedUnits.publicMek(g, (Entity) tag.target, actor)
                  && !Sides.among(actor, by, (Entity) tag.target)) {
                b.append("TAGGED\t").append(tag.attackerId).append('\t').append(tag.target.getId()).append('\n');
            }
        }
        var actions = BlindFire.actions(g, actor);
        var missing = Wire6.missingPrimaries(g, actor, actions);
        var spotters = new HashSet<Integer>();
        for (var ea : actions) {
            if (MixedUnits.active(g) && (Guests.is(g.getEntity(ea.getEntityId()))
                  || !MixedUnits.publicMek(g, g.getEntity(ea.getEntityId()), actor))) continue;
            if (ea instanceof SpotAction spot && spotters.add(spot.getEntityId())) {
                b.append(Wire6.spotRow(g, actor, spot));
            }
            if (!(ea instanceof WeaponAttackAction shot)) continue;
            Entity a = g.getEntity(shot.getEntityId());
            if (missing.contains(shot.getEntityId()) || !Wire6.privateBin(actor, a, shot)) continue;
            // Shots of the own side only, by weapon and bin slot.
            if (MixedUnits.active(g) && shot.getTargetType() == megamek.common.units.Targetable.TYPE_ENTITY
                  && !MixedUnits.publicMek(g, g.getEntity(shot.getTargetId()), actor)) continue;
            if (shot.getAmmoId() < 0) continue;
            require(shot.getAmmoCarrier() == a.getId()
                  || Wire6.artilleryEnabled() && shot.getAmmoCarrier() == WeaponAttackAction.UNASSIGNED
                        && a.getAmmo(shot.getAmmoId()) != null
                        && a.getAmmo(shot.getAmmoId()).getEntity() == a, "external ammo carrier");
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
     *  one (Core p.64). The actor already has its torso twist. A dedicated gunner has up to three primary targets (Core p.236). */
    static int secondTarget(Entity a, Entity target, List<Entity> targets, int n) {
        if (a.getCrew().hasDedicatedGunner()) return n;
        java.util.function.Predicate<Entity> front = t -> t != null && megamek.common.compute.ComputeArc.isInPrimaryArc(a, t);
        if (targets.stream().distinct().count() < 2
              || target == targets.stream().filter(front).findFirst().orElse(targets.getFirst())) return n;
        var rules = Game.rulesManager.getRulesTarget();
        return Math.addExact(n, front.test(target) ? rules.getSecondaryTargetModifier() : rules.getSecondaryArcModifier());
    }

    // The first unit target is the primary one. The secondary modifier is worked out without changing the client game.
    static int hexNumber(Game g, Entity a, WeaponAttackAction shot, List<EntityAction> prior) {
        int base = shot.toHit(g).getValue();
        if (base > 12 || base == megamek.common.rolls.TargetRoll.AUTOMATIC_SUCCESS) return base;
        if (!"0".equals(System.getenv("BOT_CORE_MULTI"))) {
            var extra = megamek.common.compute.Compute.getSecondaryTargetMod(g, a, shot.getTarget(g),
                  Collections.enumeration(prior));
            if (extra == null) return base;
            int mod = extra.getValue();
            return mod >= megamek.common.rolls.TargetRoll.AUTOMATIC_FAIL
                  || mod == megamek.common.rolls.TargetRoll.CHECK_FALSE ? mod : Math.addExact(base, mod);
        }
        Entity first = null;
        for (var action : prior) {
            if (action instanceof WeaponAttackAction w && w.getTargetType() == megamek.common.units.Targetable.TYPE_ENTITY) {
                require(first == null || first.getId() == w.getTargetId(), "multiple unit targets plus hex");
                first = g.getEntity(w.getTargetId());
            }
        }
        if (first == null || a.getCrew().hasDedicatedGunner()) return base;
        var hex = shot.getTarget(g);
        boolean front = megamek.common.compute.ComputeArc.isInPrimaryArc(a, hex);
        require(!front || megamek.common.compute.ComputeArc.isInPrimaryArc(a, first), "unsupported primary hex reversal");
        require(!a.getCrew().hasDedicatedGunner() && !a.hasAbility(OptionsConstants.GUNNERY_MULTI_TASKER)
              && !a.hasQuirk(OptionsConstants.QUIRK_POS_MULTI_TRAC), "unsupported secondary modifier");
        var rules = Game.rulesManager.getRulesTarget();
        return Math.addExact(base, front ? rules.getSecondaryTargetModifier() : rules.getSecondaryArcModifier());
    }
}
