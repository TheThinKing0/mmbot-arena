package megamek.client.bot.princess;

import java.util.ArrayList;
import java.util.List;
import java.util.UUID;
import megamek.common.game.Game;

/** The last {@value #CAPACITY} bot decisions, for the Game Log. Never pass names, chat or file paths. */
public final class BotDecisionLog {
    public static final int CAPACITY = 2000;
    private static final int MAX_REASON_LEN = 120;
    private static final int MAX_SUMMARY_LEN = 200;

    private static final Object LOCK = new Object();
    private static final Entry[] BUFFER = new Entry[CAPACITY];
    private static final java.util.Map<UUID, Integer> recording = new java.util.HashMap<>();
    // The diagnostic ring may wrap while a single phase is in progress. Active recorders have their
    // own outstanding suffix, released once a frame is accepted or the final listener leaves.
    private static final java.util.Map<UUID, java.util.ArrayDeque<Entry>> pending = new java.util.HashMap<>();
    private static final UUID[] matches = new UUID[CAPACITY];

    static void start(UUID id) {
        synchronized (LOCK) {
            recording.merge(id, 1, Integer::sum);
            pending.computeIfAbsent(id, ignored -> new java.util.ArrayDeque<>());
        }
    }

    static void accepted(Game game, long cursor) {
        UUID id = GameLogEvents.key(game);
        synchronized (LOCK) {
            var queue = pending.get(id);
            if (queue == null || recording.getOrDefault(id, 0) != 1) return;
            while (!queue.isEmpty() && queue.getFirst().seq() <= cursor) queue.removeFirst();
        }
    }

    static void stop(UUID id) {
        synchronized (LOCK) {
            if (recording.computeIfPresent(id, (key, count) -> count == 1 ? null : count - 1) != null) return;
            pending.remove(id);
            for (int i = 0; i < CAPACITY; i++) {
                if (id.equals(matches[i])) { BUFFER[i] = null; matches[i] = null; }
            }
        }
    }

    private static int head = 0;
    private static int size = 0;
    private static long nextSeq = 1L;

    public record Entry(
            long seq,
            int round,
            String phase,
            int entityId,
            String botType,
            boolean fallback,
            String reason,
            String summary,
            String decider,
            int turn) {}

    public record DrainResult(List<Entry> entries, long cursor) {}

    private BotDecisionLog() {}

    public static void record(
            Game game,
            int round,
            String phase,
            int entityId,
            String botType,
            boolean fallback,
            String reason,
            String summary) {
        record(game, round, phase, entityId, botType, fallback, reason, summary, "", -1);
    }

    static void order(Game game, int entityId, String botType, String decider, boolean fallback, String reason, String summary) {
        try {
            record(game, game.getCurrentRound(), game.getPhase().name(), entityId, botType, fallback,
                  reason, summary, decider, BlindFire.active(game) && game.getEntity(entityId) != null
                        ? BlindFire.remaining(game, game.getEntity(entityId).getOwnerId()) : game.getTurnIndex());
        } catch (Throwable ignored) { /* Recording must never disturb play. */ }
    }

    // The turn is read now. A volley of simultaneous fire is stored when the phase is resolved.
    private static void record(Game game, int round, String phase, int entityId, String botType,
          boolean fallback, String reason, String summary, String decider, int turn) {
        try {
            if (KitCapabilities.privateSeat(game)) return;
            UUID match = GameLogEvents.key(game);
            BlindFire.after(game, () -> store(match, round, phase, entityId, botType, fallback, reason, summary, decider, turn));
        } catch (Throwable ignored) { /* Recording must never disturb play. */ }
    }

    private static void store(UUID match, int round, String phase, int entityId, String botType,
          boolean fallback, String reason, String summary, String decider, int turn) {
        try {
            synchronized (LOCK) {
                if (!recording.containsKey(match) && !Boolean.getBoolean("megamek.bots.diagnostics")) return;
                Entry stored = new Entry(nextSeq++, round, sanitize(phase, 40), entityId,
                        sanitize(botType, 40), fallback, sanitize(reason, MAX_REASON_LEN),
                        GroundVehicles.orderRow(summary) ? summary : sanitize(summary, MAX_SUMMARY_LEN), decider, turn);
                var queue = pending.get(match);
                if (queue != null) queue.addLast(stored);
                int index = (head + size) % CAPACITY;
                matches[index] = match;
                if (size == CAPACITY) {
                    BUFFER[head] = stored;
                    head = (head + 1) % CAPACITY;
                } else {
                    BUFFER[index] = stored;
                    size++;
                }
            }
        } catch (Throwable ignored) {
            // Recording must never disturb play.
        }
    }

    public static DrainResult drainSince(long lastSeq) {
        return drainSince(null, lastSeq);
    }

    static DrainResult drainSince(Game game, long lastSeq) {
        UUID match = GameLogEvents.key(game);
        try {
            synchronized (LOCK) {
                long cursor = lastSeq;
                List<Entry> out = new ArrayList<>();
                var queue = game == null ? null : pending.get(match);
                if (queue != null) {
                    for (var entry : queue) if (entry.seq() > cursor) {
                        out.add(entry);
                        cursor = entry.seq();
                    }
                    return new DrainResult(List.copyOf(out), cursor);
                }
                for (int i = 0; i < size; i++) {
                    Entry e = BUFFER[(head + i) % CAPACITY];
                    if (game != null && (match == null || !match.equals(matches[(head + i) % CAPACITY]))) continue;
                    if (e != null && e.seq() > lastSeq) {
                        out.add(e);
                        if (e.seq() > cursor) {
                            cursor = e.seq();
                        }
                    }
                }
                return new DrainResult(List.copyOf(out), cursor);
            }
        } catch (Throwable ignored) {
            return new DrainResult(List.of(), lastSeq);
        }
    }

    public static long latestSeq() {
        synchronized (LOCK) {
            return nextSeq - 1L;
        }
    }

    public static void reset() {
        synchronized (LOCK) {
            for (int i = 0; i < CAPACITY; i++) {
                BUFFER[i] = null;
                matches[i] = null;
            }
            pending.values().forEach(java.util.ArrayDeque::clear);
            head = 0;
            size = 0;
            nextSeq = 1L;
        }
    }

    private static String sanitize(String value, int maxLen) {
        if (value == null) {
            return "";
        }
        String cleaned = value.replace('\r', ' ').replace('\n', ' ').replace('\t', ' ').trim();
        if (cleaned.length() > maxLen) {
            return cleaned.substring(0, maxLen);
        }
        return cleaned;
    }
}
