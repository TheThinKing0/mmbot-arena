package megamek.client.bot.princess;

import java.io.IOException;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.DigestInputStream;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.HexFormat;
import java.util.Map;
import java.util.Set;

/** The bot that the current thread's request belongs to, so that several bots can play in one JVM. */
final class LeagueSeat {
    private static final Set<String> PHASES = Set.of("FOCUS", "ACT", "MOVE", "MOVE-ACTOR", "FIRE", "FIRE-POOL", "PHYS");

    /** SHA-256 of each bot program this build accepts. */
    static final Map<String, String> VERIFIED_EXE_SHA256 = Map.of(
          "queen", "c37e27fec707774932b8c3b7123cec2b2c8e173e2efb36220b94c6d5af6a80dc",
          "council", "68df68050807b4ffed99d5313297297ba0d1e6d94c3386c5bdb48c59a11b770a"
    );

    private static final ThreadLocal<UnifiedNativeBot> CURRENT = new ThreadLocal<>();

    static final class Refusal extends Error {
        Refusal(String message) {
            super(message);
        }

        Refusal(String message, Throwable cause) {
            super(message, cause);
        }
    }

    static final class Scope implements AutoCloseable {
        private final UnifiedNativeBot previous;
        private boolean closed;

        private Scope(UnifiedNativeBot previous) {
            this.previous = previous;
        }

        @Override
        public void close() {
            if (closed) {
                return;
            }
            closed = true;
            if (previous == null) {
                CURRENT.remove();
            } else {
                CURRENT.set(previous);
            }
        }
    }

    private LeagueSeat() {
    }

    static Scope bind(UnifiedNativeBot bot) {
        if (bot == null) {
            throw new Refusal("Cannot bind a null native bot.");
        }
        UnifiedNativeBot previous = CURRENT.get();
        CURRENT.set(bot);
        return new Scope(previous);
    }

    static UnifiedNativeBot current() {
        UnifiedNativeBot active = CURRENT.get();
        if (active == null) {
            throw new Refusal("No native bot is bound on this thread.");
        }
        return active;
    }

    static String sha256(Path file) {
        if (file == null || !Files.isRegularFile(file)) {
            throw new Refusal("Native executable does not exist: " + file);
        }
        try (var in = new DigestInputStream(Files.newInputStream(file), MessageDigest.getInstance("SHA-256"))) {
            in.transferTo(OutputStream.nullOutputStream());
            return HexFormat.of().formatHex(in.getMessageDigest().digest());
        } catch (NoSuchAlgorithmException | IOException failure) {
            throw new Refusal("The native executable could not be hashed: " + file, failure);
        }
    }

    static String verifyExecutable(String role, Path nativeExe) {
        String expected = VERIFIED_EXE_SHA256.get(role);
        if (expected == null || !BotWire.handles(role) || nativeExe == null || !nativeExe.isAbsolute()) {
            throw new Refusal("Unreviewed native bot role or path: " + role);
        }
        String actual = sha256(nativeExe);
        if (!expected.equalsIgnoreCase(actual)) {
            throw new Refusal("SHA-256 mismatch for native role '" + role + "': expected " + expected
                  + ", got " + actual + " (" + nativeExe + ")");
        }
        return actual;
    }

    static String policy(Princess bot) {
        UnifiedNativeBot active = current();
        if (active != bot) {
            throw new Refusal("Foreign native client bound on current thread.");
        }
        return active.nativeRole();
    }

    static String executable() {
        return current().verifiedExecutable().toString();
    }

    static String seed() {
        return "SEED\t" + current().planningSeed() + "\n";
    }

    static void requireAccepted(Princess bot, String phase, boolean accepted, String why) {
        UnifiedNativeBot active = current();
        if (active != bot) {
            throw new Refusal("Foreign native client bound on current thread.");
        }
        if (accepted && "PHYS".equals(phase) && "matched accepted echo".equals(why)) {
            active.acknowledgePhysicalEcho();
            return;
        }
        if (!PHASES.contains(phase) || !accepted) {
            throw new Refusal("Native decision refused in " + phase + ": " + why);
        }
    }
}
