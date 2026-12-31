package megamek.client.bot.princess;

import java.io.*;
import java.nio.file.*;
import java.util.*;
import javax.swing.*;
import megamek.client.bot.*;
import megamek.client.bot.ui.swing.BotGUI;
import megamek.client.ui.clientGUI.ClientGUI;
import megamek.client.ui.clientGUI.MegaMekGUI;
import megamek.common.game.Game;
import megamek.common.util.SerializationHelper;
import megamek.server.Server;
import megamek.server.totalWarfare.TWGameManager;
import static megamek.client.bot.princess.StepBackStore.*;

/** Only the local TW host is registered. No command, packet or remote filename can request a save. */
public final class StepBack {
    private StepBack() {}
    private static final String OPEN = "megamek.stepBack.open";
    private static volatile Point opening;
    private static final Set<BotClient> RESTORED = Collections.synchronizedSet(
          Collections.newSetFromMap(new WeakHashMap<>()));

    /** A restored seat can belong to a team. Count its own remaining firing slots on every turn notification. */
    public static boolean restored(BotClient bot) { return RESTORED.contains(bot); }
    private static volatile Host active;
    private static volatile String problem;

    private static final class Host {
        final Server server;
        final ClientGUI gui;
        volatile GameLogOrigin origin;
        final UUID branch;
        final UUID parent;
        final String title;
        Game last;
        UUID match;
        int round;
        String phase;

        Host(Server server, ClientGUI gui, Point source) {
            this.server = server;
            this.gui = gui;
            Game game = (Game) server.getGame();
            origin = GameLogOrigin.watch(gui.getClient().getGame(), game, source);
            origin.preparingBots = source != null && !source.bots().isEmpty();
            branch = source == null ? null : game.uuid;
            parent = source == null ? null : source.key();
            title = source == null ? "" : "Round " + source.round() + ", " + StepBackPanel.phase(source) + " (" + attempt(source) + ")";
            if (source != null && !KitCapabilities.privateSeat(game)) {
                try {
                    var store = local();
                    if (store.enabled()) server.stepBackCheckpoint(copy -> {
                        var first = new Point(UUID.randomUUID(), branch, title, source.host(), source.bots(),
                              source.round(), source.phase(), System.currentTimeMillis(), source.backup(), parent, source.spots());
                        origin.save(store, copy, first, parent);
                    });
                } catch (IOException | RuntimeException failed) {
                    problem = "The loaded game could not be autosaved.";
                }
            }
        }

        private static long attempt(Point source) {
            try {
                return local().list().stream().filter(p -> source.key().equals(p.parent()))
                      .map(Point::match).distinct().count() + 2;
            } catch (IOException ignored) { return 2; }
        }

        void write(Game game, boolean backup, UUID protect) throws IOException {
            // A checkpoint serializes the host's entire game, including unseen units.
            if (KitCapabilities.privateSeat(game)) {
                if (backup) throw new IOException("Saving is off");
                return;
            }
            var store = local();
            if (!store.enabled()) {
                if (backup) throw new IOException("Turn on local saves first");
                return;
            }
            String next = game.getPhase().name();
            if (!backup && last == game && game.uuid.equals(match) &&
                  game.getCurrentRound() == round && next.equals(phase)) return;
            var player = game.getPlayer(gui.getClient().getLocalPlayerNumber());
            if (player == null || player.isBot()) throw new IOException("Local player unavailable");
            String name = game.uuid.equals(branch) ? title : "Game";
            var point = new Point(UUID.randomUUID(), game.uuid, name, player.getName(),
                  seats(game, gui.getLocalBots()), game.getCurrentRound(), next, System.currentTimeMillis(), backup,
                  game.uuid.equals(branch) ? parent : null, spots(game));
            origin.save(store, game, point, protect);
            if (!backup) {
                last = game;
                match = game.uuid;
                round = point.round();
                phase = next;
            }
            problem = null;
        }
    }

