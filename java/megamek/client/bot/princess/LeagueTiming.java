package megamek.client.bot.princess;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;
import java.util.StringJoiner;

import megamek.common.game.Game;
import megamek.common.turns.SpecificEntityTurn;

/** Decision times of the local client. They never enter a request. */
final class LeagueTiming {
    private static final Set<String> NATIVE_KINDS = Set.of("FOCUS", "ACT", "MOVE", "FIRE", "PHYS");
    private static final ThreadLocal<Capture> ACTIVE = new ThreadLocal<>();

    private record Turn(int round, String phase, int slot, int player) {}
    private record Exchange(String kind, long start, long end) {}

    private static final class Capture {
        final Turn turn;
        final String kind;
        final int forcedActor;
        final long ready;
        Thread worker;
        final List<Long> attempts = new ArrayList<>();
        final List<Exchange> exchanges = new ArrayList<>();

        Capture(Turn turn, String kind, int forcedActor, long ready) {
            this.turn = turn;
            this.kind = kind;
            this.forcedActor = forcedActor;
            this.ready = ready;
        }
    }

    @FunctionalInterface
    interface Observation extends AutoCloseable {
        @Override
        void close();
    }

    private static final Observation NONE = () -> {};

    private final Path journal;
    private final long origin = System.nanoTime();
    private Turn lastReady;
    private Capture pending;
    private boolean failed;

    LeagueTiming(Path journal, String seat, String role) throws IOException {
        this.journal = journal;
        Files.writeString(journal, "TIMING1\t" + seat + "\t" + role + "\n", StandardOpenOption.CREATE_NEW);
    }

    synchronized void turnReady(Game game, int index, int player, long now) {
        var phase = game.getPhase();
        String kind = phase.isMovement() ? "MOVE" : phase.isFiring() ? "FIRE" : phase.isPhysical() ? "PHYS" : null;
        var turns = game.getTurnsList();
        if (kind == null || phase.isSimultaneous(game) || index < 0 || index >= turns.size()) {
            return;
        }
        var turn = turns.get(index);
        if (turn.playerId() != player) {
            return;
        }
        if (turn instanceof SpecificEntityTurn forced) {
            String slotKind = phase.isMovement() && turn.isMultiTurn() ? "WINDOW" : "FORCED";
            ready(new Turn(game.getCurrentRound(), kind, index, player), slotKind, forced.getEntityNum(), now);
        } else {
            ready(new Turn(game.getCurrentRound(), kind, index, player), "OPEN", -1, now);
        }
    }

    private void ready(Turn turn, String kind, int forcedActor, long now) {
        if (turn.equals(lastReady)) {
            return;
        }
        if (pending != null) {
            fault();
        }
        lastReady = turn;
        pending = new Capture(turn, kind, forcedActor, now);
    }

    synchronized Observation attempt(String phase) {
        long now = System.nanoTime();
        // calculateMoveTurn can call continueMovementFor in the same attempt.
        if (ACTIVE.get() != null || pending == null || !pending.turn.phase().equals(phase)) {
            return NONE;
        }
        pending.worker = Thread.currentThread();
        pending.attempts.add(now);
        ACTIVE.set(pending);
        return ACTIVE::remove;
    }

    static Observation exchange(String request) {
        long start = System.nanoTime();
        var capture = ACTIVE.get();
        if (capture == null) {
            return NONE;
        }
        int end = request.indexOf('\t', 5);
        String kind = request.startsWith("BOT2\t") && end >= 0 ? request.substring(5, end) : "?";
        String label = NATIVE_KINDS.contains(kind) ? kind : "?";
        return () -> capture.exchanges.add(new Exchange(label, start, System.nanoTime()));
    }

    synchronized void prepared(LeagueEvidence.Order order, long now) {
        var turn = new Turn(order.round(), order.phase(), order.slot(), order.player());
        var capture = pending;
        if (capture == null || !capture.turn.equals(turn) || capture.worker != Thread.currentThread()
                || (capture.forcedActor >= 0 && capture.forcedActor != order.actor())) {
            fault();
            return;
        }
        pending = null;
        var attempts = new StringJoiner(",");
        capture.attempts.forEach(start -> attempts.add(Long.toString(start - origin)));
        var exchanges = new StringJoiner(",").setEmptyValue("-");
        capture.exchanges.forEach(span -> exchanges.add(span.kind() + ":" + (span.start() - origin)
                + ":" + (span.end() - origin)));
        write("TIMED\t" + order.row() + "\t" + capture.kind + "\t" + (capture.ready - origin)
                + "\t" + (now - origin) + "\t" + attempts + "\t" + exchanges);
    }

    private void fault() {
        write("FAULT");
        failed = true;
    }

    private void write(String line) {
        if (!failed) {
            try {
                Files.writeString(journal, line + "\n", StandardOpenOption.APPEND);
            } catch (IOException error) {
                // Without these rows the timing is incomplete, but the order stands.
                failed = true;
            }
        }
    }
}
