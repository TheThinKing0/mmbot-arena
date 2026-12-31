package megamek.client.bot.princess;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import megamek.common.game.Game;
import megamek.common.game.GameTurn;
import megamek.common.turns.*;
import megamek.common.units.Entity;
import megamek.common.units.EntityClassTurn;
import megamek.common.units.Mek;

/** A matching between unspent units and remaining slots. Slot zero is the actor's actual turn. */
final class MixedTurns {
    private MixedTurns() {}

    static boolean special(GameTurn t) {
        return t instanceof UnloadStrandedTurn || t instanceof TriggerAPPodTurn
              || t instanceof TriggerBPodTurn || t instanceof CounterGrappleTurn;
    }

    // Augment along an alternating path. No temporary changes to Game or entity.done.
    private static boolean place(int slot, long[] edges, int[] owner, boolean[] seen, long excluded) {
        long candidates = edges[slot] & ~excluded;
        while (candidates != 0) {
            int u = Long.numberOfTrailingZeros(candidates);
            candidates &= candidates - 1;
            if (seen[u]) continue;
            seen[u] = true;
            if (owner[u] < 0 || place(owner[u], edges, owner, seen, excluded)) {
                owner[u] = slot;
                return true;
            }
        }
        return false;
    }

    static int[] assignment(long[] edges, int count, long excluded, int start) {
        int[] owner = new int[count];
        Arrays.fill(owner, -1);
        boolean[] seen = new boolean[count];
        // Fill the most constrained slots first, including when a stale turn has become empty.
        for (int width = 1; width <= count; width++) {
            for (int i = start; i < edges.length; i++) {
                if (Long.bitCount(edges[i]) != width) continue;
                Arrays.fill(seen, false);
                place(i, edges, owner, seen, excluded);
            }
        }
        return owner;
    }

    static long free(long[] edges, int count) {
        if (edges.length == 0) return 0;
        long possible = edges[0], best = 0;
        int most = -1;
        while (possible != 0) {
            long current = Long.lowestOneBit(possible);
            possible ^= current;
            int matched = 0;
            for (int slot : assignment(edges, count, current, 1)) if (slot >= 0) matched++;
            if (matched > most) {
                best = current;
                most = matched;
            } else if (matched == most) best |= current;
        }
        return best;
    }

    static boolean takes(Game game, Entity unit) {
        var phase = game.getPhase();
        // Fixed still owes deployment for its own hidden units.
        if (!MixedUnits.live(unit) || unit.isHidden() && !(KitCapabilities.optionsTail() && phase.isDeployment())) return false;
        if (phase.isDeployment()) return unit.shouldDeploy(game.getRoundCount()) && !unit.isDeployed();
        if (phase.isMovement()) return unit.isDeployed() && unit.getPosition() != null
              || unit instanceof Mek && BotWire.waiting(game, unit) || FieldOrders.entering(game, unit);
        return unit.isEligibleFor(phase) && !unit.isShutDown() && !unit.getCrew().isUnconscious();
    }

    static boolean fits(GameTurn turn, Entity unit) {
        if (special(turn) || turn.playerId() != unit.getOwnerId()) return false;
        if (turn instanceof SpecificEntityTurn one) return one.getEntityNum() == unit.getId();
        return !(turn instanceof EntityClassTurn byClass)
              || byClass.isValidClass(EntityClassTurn.getClassCode(unit));
    }

    private record Pool(List<Entity> units, List<Integer> slots, long[] edges) {
        static Pool of(Game game, int player, int from, Entity observer) {
            var units = game.getEntitiesVector().stream()
                  .filter(u -> u.getOwnerId() == player && !u.isDone() && takes(game, u))
                  .filter(u -> observer == null || !u.isEnemyOf(observer) || MixedUnits.visible(game, u, observer))
                  .sorted(java.util.Comparator.comparingInt(Entity::getId)).toList();
            // The Meks first if there are more units than bits.
            if (units.size() > Long.SIZE) units = units.stream()
                  .sorted(java.util.Comparator.comparing((Entity u) -> !MixedUnits.roster(u))).limit(Long.SIZE).toList();
            var turns = game.getTurnsList();
            var slots = new ArrayList<Integer>();
            for (int i = from; i < turns.size(); i++) {
                var turn = turns.get(i);
                if (!special(turn) && turn.playerId() == player) slots.add(i);
            }
            long[] edges = new long[slots.size()];
            for (int i = 0; i < slots.size(); i++) {
                var turn = turns.get(slots.get(i));
                for (int u = 0; u < units.size(); u++) {
                    var unit = units.get(u);
                    if (fits(turn, unit) && (i > 0 || turn.isValid(player, unit, game))) edges[i] |= 1L << u;
                }
            }
            return new Pool(units, slots, edges);
        }