    static List<Seat> seats(Game game, Map<String, ?> bots) {
        List<Seat> result = new ArrayList<>();
        for (var player : game.getPlayersList()) {
            String name = player.getName();
            if (!player.isBot()) continue;
            // Local changes can be newer than the settings packet on the server.
            if (bots.get(name) instanceof BotClient bot) {
                result.add(new Seat(name, bot.getAIType(), bot instanceof UnifiedNativeBot n && n.isManualDeploy(),
                      SerializationHelper.getSaveGameXStream().toXML(bot.getBehaviorSettings())));
            } else {
                result.add(new Seat(name, game.getBotTypes().get(name), false, null));
            }
        }
        return result;
    }

    /** TW calls this under the packet lock, after the first turn has been assigned. */
    public static void phase(TWGameManager manager) {
        Host host = active;
        if (host == null || host.server.getGameManager() != manager) return;
        Game g = manager.getGame();
        if ((!g.getPhase().isMovement() && !g.getPhase().isFiring()) || g.getTurn() == null) return;
        try { host.write(g, false, null); }
        catch (RuntimeException | IOException badSave) { problem = "The last autosave failed."; }
    }

    public static boolean openingBranch() { return opening != null; }

    /** A normal saved game has no trusted local log receipt. Never infer one from a name or game UUID. */
    public static void hostLoaded(Server server, Object loaded) {
        if (!(loaded instanceof Game game)) return;
        GameLogOrigin.markLoaded(game);
        Host host = active;
        if (host != null && host.server == server)
            host.origin = GameLogOrigin.watch(host.gui.getClient().getGame(), game, null);
    }

    public static void loaded(Game copy) {
        copy.uuid = UUID.randomUUID(); // The serialized building sight seed stays unchanged.
        restoreSpots(copy, opening.spots());
    }

    public static void mainMenu(JFrame frame, MegaMekGUI menu) {
        if (!KitCapabilities.enabled("megamek.bots.stepBack")) return;
        StepBackPanel.install(frame, null);
        String key = System.clearProperty(OPEN);
        if (key == null) return;
        SwingUtilities.invokeLater(() -> {
            try {
                var store = local();
                UUID id = UUID.fromString(key);
                opening = store.read(id);
                menu.startHost("", 0, false, "", null, store.file(id).toFile(), opening.host());
            } catch (Exception failure) {
                error(frame, "This autosave could not be loaded.");
            } finally { opening = null; }
        });
    }

    public static void attach(Server server, ClientGUI gui) {
        if (!KitCapabilities.enabled("megamek.bots.stepBack") || !gui.isHostedLocally() || server == null || !(server.getGame() instanceof Game g)) return;
        Point source = opening;
        Host host = new Host(server, gui, source);
        active = host;
        gui.getFrame().addWindowListener(new java.awt.event.WindowAdapter() {
            @Override public void windowClosed(java.awt.event.WindowEvent event) {
                GameLogOrigin.forget(gui.getClient().getGame());
                if (active == host) active = null;
            }
        });
        StepBackPanel.install(gui.getFrame(), gui);
        if (source != null) {
            gui.getFrame().setTitle(host.title + " — " + gui.getFrame().getTitle());
            // Let the human claim the saved name first. No bot may replace a live connection.
            long deadline = System.nanoTime() + 60_000_000_000L;
            var timer = new javax.swing.Timer(150, null);
            timer.addActionListener(e -> {
                if (active != host || !gui.getFrame().isDisplayable()) { timer.stop(); return; }
                var self = gui.getClient().getLocalPlayer();
                if (self == null || !source.host().equals(self.getName()) || gui.getClient().getGame().getPhase().isLounge()) {
                    if (System.nanoTime() < deadline) return;
                    timer.stop();
                    error(gui.getFrame(), "The saved player could not rejoin.");
                    return;
                }
                if (System.nanoTime() < deadline && (GameLogEvents.loading(gui.getClient().getGame())
                      || host.origin.awaitingTurn(gui.getClient().getGame()) || !SharePanel.openingReady(gui))) return;
                timer.stop();
                restore(gui, source, g, server.getPort(), host.origin);
            });
            timer.start();
        }
    }

