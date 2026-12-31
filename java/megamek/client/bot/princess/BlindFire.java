package megamek.client.bot.princess;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Map;
import java.util.WeakHashMap;

import megamek.common.actions.EntityAction;
import megamek.common.game.Game;
import megamek.common.game.GameTurn;
import megamek.common.options.OptionsConstants;
import megamek.common.units.Entity;
import megamek.common.units.Mek;

/** A simultaneous turn belongs to a player. The global index can change
 * during calculation, or stay unchanged after an accepted order. */
public final class BlindFire {
    private BlindFire() {}

    // Separate queues for each Game, including two bots sharing a JVM. A
    // reconnect or aborted phase discards pending evidence instead of releasing it.
    private static final Map<Game,ArrayList<Runnable>> held = new WeakHashMap<>();
    static boolean resolved(megamek.common.enums.GamePhase phase) {
        return phase.isReport() || phase.isPhysical() || phase == megamek.common.enums.GamePhase.END;
    }

    public static boolean privatePhase(Game g) {
        return g != null && g.getPhase().isFiring()
              && g.getOptions().booleanOption(OptionsConstants.INIT_SIMULTANEOUS_FIRING);
    }

    public static void after(Game g, Runnable release) {
        synchronized (held) {
            if (privatePhase(g)) {
                held.computeIfAbsent(g, unused -> new ArrayList<>()).add(release);
                return;
            }
        }
        release.run();
    }

    static void release(Game game, boolean resolved) {
        ArrayList<Runnable> rows;
        synchronized (held) { rows = held.remove(game); }
        if (resolved && rows != null) rows.forEach(Runnable::run);
    }

