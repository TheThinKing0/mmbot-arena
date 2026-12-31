package megamek.client.bot.princess;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.TimeUnit;
import megamek.common.rules.core.CoreKitRules;

/** The generator pins the expected profile independently of the server resource. */
public final class KitCapabilities {
    private static final String EXPECTED = "KIT1;all;no_limits megamek.bots.noLimits BOT_NO_LIMITS 0;windows megamek.bots.tacticalWindows - 0;mixed_flip megamek.bots.mixedFlip BOT_MIXED_FLIP 0;sideslip megamek.bots.sideslip BOT_SIDESLIP 0;vehicles megamek.bots.groundVehicles - 0;squads megamek.bots.battleArmor - 0;rides megamek.bots.battleArmorRides - 0;bridges BOT_BRIDGES BOT_BRIDGES 0;c3 queen.c3 - 272;mines queen.mines - 16777256;victory BOT_VICTORY BOT_VICTORY 0;objectives BOT_OBJECTIVES BOT_OBJECTIVES 0;arrow BOT_ARROW_SMOKE BOT_ARROW_SMOKE 0;rows BOT_ROWS BOT_ROWS 0;mobile - BOT_AIM_MOBILE 0;stability megamek.bots.stability BOT_STABILITY 0;options_tail megamek.bots.optionsTail - 0";
    private static final String PROFILE = EXPECTED.split(";")[1];
    private static final int KNOWN = Integer.parseInt("16777528");
    private static final int MASK = PROFILE.equals("all") ? KNOWN : 0;

    private KitCapabilities() {}

    public static ProcessBuilder configure(ProcessBuilder builder) {
        for (String key : "BOT_EXPOSURE".split(",")) {
            if (!key.isEmpty()) builder.environment().remove(key);
        }
        builder.environment().put("BOT_KIT_PROFILE", "only:no_limits,windows,mixed_flip,sideslip,vehicles,squads,rides,bridges,c3,mines,victory,objectives,arrow,rows,mobile,stability,options_tail");
        return builder;
    }

    public static boolean enabled(String key) {
        return CoreKitRules.enabled(key);
    }

    // These change the offered wire rows. An old JVM flag must not turn
    // either back on in a deliberately disabled or unmatched profile.
    static boolean mixedFlip() { return PROFILE.equals("all") && EXPECTED.contains(";mixed_flip "); }
    static boolean sideslip() { return PROFILE.equals("all") && EXPECTED.contains(";sideslip "); }
    static boolean stability() { return PROFILE.equals("all") && EXPECTED.contains(";stability "); }

    public static boolean optionsTail() { return PROFILE.equals("all") && EXPECTED.contains(";options_tail "); }

    public static boolean privateSeat(megamek.common.game.Game game) {
        return optionsTail() && game != null && game.getOptions().booleanOption(
              megamek.common.options.OptionsConstants.ADVANCED_DOUBLE_BLIND);
    }

    static int equipment() {
        return MASK != 0 ? MASK : Integer.parseUnsignedInt(System.getenv().getOrDefault("BOT_EQUIPMENT_RULES", "0"));
    }

    public static String verifyServer() {
        requireReceipt("server", CoreKitRules.receipt());
        boolean all = "all".equals(PROFILE);
        String[] entries = EXPECTED.split(";");
        for (int i = 2; i < entries.length; i++) {
            String key = entries[i].split(" ")[1];
            if (!key.equals("-") && enabled(key) != all) {
                throw new IllegalStateException("Kit setting disagrees with profile: " + key);
            }
        }
        for (String key : "megamek.gamegraph.privateLive,megamek.gamegraph.privateMarks,megamek.bots.stepBack".split(",")) {
            if (!key.isEmpty() && enabled(key)) {
                throw new IllegalStateException("Unexpected kit setting: " + key);
            }
        }
        if ((all && !X6.on()) || (equipment() & KNOWN) != MASK) {
            throw new IllegalStateException("Kit equipment settings disagree");
        }
        return EXPECTED;
    }

    static void requireReceipt(String component, String receipt) {
        if (!EXPECTED.equals(receipt)) throw new IllegalStateException("Kit capabilities disagree: " + component);
    }

    public static void verify() throws IOException, InterruptedException {
        verifyServer();
        String directory = System.getProperty("megamek.bots.dir", System.getProperty("queen.native.dir", ""));
        if (directory.isBlank()) throw new IOException("No kit bot directory");
        Path root = Path.of(directory).toRealPath();
        for (String role : LeagueSeat.VERIFIED_EXE_SHA256.keySet()) {
            Path exe = null;
            for (String name : new String[]{"bots/" + role + ".exe", role + ".exe", "bots/" + role, role}) {
                if (Files.isRegularFile(root.resolve(name))) {
                    exe = root.resolve(name).toRealPath();
                    break;
                }
            }
            if (exe == null || !exe.startsWith(root)) throw new IOException("Invalid bot path: " + role);
            LeagueSeat.verifyExecutable(role, exe);
            Process child = configure(new ProcessBuilder(exe.toString(), "--kit-capabilities"))
                  .redirectError(ProcessBuilder.Redirect.DISCARD).start();
            try {
                if (!child.waitFor(15, TimeUnit.SECONDS) || child.exitValue() != 0) {
                    throw new IOException("Kit capability check failed: " + role);
                }
                byte[] reply = child.getInputStream().readNBytes(8192);
                requireReceipt(role, new String(reply, StandardCharsets.UTF_8).strip());
            } finally {
                if (child.isAlive()) child.destroyForcibly();
            }
        }
    }
}