    static BotClient bot(Seat seat, Game game, int port) throws Exception {
        var player = game.getPlayersList().stream().filter(p -> p.getName().equals(seat.name())).findFirst().orElseThrow();
        AIType type = seat.type();
        if (!player.isGhost() || !player.isBot() ||
              !(type == AIType.PRINCESS_FIXED || type == AIType.QUEEN || type == AIType.COUNCIL)) {
            throw new IOException("Unsupported or occupied seat");
        }
        BehaviorSettings settings = seat.settings() == null ? game.getBotSettings().get(seat.name())
              : (BehaviorSettings) SerializationHelper.getLoadSaveGameXStream().fromXML(seat.settings());
        if (settings == null) throw new IOException("Missing settings");
        var result = BotFactory.createBot(type, seat.name(), "127.0.0.1", port, settings, seat.manual());
        RESTORED.add(result);
        return result;
    }

    private static void restore(ClientGUI gui, Point point, Game game, int port, GameLogOrigin origin) {
        List<BotClient> ready = new ArrayList<>();
        int missing = 0;
        for (Seat seat : point.bots()) {
            BotClient client = null;
            try {
                client = bot(seat, game, port);
                client.setClientGUI(gui);
                client.getGame().addGameListener(new BotGUI(gui.getFrame(), client));
                gui.getLocalBots().put(seat.name(), client);
                ready.add(client);
            } catch (Exception failure) {
                if (client != null) client.die();
                missing++;
            }
        }
        origin.preparingBots = false;
        // Bot metadata is now available to the recording. None can take a turn until the opening is captured.
        SharePanel.openingReady(gui);
        for (var client : ready) {
            try {
                if (!client.connect()) throw new IOException("Join failed");
            } catch (Exception failure) {
                gui.getLocalBots().remove(client.getName(), client);
                client.die();
                missing++;
            }
        }
        if (missing > 0) error(gui.getFrame(), "Some bots could not rejoin.");
    }

    static String problem() { return problem; }

    static void play(ClientGUI gui, Point selected) throws Exception {
        StepBackStore store = local();
        store.read(selected.key());
        if (gui != null) {
            Host host = active;
            if (host == null || host.gui != gui) throw new IOException("No longer hosting");
            host.server.stepBackCheckpoint(game -> {
                if (!game.getPhase().isVictory() && !game.getPhase().isLounge()) host.write(game, true, selected.key());
            });
        }
        // Separate JVM, server and dice. Pass a local store key only, never a save path supplied by a peer.
        List<String> args = new ArrayList<>();
        args.add(Path.of(System.getProperty("java.home"), "bin", File.separatorChar == '\\' ? "javaw.exe" : "java").toString());
        Collections.addAll(args, "-Xmx4096m", "--add-opens=java.base/java.util=ALL-UNNAMED",
              "--add-opens=java.base/java.util.concurrent=ALL-UNNAMED", "-XX:-UseBASE64Intrinsics",
              "-Dsun.awt.disablegrab=true", "-Dsentry.enabled=false", "-Dsentry.dsn=", "-D" + OPEN + "=" + selected.key());
        for (String name : List.of("user.home", "megamek.data.dir", "megamek.bots.dir", "megamek.bots.threads",
              "megamek.bots.seed", "megamek.gamelog.enabled")) {
            String value = System.getProperty(name);
            if (value != null) args.add("-D" + name + "=" + value);
        }
        Collections.addAll(args, "-cp", System.getProperty("java.class.path"), UnifiedLobbyMain.class.getName());
        new ProcessBuilder(args).redirectOutput(ProcessBuilder.Redirect.DISCARD)
              .redirectError(ProcessBuilder.Redirect.DISCARD).start();
    }

    static void error(JFrame frame, String message) {
        JOptionPane.showMessageDialog(frame, message, "Autosaves", JOptionPane.ERROR_MESSAGE);
    }
}