    static boolean enabled(Game g) {
        return g.getOptions().booleanOption(OptionsConstants.INIT_SIMULTANEOUS_FIRING)
              && !g.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND);
    }

    public static boolean active(Game g) {
        return g != null && g.getPhase().isFiring() && supported(g);
    }

    public static int remaining(Game g, int owner) {
        var turns = g.getTurnsList();
        int count = 0;
        for (int j = Math.max(0, g.getTurnIndex()); j < turns.size(); j++) {
            if (turns.get(j).playerId() == owner) count++;
        }
        return count;
    }

    static boolean supported(Game g) {
        if (!enabled(g)) return false;
        if (FieldOrders.enabled()) return true;
        if (g.getOptions().booleanOption(OptionsConstants.RPG_INDIVIDUAL_INITIATIVE)) return false;
        var seats = WirePhase.seats(g);
        return seats.size() == 2 && seats.getFirst().isEnemyOf(seats.getLast());
    }

    static boolean eligible(Game g, Entity actor) {
        var t = turn(g, actor.getOwnerId());
        return t != null && t.isValid(actor.getOwnerId(), actor, g);
    }

    static GameTurn turn(Game g, int owner) {
        return active(g) || KitCapabilities.optionsTail() && g.getPhase().isSimultaneous(g)
              ? g.getTurnForPlayer(owner) : g.getTurn();
    }

    static Map<Integer,Integer> roster(Game g) {
        var ids = new java.util.HashMap<Integer,Integer>();
        for (var e : g.getEntitiesVector()) ids.put(e.getId(), e.getOwnerId());
        return ids;
    }

    record Ticket(Game game, int owner, int round, Object reports, int slots,
                  Map<Integer,Integer> roster, java.util.List<Entity> pool) {
        boolean valid() {
            return active(game) && game.getCurrentRound() == round && game.getAllReports() == reports
                  && remaining(game, owner) == slots && roster.equals(BlindFire.roster(game))
                  && pool.stream().allMatch(e -> game.getEntity(e.getId()) == e && eligible(game,e));
        }
        void verify() {
            if (!valid()) throw new Stale();
        }
    }

    static final class Stale extends RuntimeException {}
    static Ticket ticket(Game g, Entity hint, java.util.List<Entity> pool) {
        if (!active(g)) return null;
        int owner = hint.getOwnerId();
        return new Ticket(g, owner, g.getCurrentRound(), g.getAllReports(), remaining(g, owner),
              roster(g), java.util.List.copyOf(pool));
    }

    static boolean current(Game g, Entity actor, GameTurn turn, int index) {
        if (!active(g)) return turn == g.getTurn() && index == g.getTurnIndex();
        Start s = start(g,actor);
        long left = g.getEntitiesVector().stream().filter(e -> e.getOwnerId() == s.owner && !e.isDone()
              && e.isEligibleForFiring()).count();
        // The server may give a unit that is no Mek no turn though it looks fit to fire, a squad thrown off a Mek for one.
        long turns = remaining(g, s.owner);
        return (MixedUnits.active(g) ? left >= turns : left == turns) && s.roster.equals(roster(g))
              && g.getEntity(actor.getId()) == actor && eligible(g, actor);
    }

    static ArrayList<EntityAction> actions(Game g, Entity actor) {
        var list = MixedUnits.ordinaryActions(g);
        if (active(g)) list.removeIf(a -> {
            var by = g.getEntity(a.getEntityId());
            return by == null || by.getOwnerId() != actor.getOwnerId();
        });
        return list;
    }

    // Capture before the first TURN event can start a calculation. Even when
    // attack packets are private, entity updates can reveal modes and twists.
    private record Start(int round, int owner, String policy, int loser, String body, Map<Integer,Integer> roster, Game mixedView) {}
    private static final Map<Game, Start> starts = new WeakHashMap<>();

    static synchronized void reset(Game g) { starts.remove(g); }

    static synchronized void begin(Game g, int owner, String policy) {
        if (!active(g) || starts.containsKey(g) || !supported(g) || g.getActions().hasMoreElements()) return;
        // Every client owns its own Game. For an arbitrary deal there is no
        // single opposing player or initiative loser. Freeze a detached rules
        // view and ask only about this seat's actual slots and legal offers.
        if (FieldOrders.firingMenu(g)) {
            starts.put(g, new Start(g.getCurrentRound(), owner, policy, -1, "", roster(g), MixedFire.copy(g, owner)));
            return;
        }
        var actor = g.getEntitiesVector().stream().filter(e -> e.getOwnerId() == owner
              && MixedUnits.commanded(e) && e.isDeployed() && !e.isOffBoard() && !e.isDestroyed()
              && e.getPosition() != null).findFirst().orElse(null);
        if (actor == null) {
            // A squad or vehicle still needs a private board after its last Mek falls.
            if (SquadOrders.beside(g, owner) || MixedUnits.active(g) && GroundVehicles.owned(g, owner)) starts.put(g, new Start(g.getCurrentRound(), owner, policy,
                  -1, "", roster(g), MixedFire.copy(g, owner)));
            return;
        }
        var seats = WirePhase.seats(g).stream().sorted(java.util.Comparator.comparingInt(p -> p.getTeam())).toList();
        if (seats.size() != 2) return;
        var a = g.getTeamForPlayer(seats.getFirst()).getInitiative();
        var b = g.getTeamForPlayer(seats.getLast()).getInitiative();
        if (a == null || b == null || a.size() == 0 || b.size() == 0 || a.compareTo(b) == 0) return;
        String frame = BotWire.snapshot(g, actor, "FIRE", policy).toString();
        // Without teams Sides maps the acting player to zero, even in seat two.
        int loser = a.compareTo(b) < 0 ? 0 : 1;
        if (!Sides.two(g) && seats.getLast().getId() == owner) loser = 1 - loser;
        starts.put(g, new Start(g.getCurrentRound(), owner, policy, loser, frame, roster(g),
              MixedUnits.active(g) ? MixedFire.copy(g, owner) : null));
    }

    private static synchronized Start start(Game g, Entity actor) {
        Start s = starts.get(g);
        if (s == null || s.round != g.getCurrentRound() || s.owner != actor.getOwnerId())
            throw new IllegalArgumentException("missing private firing start");
        return s;
    }

    static Game mixedView(Game game, Entity actor) {
        var view = start(game, actor).mixedView();
        if (view == null) throw new IllegalArgumentException("missing mixed phase start");
        return view;
    }

    static StringBuilder snapshot(Game g, Entity actor, String policy) {
        if (!active(g)) return BotWire.snapshot(g, actor, "FIRE", policy);
        Start s = start(g, actor);
        if (!s.policy.equals(policy)) throw new IllegalArgumentException("changed firing policy");
        int end = s.body.indexOf('\n');
        String[] head = s.body.substring(0, end).split("\t");
        head[4] = Integer.toString(actor.getId());
        var body = new StringBuilder(String.join("\t", head)).append(s.body, end, s.body.length());
        Wire6.currentArrows(body, g, actor);
        return body;
    }

    static String phase(Game g, Entity actor, long session, int observer) {
        var s = start(g, actor);
        if (!eligible(g, actor)) throw new IllegalArgumentException("inactive private turn");
        int[] used = {0, 0};
        // Count actual DECL rows, including own passes. Never count enemy done flags.
        used[observer] = (int) BotWire.declRows(g, actor).lines().filter(line -> line.startsWith("DECL\t")).count();
        return session + "," + s.round + "," + observer + "," + s.loser + "," + used[0] + "," + used[1];
    }
}