        /** Marks the slots that this player's Meks are expected to take. Every Mek that can have a turn gets one. No other unit loses
         *  one for it unless there are too few. */
        void project(boolean[] keep, Entity actor, When when) {
            long fixed = 0;
            if (actor != null) {
                int index = units.indexOf(actor);
                if (index < 0 || slots.isEmpty() || (free(edges, units.size()) & (1L << index)) == 0)
                    throw new IllegalArgumentException("actor reserved for a later slot");
                fixed = 1L << index;
                keep[slots.getFirst()] = MixedUnits.roster(actor);
            }
            long meks = 0, others = 0;
            for (int u = 0; u < units.size(); u++) {
                if ((fixed & 1L << u) != 0) continue;
                if (moves(units.get(u))) meks |= 1L << u;
                else others |= 1L << u;
            }
            var mine = share(edges, units.size(), meks, others, when, actor == null ? 0 : 1);
            for (int i = 0; i < mine.length; i++) if (mine[i]) keep[slots.get(i)] = true;
        }

        private static boolean moves(Entity unit) {
            return MixedUnits.roster(unit) && !(unit.getGame().getPhase().isMovement() && unit.isImmobile());
        }

    }

    /** The slots from `start` on that the Meks take. `edges` holds the units that may use each slot. */
    static boolean[] share(long[] edges, int count, long meks, long others, When when, int start) {
        var mine = new boolean[edges.length];
        var all = new boolean[edges.length];
        for (int i = start; i < all.length; i++) all[i] = true;
        int most = size(edges, count, all, meks), total = size(edges, count, all, meks | others), taken = 0;
        var left = edges.clone();
        for (int i : order(when, start, all.length, most)) {
            if (taken == most) break;
            mine[i] = true;
            left[i] &= meks;
            // A matching that fills these slots with Meks and one with all the turns can be joined into one that does both.
            if (size(left, count, mine, meks) == taken + 1 && size(left, count, all, meks) == most
                  && size(left, count, all, meks | others) == total) taken++;
            else {
                mine[i] = false;
                left[i] = edges[i];
            }
        }
        return mine;
    }

    /** How many of the units `who` can have a turn among the slots `in`. */
    static int size(long[] edges, int count, boolean[] in, long who) {
        var some = new long[edges.length];
        for (int i = 0; i < some.length; i++) some[i] = in[i] ? edges[i] & who : 0;
        int matched = 0;
        for (int slot : assignment(some, count, 0, 0)) if (slot >= 0) matched++;
        return matched;
    }

    private static List<Integer> order(When when, int from, int to, int meks) {
        var all = new ArrayList<Integer>();
        if (when == When.SPREAD) {
            for (int k = 0; k < meks; k++) all.add(from + (2 * k + 1) * (to - from) / (2 * meks));
        }
        for (int i = from; i < to; i++) if (!all.contains(i)) all.add(i);
        return when == When.LATE ? all.reversed() : all;
    }

    /** Which of a player's slots its Meks are expected to take: the first, the last, or, for an enemy whose order nobody knows, slots
     *  spread evenly. */
    enum When { EARLY, LATE, SPREAD }

    static Entity first(Game game, GameTurn turn) {
        if (!MixedUnits.active(game)) return game.getFirstEntity(turn);
        if (turn == null || special(turn)) return null;
        return game.getEntitiesVector().stream().filter(e -> turn.isValid(e.getOwnerId(), e, game)
              && available(game, e)).findFirst().orElse(null);
    }

    static boolean available(Game game, Entity unit) {
        if (!MixedUnits.active(game)) return true;
        var turn = BlindFire.turn(game, unit.getOwnerId());
        if (turn == null || special(turn)) return false;
        int from = Math.max(0, game.getTurnIndex());
        if (BlindFire.active(game) || KitCapabilities.optionsTail() && game.getPhase().isSimultaneous(game)) {
            var list = game.getTurnsList();
            while (from < list.size() && list.get(from) != turn) from++;
        }
        if (FieldOrders.large(game)) return FieldOrders.available(game, unit, from, turn);
        var pool = Pool.of(game, unit.getOwnerId(), from, unit);
        int index = pool.units.indexOf(unit);
        return index >= 0 && (free(pool.edges, pool.units.size()) & (1L << index)) != 0;
    }

    static void future(Game game, Entity actor, boolean[] keep) {
        future(game, actor, actor, When.EARLY, keep);
    }

    /** The Meks' slots from the present turn on, which `actor` takes, as `observer` may know them. */
    static void future(Game game, Entity actor, Entity observer, When own, boolean[] keep) {
        int from = Math.max(0, game.getTurnIndex());
        var owners = new java.util.HashSet<Integer>();
        for (int i = from; i < keep.length; i++) {
            var t = game.getTurnsList().get(i);
            if (special(t) || !owners.add(t.playerId())) continue;
            var player = game.getPlayer(t.playerId());
            boolean enemy = game.getPhase().isMovement() && observer != null && player != null && player.isEnemyOf(observer.getOwner());
            Pool.of(game, t.playerId(), from, observer).project(keep, actor != null && actor.getOwnerId() == t.playerId() ? actor : null,
                  enemy ? When.SPREAD : own);
        }
    }
}
