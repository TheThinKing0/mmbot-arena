package megamek.client.bot.princess;

import java.util.ArrayList;
import java.util.List;

/** The last {@value #CAPACITY} bot decisions, for the Game Log. Never pass names, chat or file paths. */
public final class BotDecisionLog {
    public static final int CAPACITY = 2000;
    private static final int MAX_REASON_LEN = 120;
    private static final int MAX_SUMMARY_LEN = 200;

    private static final Object LOCK = new Object();
    private static final Entry[] BUFFER = new Entry[CAPACITY];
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
            String summary) {}

    public record DrainResult(List<Entry> entries, long cursor) {}

    private BotDecisionLog() {}

    public static void record(
            int round,
            String phase,
            int entityId,
            String botType,
            boolean fallback,
            String reason,
            String summary) {
        try {
            Entry entry = new Entry(
                    0L,
                    round,
                    sanitize(phase, 40),
                    entityId,
                    sanitize(botType, 40),
                    fallback,
                    sanitize(reason, MAX_REASON_LEN),
                    sanitize(summary, MAX_SUMMARY_LEN));
            synchronized (LOCK) {
                long seq = nextSeq++;
                Entry stored = new Entry(
                        seq,
                        entry.round(),
                        entry.phase(),
                        entry.entityId(),
                        entry.botType(),
                        entry.fallback(),
                        entry.reason(),
                        entry.summary());
                int index = (head + size) % CAPACITY;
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
        try {
            synchronized (LOCK) {
                long cursor = lastSeq;
                List<Entry> out = new ArrayList<>();
                for (int i = 0; i < size; i++) {
                    Entry e = BUFFER[(head + i) % CAPACITY];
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
            }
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
