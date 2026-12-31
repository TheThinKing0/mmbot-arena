package megamek.client.bot.princess;

import java.awt.GridLayout;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import java.util.Comparator;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;
import java.util.Vector;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;
import java.util.regex.Pattern;
import java.util.stream.Stream;

import javax.swing.JComboBox;
import javax.swing.JLabel;
import javax.swing.JOptionPane;
import javax.swing.JPanel;
import javax.swing.JSpinner;
import javax.swing.SpinnerNumberModel;
import javax.swing.SwingUtilities;

import megamek.client.bot.AIType;
import megamek.client.bot.PhysicalOption;
import megamek.client.ui.clientGUI.ClientGUI;
import megamek.common.Configuration;
import megamek.common.actions.AbstractAttackAction;
import megamek.common.actions.EntityAction;
import megamek.common.actions.FlipArmsAction;
import megamek.common.actions.TorsoTwistAction;
import megamek.common.board.Board;
import megamek.common.board.Coords;
import megamek.common.battleArmor.BattleArmor;
import megamek.common.event.board.BoardEvent;
import megamek.common.event.board.BoardListener;
import megamek.common.enums.GamePhase;
import megamek.common.game.Game;
import megamek.common.moves.MovePath;
import megamek.common.net.packets.InvalidPacketDataException;
import megamek.common.net.packets.Packet;
import megamek.common.Player;
import megamek.common.game.GameTurn;
import megamek.common.options.OptionsConstants;
import megamek.common.turns.SpecificEntityTurn;
import megamek.common.units.BipedMek;
import megamek.common.units.Entity;
import megamek.common.units.Mek;
import megamek.logging.MMLogger;
import megamek.server.commands.RadioCommand;
import megamek.releaseprobe.persistent.NativeSeatWorker;
import org.apache.logging.log4j.Level;
import oshi.SystemInfo;

/**
 * Queen and Council. A bot program decides each turn; {@link PrincessFixed} plays any turn the program does
 * not support.
 */
public class UnifiedNativeBot extends PrincessFixed {
    /** Which controller owns the overlapping switches for this Mek. */
    public boolean ownsEquipmentSwitches(Entity unit) {
        return Wire6.on() && Wire6.mek(unit) && MixedUnits.commanded(unit) && programPlays() && !noEnemyLeft();
    }

    static final String SAFE_COMPATIBILITY = "megamek.bots.safeCompatibility";
    static final String RECHECK_TERRAIN = "megamek.bots.recheckTerrain";
    private static final MMLogger LOGGER = MMLogger.create(UnifiedNativeBot.class);
    private static final long DEFAULT_PLANNING_SEED = 6119013L;
    /** The most threads council.exe accepts. Queen decides on one. */
    private static final int MAX_THREADS = 8;
    private static final Pattern SHA_WORD = Pattern.compile("\\bsha(?:-?256)?\\b");
    private static final Pattern DIR_WORD = Pattern.compile("\\b(?:dir|directory)\\b");
    private static final String[] COMPASS_FACINGS = { "N", "NE", "SE", "S", "SW", "NW" };

    private static final Map<String, List<String>> EXE_CANDIDATES = Map.of(
          "queen", List.of("bots/queen.exe", "queen.exe"),
          "council", List.of("bots/council.exe", "council.exe")
    );

    private final AIType aiType;
    private final String role;
    private final boolean manualDeploy;
    private final boolean recheckTerrain = Boolean.parseBoolean(System.getProperty(RECHECK_TERRAIN, "true"));
    private final long planningSeed;

    private volatile ClientGUI uiRef;
    private volatile Path verifiedExe;
    volatile String verifiedSha256;
    private volatile String exeFailure;
    private volatile boolean exeChecked;

    private final Object workerLock = new Object();
    private NativeSeatWorker worker;
    private volatile boolean tagStep, tagArrow;
    private volatile boolean incompatibleWire;
    private Path workerRootDir;
    private final AtomicInteger workerAttempt = new AtomicInteger();

    private volatile boolean closed;
    private boolean fixedMove;
    private volatile Runnable focus;
    private boolean restoredMovement;

    /** Core installs the ordered queue on the entity snapshot before announcing the saved phase. */
    public void restoredOrders(Object orders) {
        restoredMovement = orders instanceof List<?>;
        if (restoredMovement) joining = true;
        if (restoredMovement && MixedUnits.active(getGame())) {
            MixedUnits.release(getGame());
            BotWire.release(getGame());
            orderTurn = null;
            placed.clear();
            resetPhysicalForRound(getGame().getCurrentRound());
        }
    }

    private volatile LeaguePhysical physical = new LeaguePhysical();
    private volatile int physicalRound = -1;
    private volatile int physicalFailedRound = -1;
    private volatile boolean pendingNativePhysical;
    private volatile int pendingPhysicalActor = Entity.NONE;
    private volatile int physicalEchoCount;

    /** The units given a place, by game, round and unit. */
    private final java.util.Set<String> placed = ConcurrentHashMap.newKeySet();

    private Board checkedBoard;
    // Board.setHex and setHexes keep the same Board. A packet may arrive during
    // a scan, so clear the dirty bit before reading and never after reading.
    private static final class TerrainChanges implements BoardListener {
        volatile boolean dirty;
        public void boardChangedHex(BoardEvent e) { dirty = true; }
        public void boardChangedAllHexes(BoardEvent e) { dirty = true; }
        public void boardNewBoard(BoardEvent e) { dirty = true; }
    }
    private final TerrainChanges terrainChanges = new TerrainChanges();
    private String gameReason;
    private String reasonGame = "";
    /** What has been said in chat, by game, round and reason. */
    private final java.util.Set<String> notices = ConcurrentHashMap.newKeySet();

    public UnifiedNativeBot(final AIType aiType, final String name, final String host, final int port) {
        this(aiType, name, host, port, false);
    }

    public UnifiedNativeBot(final AIType aiType, final String name, final String host, final int port,
          final boolean manualDeploy) {
        super(name, host, port);
        Objects.requireNonNull(aiType, "aiType");
        if (!aiType.isNativeBot() || aiType.nativeRole() == null) {
            throw new IllegalArgumentException("Not a native bot AIType: " + aiType);
        }
        this.aiType = aiType;
        this.role = aiType.nativeRole();
        WindowOrders.bind(getGame(), name);
        this.manualDeploy = manualDeploy;
        this.planningSeed = resolvePlanningSeed();
        // Failure is not fatal: Princess Fixed plays instead.
        // Options arrive after joining, including on replacement and reload. Defer
        // even the worker handshake until a public game actually needs the program.
        if (ensureExecutableVerified() && !KitCapabilities.optionsTail()) {
            startWorkerEarly();
        }
    }

    /**
     * Starts the bot program when the bot joins, so that it lists the unit files while the players are in the lobby. The
     * first list after an install takes many seconds, which otherwise fall on the bot's first decision.
     */
    private void startWorkerEarly() {
        Thread.ofPlatform().daemon().name(getName() + " program start").start(() -> {
            try {
                ensureWorker(verifiedExe);
            } catch (IOException | RuntimeException failure) {
                // The first decision starts it again and reports what is wrong.
                LOGGER.info("{}: bot program not started early: {}", getName(), failure.getMessage());
            }
        });
    }

    private static long resolvePlanningSeed() {
        Long primary = Long.getLong("megamek.bots.seed");
        if (primary != null && primary > 0L) {
            return primary;
        }
        Long legacy = Long.getLong("queen.native.seed");
        if (legacy != null && legacy > 0L) {
            return legacy;
        }
        return DEFAULT_PLANNING_SEED;
    }

    @Override
    public AIType getAIType() {
        return aiType;
    }

    /**
     * Queen and Council fight on with a crippled 'Mech and shoot at one, so Princess Fixed does too in the turns it plays
     * for them. Without this it would turn for the map's edge and hold its fire in such a turn. Also called while
     * Princess is built.
     */
    @Override
    public void setBehaviorSettings(BehaviorSettings settings) {
        BehaviorSettings own;
        try {
            own = settings.getCopy();  // the caller's may be a preset that all bots share
        } catch (PrincessException failure) {
            LOGGER.error("", failure);
            return;
        }
        own.setForcedWithdrawal(false);
        super.setBehaviorSettings(own);
    }

    public String nativeRole() {
        return role;
    }

    public boolean isManualDeploy() {
        return manualDeploy;
    }

    long planningSeed() {
        return planningSeed;
    }

    @Override
    public void setClientGUI(ClientGUI clientGUI) {
        super.setClientGUI(clientGUI);
        this.uiRef = clientGUI;
    }

    Path verifiedExecutable() {
        if (!ensureExecutableVerified()) {
            throw new LeagueSeat.Refusal(exeFailure != null ? exeFailure : "Native executable unavailable for " + role);
        }
        return verifiedExe;
    }

    private synchronized boolean ensureExecutableVerified() {
        if (verifiedExe != null) {
            return true;
        }
        if (exeChecked) {
            return false;
        }
        exeChecked = true;
        try {
            String dirProp = System.getProperty("megamek.bots.dir", "").trim();
            if (dirProp.isEmpty()) {
                dirProp = System.getProperty("queen.native.dir", "").trim();
            }
            if (dirProp.isEmpty()) {
                throw new LeagueSeat.Refusal("System property megamek.bots.dir is not set for native bot " + role);
            }
            Path nativeDir = Path.of(dirProp).toAbsolutePath().normalize();
            List<String> candidates = EXE_CANDIDATES.getOrDefault(role, List.of());
            Path found = null;
            for (String rel : candidates) {
                Path candidate = nativeDir.resolve(rel).normalize();
                if (Files.isRegularFile(candidate)) {
                    found = candidate.toRealPath();
                    break;
                }
            }
            if (found == null) {
                throw new LeagueSeat.Refusal("Could not find native executable for role '" + role
                      + "' under " + nativeDir + " (checked " + candidates + ")");
            }
            verifiedSha256 = LeagueSeat.verifyExecutable(role, found);
            this.verifiedExe = found;
            this.exeFailure = null;
            LOGGER.info("{}: verified native executable {} (role={})", getName(), found, role);
            return true;
        } catch (IOException | RuntimeException | LeagueSeat.Refusal failure) {
            this.exeFailure = failure.getMessage() != null ? failure.getMessage() : failure.toString();
            LOGGER.warn("{}: native executable unavailable, using Princess Fixed fallback: {}", getName(), exeFailure);
            return false;
        }
    }

    private Path resolveMefsDirectory() throws IOException {
        String dataProp = System.getProperty("megamek.data.dir", "").trim();
        if (dataProp.isEmpty()) {
            dataProp = System.getProperty("queen.live.data", "").trim();
        }
        if (!dataProp.isEmpty()) {
            Path override = Path.of(dataProp).resolve("mekfiles/meks");
            if (Files.isDirectory(override)) {
                return override.toRealPath();
            }
        }
        return Configuration.unitsDir().toPath().resolve("meks").toRealPath();
    }

    String askNative(String exe, String state, String... extra) throws Exception {
        return askWorker(exe, state, extra);
    }

    private String askWorker(String exe, String state, String... extra) throws IOException {
        if (concealed()) throw new IOException("A public position is required");
        if (closed) {
            throw new IOException(aiType.displayName() + " worker bot is closed.");
        }
        // A field ballot never serializes a compact Mek index. Keep the
        // transport guard on *every* direct or nested compact snapshot.
        if ((!FieldOrders.enabled() || state.startsWith("BOT2\t") || state.contains("\nBOT2\t") && !state.startsWith("VIEW2\t"))
              && LobbyCompatibility.unsupportedIds(getGame())) throw new LeagueSeat.Refusal("unrepresentable entity ID");
        long deadline = requestDeadline();
        if (KitCapabilities.stability() && (getGame().getPhase().isDeployment() || state.startsWith("VIEW2\t"))) {
            // Leave time for the same seat to compare live orders.
            deadline -= Duration.ofSeconds(5).toNanos();
        }
        if (deadline - System.nanoTime() <= 0) throw new IOException("worker request reached its hard timeout");
        Path verified = verifiedExecutable();
        if (!Path.of(exe).toRealPath().equals(verified)) {
            throw new IOException(aiType.displayName() + " worker executable path differs from verified executable.");
        }
        try {
            NativeSeatWorker active = ensureWorker(verified);
            String reply = active.requestUntil(deadline, state, extra);
            if (reply.startsWith("UNSUPPORTED\t")) {
                closeWorker();
                throw new IOException(aiType.displayName() + " worker refused request: " + reply.stripTrailing());
            }
            return reply.endsWith("\n") ? reply.substring(0, reply.length() - 1) : reply;
        } catch (IOException | RuntimeException | LeagueSeat.Refusal failure) {
            closeWorker();
            throw failure;
        }
    }

    /**
     * The threads the bot program may use. The decision is the same on any number. MEGAMEK_BOT_THREADS or
     * -Dmegamek.bots.threads overrides the default.
     */
    static int programThreads(AIType type, String override, int cores) {
        if (type != AIType.COUNCIL && type != AIType.QUEEN) {
            return 1;
        }
        int wanted = cores - 2;
        if (override != null && override.strip().matches("[0-9]{1,4}")) {
            wanted = Integer.parseInt(override.strip());
        }
        return Math.clamp(wanted, 1, MAX_THREADS);
    }

    private static int physicalCores() {
        try {
            return new SystemInfo().getHardware().getProcessor().getPhysicalProcessorCount();
        } catch (RuntimeException | LinkageError unavailable) {
            return Runtime.getRuntime().availableProcessors() / 2;
        }
    }

    private int programThreads() {
        if (aiType != AIType.COUNCIL && aiType != AIType.QUEEN) {
            return 1;
        }
        String override = System.getProperty("megamek.bots.threads", System.getenv("MEGAMEK_BOT_THREADS"));
        int threads = programThreads(aiType, override, physicalCores());
        LOGGER.info("{}: {} threads", getName(), threads);
        return threads;
    }

    private NativeSeatWorker ensureWorker(Path verified) throws IOException {
        synchronized (workerLock) {
            if (concealed()) throw new IOException("A public position is required");
            if (closed) {
                throw new IOException(aiType.displayName() + " worker bot is closed.");
            }
            if (requestDeadline() - System.nanoTime() <= 0) throw new IOException("worker request reached its hard timeout");
            if (incompatibleWire) throw new IOException("This bot program does not support WIRE6 version 2");
            if (worker == null) {
                Path mtfs = resolveMefsDirectory();
                if (workerRootDir == null) {
                    workerRootDir = Files.createTempDirectory("megamek-" + role + "-worker-").toRealPath();
                }
                Path attemptDir = workerRootDir.resolve("run-" + workerAttempt.incrementAndGet());
                Files.createDirectories(attemptDir);
                Path stderrLog = attemptDir.resolve("worker-error.log");
                worker = NativeSeatWorker.start(verified, mtfs, attemptDir.toRealPath(), stderrLog,
                      Duration.ofSeconds(60), programThreads());
                // WIRE6 capability check precedes the first snapshot and repeats on worker restart.
                if (Wire6.on()) {
                    try {
                        String answer = worker.requestUntil(requestDeadline(), "WIRE6?\n").stripTrailing();
                        tagStep = answer.equals("WIRE6\t2\tTAG");
                        tagArrow = answer.equals("WIRE6\t2\tTAGIV");
                        if (!tagStep && !tagArrow && !answer.equals("WIRE6\t2")) {
                            incompatibleWire = true;
                            throw new IOException("This bot program does not support WIRE6 version 2");
                        }
                    } catch (IOException failure) {
                        closeWorker();
                        if (!incompatibleWire) throw failure;
                    }
                }
            }
            if (incompatibleWire) throw new IOException("This bot program does not support WIRE6 version 2");
            return worker;
        }
    }

    private void closeWorker() {
        synchronized (workerLock) {
            if (worker != null) {
                try {
                    worker.close();
                } catch (RuntimeException ignored) {
                }
                worker = null;
            }
        }
    }

    private void cleanupWorkerDirectory() {
        Path root;
        synchronized (workerLock) {
            root = workerRootDir;
            workerRootDir = null;
        }
        if (root == null || !Files.exists(root)) {
            return;
        }
        try (Stream<Path> walk = Files.walk(root)) {
            walk.sorted(Comparator.reverseOrder()).forEach(path -> {
                try {
                    Files.deleteIfExists(path);
                } catch (IOException ignored) {
                }
            });
        } catch (IOException ignored) {
        }
    }

    void acknowledgePhysicalEcho() {
        physicalEchoCount++;
    }

    int physicalEchoCount() {
        return physicalEchoCount;
    }

    private void resetPhysicalForRound(int round) {
        this.physical = new LeaguePhysical();
        this.physicalRound = round;
        this.physicalFailedRound = -1;
        this.pendingNativePhysical = false;
        this.pendingPhysicalActor = Entity.NONE;
    }

    private void notifyFallback(String phaseKey, Throwable reason) {
        if (KitCapabilities.privateSeat(getGame())) return;
        String detail = (reason != null && reason.getMessage() != null && !reason.getMessage().isBlank())
              ? reason.getMessage()
              : (reason != null ? reason.getClass().getSimpleName() : "unsupported state");
        String phaseLabel = humanPhaseLabel(phaseKey);
        String humanReason = humanFallbackReason(reason, detail);
        int round = (getGame() != null) ? getGame().getCurrentRound() : -1;
        if (MixedUnits.active(getGame())) mixedFailure(humanReason);
        else BotDecisionLog.record(getGame(), round, phaseLabel, activeTurnEntityId(), aiType.displayName(), true, humanReason, "");
        BlindFire.after(getGame(), () -> LOGGER.warn("{}: [{}] native {} fallback to Princess Fixed: {}", getName(), role, phaseKey, detail));
        // Once per round for each reason.
        if (notices.add(getGameId() + ":" + round + ":" + humanReason)) {
            BlindFire.after(getGame(), () -> say("Princess Fixed played a turn for " + aiType.displayName() + " (" + phaseLabel + ": " + humanReason + ")."));
        }
    }

    private String getGameId() {
        Game currentGame = getGame();
        return (currentGame == null) ? "" : GameLogEvents.key(currentGame).toString();
    }

    /** The only way this bot writes to the game's chat. */
    private void say(String line) {
        try {
            super.sendChat(line);
        } catch (Exception ignored) {
            // A failed notice must not stop the game.
        }
    }

    /** Whatever else MegaMek's bot code would say goes to the log file. Commands to the server still go out. */
    @Override
    public void sendChat(String message) {
        if (KitCapabilities.privateSeat(getGame())) {
            super.sendChat(message);
            return;
        }
        if (message != null && message.startsWith("/") && !message.startsWith("/" + RadioCommand.COMMAND_NAME)) {
            super.sendChat(message);
        } else {
            BlindFire.after(getGame(), () -> LOGGER.info("{}: {}", getName(), message));
        }
    }

    @Override
    public void sendChat(String message, Level logLevel) {
        sendChat(message);
    }

    private String humanPhaseLabel(String phaseKey) {
        if (phaseKey == null) {
            return "turn";
        }
        String lower = phaseKey.toLowerCase(Locale.ROOT);
        if (lower.startsWith("movement")) {
            return "movement";
        }
        if (lower.startsWith("firing")) {
            return "firing";
        }
        if (lower.startsWith("physical")) {
            return "physical";
        }
        if (lower.contains("deployment")) {
            return "deployment";
        }
        return "turn";
    }

    private String humanFallbackReason(Throwable reason, String detail) {
        if (exeFailure != null) {
            return "the bot program is not running";
        }
        String lower = (detail != null) ? detail.toLowerCase(Locale.ROOT) : "";
        if (lower.contains("unsupported\t") || lower.contains("worker refused")) {
            return "a unit or rule it does not support";
        }
        if (lower.contains("no executable route")) {
            return "its route could not be played";
        }
        if (lower.contains("native executable") || lower.contains("worker executable")
              || lower.contains("absolute executable") || lower.contains("missing") || lower.contains("sha-256")
              || lower.contains("sha256") || SHA_WORD.matcher(lower).find() || lower.contains("hash")
              || DIR_WORD.matcher(lower).find() || lower.contains("directory")) {
            return "the bot program is not running";
        }
        if (lower.contains("timed out") || lower.contains("timeout")) {
            return "it took too long to decide";
        }
        if (reason instanceof LeagueSeat.Refusal || lower.contains("unsupported") || lower.contains("refusal")
              || lower.contains("refused") || lower.contains("out of scope") || lower.contains("non-biped")
              || lower.contains("clan") || lower.contains("equip")) {
            return "a unit or rule it does not support";
        }
        return "a situation it does not support";
    }

    private int activeTurnEntityId() {
        try {
            Game currentGame = getGame();
            if (currentGame != null && currentGame.getTurn() instanceof SpecificEntityTurn st) {
                return st.getEntityNum();
            }
        } catch (Throwable ignored) {
        }
        return -1;
    }

    private TurnStart orderTurn;
    private int nativeActor = Entity.NONE;
    private String orderReason = "";
    private String nativeSummary = "";
    private String skippedOffer = "";
    private boolean manualOrder;
    // BotWire can have substituted the compulsory path before the move was returned.
    MovePath forcedExitPath;

    @Override
    public void moveEntity(int id, MovePath path) {
        if (path != null && path == forcedExitPath && MixedUnits.active(getGame())) {
            mixedFailure("its route could not be played");
        }
        forcedExitPath = null;
        super.moveEntity(id, path);
    }

    private void matchOrderTurn() {
        if (orderTurn == null || !orderTurn.sameSlot()) {
            orderTurn = turnStart();
            nativeActor = Entity.NONE;
            orderReason = "";
            nativeSummary = "";
            skippedOffer = "";
            manualOrder = false;
        }
    }

    // Keep one diagnostic on the actual order, behind the simultaneous-fire
    // barrier. A discarded target is neither a second order nor a fallback.
    void mixedSkip(String reason) {
        matchOrderTurn();
        if (skippedOffer.isEmpty()) skippedOffer = reason;
    }

    void mixedFailure(String reason) {
        matchOrderTurn();
        nativeActor = Entity.NONE;
        orderReason = reason;
    }

    // Planned delegation makes no worker request, even in an all-Mek game.
    private boolean delegatedPhase() {
        return fixedPhase(getGame()) || KitCapabilities.stability() && concealed();
    }

    @Override
    boolean logAtSend() {
        return super.logAtSend() || delegatedPhase();
    }

    @Override
    void logMixedOrder(int id, String summary) {
        matchOrderTurn();
        var unit = getGame().getEntity(id);
        var phase = getGame().getPhase();
        boolean nativeOrder = nativeActor == id;
        boolean delegated = delegatedPhase() && orderReason.isEmpty();
        boolean fallback = !delegated && !nativeOrder && !manualOrder && (MixedUnits.commanded(unit)
              || phase.isMovement() && GroundVehicles.commands(unit) || phase.isFiring() && GroundVehicles.fires(unit)
              || SquadOrders.enabled() && unit instanceof BattleArmor a && !orderReason.isEmpty()
                    && (phase.isMovement() || phase.isFiring()))
              && (phase.isDeployment() || phase.isMovement() || phase.isFiring() || phase.isPhysical());
        BotDecisionLog.order(getGame(), id, aiType.displayName(), nativeOrder ? "native" : manualOrder ? "manual" : "princess-fixed", fallback,
              fallback && orderReason.isEmpty() ? "a situation it does not support" : fallback ? orderReason : nativeOrder ? skippedOffer : "",
              nativeOrder && (!phase.isMovement() || GroundVehicles.orderRow(nativeSummary)
                    || nativeSummary.startsWith("RIDE") || nativeSummary.startsWith("BA2")) ? nativeSummary : summary);
        nativeActor = Entity.NONE;
        manualOrder = false;
    }
    // Seat-local receipt. No attack data goes into a shared monitor before resolution.
    void fireAccepted() {}

    private void recordDecision(String phase, int entityId, String summary) {
        if (logAtSend()) {
            matchOrderTurn();
            nativeActor = entityId;
            nativeSummary = summary;
            return;
        }
        try {
            int round = (getGame() != null) ? getGame().getCurrentRound() : -1;
            BotDecisionLog.record(getGame(), round, phase, entityId, aiType.displayName(), false, "", summary);
        } catch (Throwable ignored) {
            // Recording must never disturb play.
        }
    }

    static String moveSummary(MovePath path) {
        try {
            Coords dest = path.getFinalCoords();
            String pos = (dest != null) ? ("(" + dest.getX() + "," + dest.getY() + ")") : "(-,-)";
            String type = (path.getLastStepMovementType() != null)
                  ? path.getLastStepMovementType().name()
                  : "MOVE_NONE";
            return "dest=" + pos + " f=" + path.getFinalFacing() + " mp=" + path.getMpUsed() + " " + type
                  + (path.contains(megamek.common.enums.MoveStepType.LAY_MINE)
                        ? " mine_v1=" + path.getLastStep().getMineToLay() : "");
        } catch (Throwable ignored) {
            return "move";
        }
    }

    static String fireSummary(Game game, List<EntityAction> actions) {
        try {
            int targetId = -1;
            int weapons = 0;
            if (actions != null) {
                for (EntityAction action : actions) {
                    if (action instanceof megamek.common.actions.UnjamTurretAction)
                        return "J1\t" + action.getEntityId();
                    if (action instanceof AbstractAttackAction attack) {
                        // A hex id encodes the coordinates, even in the launch report of a delayed Arrow IV.
                        if (targetId < 0 && attack.getTargetType() == megamek.common.units.Targetable.TYPE_ENTITY
                              && !GameLogEvents.artillery(game, attack)) {
                            targetId = attack.getTargetId();
                        }
                        weapons++;
                    }
                }
            }
            return "target=" + targetId + " weapons=" + weapons;
        } catch (Throwable ignored) {
            return "fire";
        }
    }

    private static String physicalSummary(PhysicalOption option) {
        try {
            int type = (option != null && option.getVector() != null) ? option.getVector().size() : 0;
            int targetId = -1;
            String attackKind = "physical";
            if (option != null) for (var item : option.getVector()) {
                if (item instanceof AbstractAttackAction action) {
                    targetId = action.getTargetId();
                    attackKind = action.getClass().getSimpleName();
                    break;
                }
            }
            return "kind=" + attackKind + " target=" + targetId + " actions=" + type;
        } catch (Throwable ignored) {
            return "physical";
        }
    }

    // A hidden enemy may disappear from the client altogether. An empty
    // scan is not evidence of a reveal. Resume only at a fresh initiative
    // after this client has positively seen every withheld ID on the board.
    static final class HiddenStart {
        private final java.util.Set<Integer> waiting = new java.util.HashSet<>();
        private java.util.UUID match;

        synchronized boolean pending(Game game, boolean initiative) {
            var current = GameLogEvents.key(game);
            if (!Objects.equals(current, match)) {
                waiting.clear();
                match = current;
            }
            for (Entity e : game.getEntitiesVector()) if (e.isHidden()) waiting.add(e.getId());
            if (initiative) waiting.removeIf(id -> {
                Entity e = game.getEntity(id);
                return e != null && !e.isHidden() && e.isDeployed() && e.getPosition() != null;
            });
            return !waiting.isEmpty();
        }
    }

    private final HiddenStart hiddenStart = new HiddenStart();

    boolean concealed() {
        return KitCapabilities.optionsTail() && getGame() != null
              && (KitCapabilities.privateSeat(getGame()) || hiddenStart.pending(getGame(), false));
    }

    /** Why Princess Fixed plays this whole game, or null. The bot programs cannot play it: they would not see all of it. */
    private synchronized String wholeGameReason() {
        Game currentGame = getGame();
        if (currentGame == null) {
            return null;
        }
        // Once found, a reason holds to the end of the game.
        String id = GameLogEvents.key(currentGame).toString();
        if (!id.equals(reasonGame)) {
            gameReason = null;
            watchBoard(null);
            reasonGame = id;
        }
        if (gameReason == null) {
            try {
                gameReason = inspectCompatibility(currentGame);
            } catch (RuntimeException | LinkageError failure) {
                if (!Boolean.parseBoolean(System.getProperty(SAFE_COMPATIBILITY, "true"))) throw failure;
                // These checks also run in packet callbacks. Keep the normal phase and turn handling alive.
                LOGGER.warn(failure, "{}: [{}] unable to check native compatibility", getName(), role);
                gameReason = "a situation it does not support";
            }
        }
        return gameReason;
    }

    private void watchBoard(Board board) {
        if (recheckTerrain && checkedBoard != null) checkedBoard.removeBoardListener(terrainChanges);
        checkedBoard = board;
        if (recheckTerrain && board != null) board.addBoardListener(terrainChanges);
        terrainChanges.dirty = true;
    }

    private String inspectCompatibility(Game game) {
        if (KitCapabilities.privateSeat(game)) return "Double Blind is on";
        Board board = game.getBoard();
        if (board != checkedBoard) watchBoard(board);
        String terrain = null;
        if (board != null && terrainChanges.dirty) {
            terrainChanges.dirty = false;
            try {
                terrain = LobbyCompatibility.unknownTerrain(board);
                // The bridge already sends the age of burning hexes. Inferno IV changes their
                // lifetime on the server, but never makes a fire an unknown obstacle to the bots.
                if ("special fire".equals(terrain) && Wire6.onlyKnownFires(board)) terrain = null;
            } catch (RuntimeException | LinkageError failure) {
                terrainChanges.dirty = true;
                throw failure;
            }
        }
        String whole = LobbyCompatibility.wholeGame(game);
        int meks = LobbyCompatibility.tooMany(game);
        if (game.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND)) return "Double Blind is on";
        if (terrain != null) {
            if (!FieldOrders.enabled() || !board.isGround()) return "the board has " + terrain;
            FieldOrders.localTerrain(game);
        }
        if (meks > 0) {
            return "it has " + meks + " Meks, and the new bots play games with up to " + LobbyCompatibility.MOST_MEKS;
        }
        if (!FieldOrders.enabled() && LobbyCompatibility.unsupportedIds(game) || LobbyCompatibility.ambiguousDesigns(game)) {
            return "a unit or rule it does not support";
        }
        return whole == null ? null : whole.substring(0, 1).toLowerCase(Locale.ROOT) + whole.substring(1);
    }

    // The compact snapshot requires Core, and the physical planner requires
    // a sequential attack history. Do not try either and wait for a refusal.
    private static boolean fixedPhase(Game game) {
        return KitCapabilities.optionsTail() && game != null
              && (!OptionsConstants.RULES_CORE.equals(game.getOptions().stringOption(OptionsConstants.RULES_SYSTEM))
                    || (game.getPhase().isPhysical() || game.getPhase().isDeployment()) && game.getPhase().isSimultaneous(game));
    }

    /** Whether the bot program is asked at all. Says so once per game if it is not. */
    private boolean programPlays() {
        if (closed) {
            return false;
        }
        if (KitCapabilities.privateSeat(getGame())) {
            if (!getGame().getPhase().isLounge() && !getGame().getPhase().isUnknown() && notices.add(getGameId())) {
                try { announcePrivateSeat(); } catch (RuntimeException ignored) { /* Chat cannot hold a turn. */ }
            }
            return false;
        }
        if (fixedPhase(getGame()) || concealed()) return false;
        if (MixedUnits.active(getGame()) && !MixedUnits.liveMek(getGame(), localPlayerNumber)
              && !((getGame().getPhase().isMovement() || getGame().getPhase().isFiring())
                    && GroundVehicles.owned(getGame(), localPlayerNumber))
                && !SquadOrders.beside(getGame(), localPlayerNumber)
                && !(FieldOrders.enabled() && getGame().getPhase().isMovement() && FieldOrders.entryActor(this) != null)) {
            return false;
        }
        String reason = wholeGameReason();
        if (reason == null) {
            if (!ensureExecutableVerified()) return false;
            if (Wire6.on()) {
                try {
                    ensureWorker(verifiedExe);
                } catch (IOException failure) {
                    if (!incompatibleWire) return true; // ordinary transport error: retry on demand
                    if (notices.add(getGameId() + ":wire6")) {
                        String message = "This bot program does not support WIRE6 version 2. Use a matching kit. Princess Fixed will play this game.";
                        LOGGER.warn("{}: {}", getName(), message);
                        say(message);
                    }
                    return false;
                }
            }
            return true;
        }
        Game currentGame = getGame();
        if (notices.add(getGameId())) {
            LOGGER.warn("{}: Princess Fixed plays this whole game: {}", getName(), reason);
            BotDecisionLog.record(getGame(), currentGame.getCurrentRound(), "GAME", -1, aiType.displayName(), true, reason, "");
            say("Princess Fixed plays this whole game for " + aiType.displayName() + ": " + reason + ".");
        }
        return false;
    }

    /** No enemy unit is left. Never true under Double Blind, where this client is not told of enemies it does not see. */
    private boolean noEnemyLeft() {
        return !closed && getGame() != null && !concealed() && wholeGameReason() == null && !hasLiveEnemy();
    }

    // Losing the final non-Mek can change MixedUnits.active before the
    // last player's hold is sent. The deciding seat still owns that order.
    private static boolean ownsEmptyOrder(Game g, Entity e, boolean move) {
        return (MixedUnits.active(g) || KitCapabilities.stability()) && (MixedUnits.commanded(e)
              || (move ? GroundVehicles.commands(e) : GroundVehicles.fires(e)) || SquadOrders.ownsPass(e));
    }

    /** False for a bot whose units are gone while its allies fight on. */
    private boolean hasUnit() {
        return getGame().getEntitiesVector().stream().anyMatch(unit -> unit.getOwnerId() == localPlayerNumber
              && !unit.isDestroyed() && !unit.isDoomed() && !unit.getCrew().isDead());
    }

    private boolean hasLiveEnemy() {
        Player me = getLocalPlayer();
        Game currentGame = getGame();
        if (me == null || currentGame == null) {
            return false;
        }
        for (Entity entity : currentGame.getEntitiesVector()) {
            if (entity == null || entity.isDestroyed() || entity.isDoomed()) {
                continue;
            }
            if (entity.getCrew() != null && entity.getCrew().isDead()) {
                continue;
            }
            Player owner = entity.getOwner();
            if (owner != null && owner.isEnemyOf(me)) {
                return true;
            }
        }
        return false;
    }

    @Override
    protected void initMovement() {
        focus = null;
        super.initMovement();
        if (closed || concealed() || fixedPhase(getGame()) || wholeGameReason() != null || !hasLiveEnemy() || !hasUnit()
              || MixedUnits.active(getGame()) && !MixedUnits.liveMek(getGame(), localPlayerNumber)) {
            return;
        }
        try (var ignored = LeagueSeat.bind(this)) {
            if (!restoredMovement) LeaguePhysical.forgetCharges(getGame(), true);
            restoredMovement = false;
            // Freeze the phase-start position now, before any other client can move. Only the
            // calculation thread runs the exchange, before building its first request.
            if (!FieldOrders.movementMenu(getGame())) focus = BotWire.prepareFocus(this);
        } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
            if (failure instanceof InterruptedException) {
                Thread.currentThread().interrupt();
            }
            notifyFallback("movement-init", failure);
        }
    }

    /**
     * Turns automatic ejection off on this bot's own 'Mechs: the bot program expects a 'Mech to fight on after an
     * ammunition explosion it survives. Called at each initiative report, where the server waits for this bot's ready
     * sign, so nothing changes in the game meanwhile. That covers scenarios, reinforcements and saved games too.
     */
    private void switchOffAutomaticEjection() {
        for (Entity unit : getGame().getPlayerEntities(getLocalPlayer(), false)) {
            if (unit instanceof Mek mek && mek.isAutoEject()) {
                sendEjectionSettingChange(mek.getId(), false);
            }
        }
    }

    private boolean firstFirePacket, joining;

    @Override
    public void changePhase(GamePhase phase) {
        if (KitCapabilities.privateSeat(getGame())) {
            focus = null;
            pendingNativePhysical = firstFirePacket = false;
            closeWorker();
            super.changePhase(phase); // Princess Fixed owns configuration and phase processing too.
            if (phase.isInitiativeReport() || phase.usesTurns()) programPlays();
            return;
        }
        if (KitCapabilities.optionsTail() && hiddenStart.pending(getGame(), phase.isInitiativeReport())) {
            focus = null;
            pendingNativePhysical = firstFirePacket = false;
            super.changePhase(phase); // Do not construct a partial firing snapshot.
            return;
        }
        var old = getGame().getPhase();
        firstFirePacket = phase == GamePhase.FIRING && !joining && old != GamePhase.FIRING
              && (old.isMovement() || old.isOffboard() || old.isReport() || old.isPreFiring());
        joining = false;
        if (phase != GamePhase.MOVEMENT) restoredMovement = false;
        if (getGame() != null && phase != GamePhase.FIRING) BlindFire.reset(getGame());
        if (phase != null && phase.isInitiativeReport() && programPlays()) {
            switchOffAutomaticEjection();
        }
        if (phase != null && phase.isPhysical()) {
            int round = (getGame() != null) ? getGame().getCurrentRound() : -1;
            resetPhysicalForRound(round);
        }
        // As for automatic ejection, update the starting configuration
        // before the client acknowledges the first Initiative report.
        if (phase == GamePhase.INITIATIVE_REPORT && getGame().getCurrentRound() == 1) step("Start");
        // Reports with just a header are skipped. Give a provisional order
        // from movement heat, then replace it at each later opportunity.
        if (phase == GamePhase.MOVEMENT_REPORT || phase == GamePhase.FIRING_REPORT
              || phase == GamePhase.PHYSICAL_REPORT || phase == GamePhase.FIRING || phase == GamePhase.PHYSICAL) step("Heat");
        super.changePhase(phase);
        String name = Wire6.stepOf(phase);
        if (name != null) step(name);
    }

    @FunctionalInterface
    private interface Part<T> {
        T get() throws Exception;
    }

    /** One decision that only the v6 wire has. After a refusal everything stays as it stands. */
    private <T> T six(String phaseKey, Part<T> part, T otherwise) {
        if (!Wire6.on() || !programPlays() || noEnemyLeft()) {
            return otherwise;
        }
        try (var ignored = LeagueSeat.bind(this)) {
            Guests.prepare(getGame());
            return part.get();
        } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
            if (failure instanceof InterruptedException) {
                Thread.currentThread().interrupt();
            }
            notifyFallback(phaseKey, failure);
            return otherwise;
        }
    }

    private void step(String name) {
        six("switches-" + name, () -> {
            Wire6.step(this, name);
            return null;
        }, null);
    }

    // Virtual hook in Core 1300. Older hosts continue to decline.
    protected megamek.common.moves.MovePath chooseDominoStep(int id, int direction) {
        if (!CoreRows.enabled() || !programPlays()) return null;
        var resident = getGame().getEntity(id);
        if (resident == null || resident.getOwnerId() != getLocalPlayer().getId()
              || !Wire6.mek(resident) || !MixedUnits.commanded(resident)) return null;
        return CoreRows.dodge(getGame(), resident, direction);
    }

    /** Core p.180. The native seat owns its switches through the entire End Phase. */
    @Override
    public void endOfTurnProcessing() {
        step("End");
        super.endOfTurnProcessing();
    }

    @Override
    protected void calculateTargetingOffBoardTurn() {
        Wire6.Order order = !Wire6.on() || !getGame().getPhase().isOffboard() || !programPlays() || !(tagStep || tagArrow && Wire6.arrowGame(getGame())) ? null : six("tag", () -> Wire6.tag(this), null);
        if (order == null) {
            super.calculateTargetingOffBoardTurn();
            return;
        }
        // Not through withoutTurning: here the program itself has chosen the twist.
        if (MixedUnits.active(getGame())) recordDecision("OFFBOARD", order.actor(), fireSummary(getGame(), order.actions()));
        super.sendAttackData(order.actor(), order.actions());
        sendDone(true);
    }

    @Override
    protected void changeTurnIndex(int index, int prevPlayerId) {
        if (KitCapabilities.privateSeat(getGame())) {
            super.changeTurnIndex(index, prevPlayerId);
            return;
        }
        Game currentGame = getGame();
        if (!closed && firstFirePacket && !concealed() && !fixedPhase(currentGame) && BlindFire.active(currentGame)) {
            firstFirePacket = false;
            try (var ignored = LeagueSeat.bind(this)) {
                if (index == 0) Guests.prepare(currentGame);
                if (index == 0) BlindFire.begin(currentGame, localPlayerNumber, role);
            } catch (RuntimeException | LeagueSeat.Refusal | LinkageError failure) {
                LOGGER.warn("Could not capture the firing phase start", failure);
            }
        }
        if (!closed && currentGame != null && currentGame.getPhase().isPhysical()) {
            int round = currentGame.getCurrentRound();
            if (round != physicalRound) {
                resetPhysicalForRound(round);
            }
            // The last Mek of a side can fall in the Weapon Attack Phase: then there is nothing left to decide.
            if (physicalFailedRound != round && programPlays() && hasUnit() && !noEnemyLeft() && !MixedUnits.physicalMenu(currentGame)
                  && !(MixedUnits.active(currentGame) && index >= 0 && index < currentGame.getTurnsList().size()
                        && MixedTurns.special(currentGame.getTurnsList().get(index)))) {
                try (var ignored = LeagueSeat.bind(this)) {
                    physical.beforeTurn(this, index);
                } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
                    physicalFailedRound = round;
                    pendingNativePhysical = false;
                    pendingPhysicalActor = Entity.NONE;
                    notifyFallback("physical-sync", failure);
                }
            }
        }
        super.changeTurnIndex(index, prevPlayerId);
    }

    @Override
    protected void receiveAttack(Packet packet) throws InvalidPacketDataException {
        super.receiveAttack(packet);
        if (KitCapabilities.privateSeat(getGame())) return;
        Game currentGame = getGame();
        if (!closed && MixedUnits.active(currentGame) && currentGame.getPhase().isFiring() && !packet.getBooleanValue(1)) {
            MixedUnits.observe(currentGame, packet.getEntityActionList(0));
        }
        if (!closed && currentGame != null && currentGame.getPhase().isPhysical()
              && physicalFailedRound != currentGame.getCurrentRound() && programPlays() && hasUnit() && !noEnemyLeft()
              && !MixedUnits.physicalMenu(currentGame) && !MixedTurns.special(currentGame.getTurn())) {
            try (var ignored = LeagueSeat.bind(this)) {
                physical.attackReceived(this, packet);
            } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
                physicalFailedRound = currentGame.getCurrentRound();
                pendingNativePhysical = false;
                pendingPhysicalActor = Entity.NONE;
                notifyFallback("physical-echo", failure);
            }
        }
    }

    /**
     * Princess Fixed fires TAG in the phase before weapon attacks. A torso twist or arm flip for it would use up the
     * unit's only one this turn, which the bot program decides, so such a TAG shot is not fired.
     */
    private Vector<EntityAction> withoutTurning(int entityId, Vector<EntityAction> attacks) {
        Game currentGame = getGame();
        Entity unit = (currentGame != null) ? currentGame.getEntity(entityId) : null;
        if (unit == null || !currentGame.getPhase().isOffboard() || MixedUnits.active(currentGame) && !MixedUnits.commanded(unit) || !programPlays()) {
            return attacks;
        }
        // Princess tries the turns on this client's own copy of the unit and leaves it marked as turned.
        unit.setAlreadyTwisted(false);
        unit.setSecondaryFacing(unit.getFacing(), false);
        unit.setAlreadyTwisted(false);
        boolean turns = attacks.stream().anyMatch(a -> a instanceof TorsoTwistAction || a instanceof FlipArmsAction);
        return turns ? new Vector<>() : attacks;
    }

    @Override
    public void sendAttackData(int entityId, Vector<EntityAction> attacks) {
        if (KitCapabilities.privateSeat(getGame())) {
            super.sendAttackData(entityId, attacks);
            return;
        }
        // The native program can reject a reduced pool. Even Princess Fixed's last-resort
        // first-entity lookup can then return the refused unit. Do not repeat that order.
        if (getGame() != null && (getGame().getPhase().isFiring() || getGame().getPhase().isPhysical())
              && (entityId == Entity.NONE || isRefusedThisPhase(getGame().getEntity(entityId)))) {
            pendingNativePhysical = false;
            pendingPhysicalActor = Entity.NONE;
            if (MixedUnits.active(getGame())) mixedFailure("a situation it does not support");
            passForEligible(getGame(), getMyTurn());
            return;
        }
        if (!pendingNativePhysical && getGame() != null && getGame().getPhase().isPhysical() && !attacks.isEmpty()
              && attacks.stream().anyMatch(action -> action.getEntityId() != entityId)) {
            sendFallbackPhysical(getGame(), attacks);
            return;
        }
        if (pendingNativePhysical && entityId == pendingPhysicalActor) {
            boolean ok = false;
            try (var ignored = LeagueSeat.bind(this)) {
                physical.beforeSubmit(this, entityId, attacks);
                ok = true;
            } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
                Game currentGame = getGame();
                physicalFailedRound = (currentGame != null) ? currentGame.getCurrentRound() : -1;
                notifyFallback("physical-submit", failure);
            } finally {
                pendingNativePhysical = false;
                pendingPhysicalActor = Entity.NONE;
            }
            if (!ok) {
                // The order no longer fits the game state, so Princess Fixed plays this turn.
                Game current = getGame();
                PhysicalOption fallback = fallbackPhysical();
                Vector<EntityAction> fallbackActions = (fallback != null) ? fallback.getVector() : new Vector<>(0);
                sendFallbackPhysical(current, fallbackActions);
                return;
            }
        }
        super.sendAttackData(entityId, withoutTurning(entityId, attacks));
    }

    PhysicalOption fallbackPhysical() {
        return super.calculatePhysicalTurn();
    }

    void sendFallbackPhysical(Game current, Vector<EntityAction> actions) {
        if (current == null || current != getGame() || !current.getPhase().isPhysical()) return;
        GameTurn turn = getMyTurn();
        if (turn == null) return;
        Entity actor = actions.isEmpty() ? null : current.getEntity(actions.firstElement().getEntityId());
        if (actor != null && actor.getOwnerId() == localPlayerNumber && !isRefusedThisPhase(actor)
              && turn.isValid(localPlayerNumber, actor, current)
              && actions.stream().allMatch(a -> a.getEntityId() == actor.getId())) {
            super.sendAttackData(actor.getId(), actions);
        } else {
            passForEligible(current, turn);
        }
    }

    private void passForEligible(Game game, GameTurn turn) {
        if (turn == null) return;
        Entity actor = null;
        for (Entity unit : game.inGameTWEntities()) {
            if (!turn.isValid(localPlayerNumber, unit, game) || !MixedTurns.available(game, unit)) continue;
            if (actor == null) actor = unit;
            if (!isRefusedThisPhase(unit)) { actor = unit; break; }
        }
        // If there is no local actor left, ask the server which turn we still owe.
        if (actor != null) super.sendAttackData(actor.getId(), new Vector<>());
        else requestFreshTurn();
    }

    @Override
    protected void deployMinefields() {
        if (KitCapabilities.privateSeat(getGame()) || !ConventionalMines.supported(getGame(), getLocalPlayer())) {
            super.deployMinefields();
            return;
        }
        var placements = ConventionalMines.choose(getGame(), getLocalPlayer());
        // The server forwards deployment to allies, but does not echo it
        // to the submitting client. Keep the same private selection IDs here.
        getGame().addMinefields(placements);
        getLocalPlayer().addMinefields(placements);
        sendDeployMinefields(placements);
        getLocalPlayer().setNbrMFConventional(0);
        sendPlayerInfo();
    }

    @Override
    protected void calculateDeployment() {
        if (KitCapabilities.privateSeat(getGame())) {
            super.calculateDeployment();
            return;
        }
        if (KitCapabilities.stability() && !manualDeploy) requestDeadline();
        if (manualDeploy) {
            if (tryManualDeploymentPrompt()) {
                return;
            }
            super.calculateDeployment();
            return;
        }
        Game currentGame = getGame();
        if (fixedPhase(currentGame)) {
            super.calculateDeployment();
            return;
        }
        try {
            GameTurn turn = currentGame.getTurnForPlayer(localPlayerNumber);
            Entity unit = getEntityToDeploy(turn);
            if (Wire6.mek(unit) && MixedUnits.commanded(unit) && programPlays()) {
                NativeDeployment.Placement order = programPlacement();
                if (order == null && !MixedUnits.active(currentGame)) {
                    order = NativeDeployment.choose(currentGame, unit);
                }
                // The server hands a turn back if it refuses a place; Princess Fixed knows of refused hexes.
                if (order != null && placed.add(getGameId() + ":" + currentGame.getCurrentRound() + ":" + order.actor())) {
                    recordDecision("DEPLOYMENT", order.actor(), "dest=" + order.hex() + " f=" + order.facing());
                    deploy(order.actor(), order.hex(), order.board(), order.facing(), order.elevation(),
                          List.of(), false);
                    return;
                }
            }
        } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
            notifyFallback("deployment", failure);
        }
        super.calculateDeployment();
    }

    /** The bot program's choice of unit, hex and facing, or null: then the unit goes where {@link NativeDeployment} puts it. */
    private NativeDeployment.Placement programPlacement() {
        String reason;
        try (var ignored = LeagueSeat.bind(this)) {
            Guests.prepare(getGame());
            NativeDeployment.Placement order = FieldOrders.deploymentMenu(getGame()) ? FieldOrders.deploy(this) : DeployWire.choose(this);
            return order;
        } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
            if (failure instanceof InterruptedException) {
                Thread.currentThread().interrupt();
            }
            LOGGER.warn("{}: [{}] the bot program placed no unit: {}", getName(), role, failure.toString());
            reason = humanFallbackReason(failure, failure.getMessage());
        }
        if (MixedUnits.active(getGame())) mixedFailure(reason);
        else BotDecisionLog.record(getGame(), getGame().getCurrentRound(), "deployment", activeTurnEntityId(), aiType.displayName(), true, reason, "");
        return null;
    }

    private boolean tryManualDeploymentPrompt() {
        ClientGUI gui = uiRef;
        if (gui == null || gui.getFrame() == null) {
            return false;
        }
        Game currentGame = getGame();
        GameTurn turn = getMyTurn();
        Entity unit = getEntityToDeploy(turn);
        if (!Wire6.mek(unit)) {
            return false;
        }
        var board = currentGame.getBoard(unit);
        if (board == null || board.getWidth() <= 0 || board.getHeight() <= 0) {
            return false;
        }
        AtomicReference<NativeDeployment.Placement> chosen = new AtomicReference<>();
        Runnable prompt = () -> {
            var x = new JSpinner(new SpinnerNumberModel(1, 1, board.getWidth(), 1));
            var y = new JSpinner(new SpinnerNumberModel(1, 1, board.getHeight(), 1));
            var facing = new JComboBox<>(COMPASS_FACINGS);
            JPanel form = new JPanel(new GridLayout(0, 2, 8, 5));
            form.add(new JLabel("Unit"));
            form.add(new JLabel(unit.getDisplayName()));
            form.add(new JLabel("Hex column"));
            form.add(x);
            form.add(new JLabel("Hex row"));
            form.add(y);
            form.add(new JLabel("Facing"));
            form.add(facing);
            int choice = JOptionPane.showConfirmDialog(gui.getFrame(), form, "Deploy " + aiType.displayName(),
                  JOptionPane.OK_CANCEL_OPTION, JOptionPane.PLAIN_MESSAGE);
            if (choice == JOptionPane.OK_OPTION) {
                Coords site = new Coords((Integer) x.getValue() - 1, (Integer) y.getValue() - 1);
                chosen.set(new NativeDeployment.Placement(unit.getId(), site, unit.getBoardId(),
                      Math.max(0, facing.getSelectedIndex()), 0));
            }
        };
        // BotClient holds its monitor during calculation. Never wait for Swing under that monitor.
        int player = localPlayerNumber, round = currentGame.getCurrentRound(), actor = unit.getId();
        Object reports = currentGame.getAllReports();
        promptLater(() -> deploymentCurrent(currentGame, reports, round, player, actor), prompt, () -> {
            NativeDeployment.Placement order = chosen.get();
            Entity now = currentGame.getEntity(actor);
            if (order == null || now.getBoardId() != order.board()
                  || !NativeDeployment.legal(currentGame, now, order.hex(), order.board())) super.calculateDeployment();
            else {
                if (logAtSend()) {
                    matchOrderTurn();
                    manualOrder = true;
                }
                deploy(actor, order.hex(), order.board(), order.facing(), order.elevation(), List.of(), false);
            }
            flushConn();
        });
        return true;
    }

    boolean deploymentCurrent(Game game, Object reports, int round, int player, int actor) {
        if (closed || !isConnected() || getGame() != game || game.getAllReports() != reports
              || !game.getPhase().isDeployment() || game.getCurrentRound() != round
              || player != localPlayerNumber || !isMyTurn()) return false;
        GameTurn current = getMyTurn();
        Entity unit = game.getEntity(actor);
        return unit != null && unit.getOwnerId() == player && !unit.isDeployed()
              && unit.shouldDeploy(game.getRoundCount()) && current != null && current.isValid(player, unit, game);
    }

    private volatile long promptNumber;

    void promptLater(java.util.function.BooleanSupplier current, Runnable prompt, Runnable submit) {
        long number = ++promptNumber;
        SwingUtilities.invokeLater(() -> {
            try {
                if (number == promptNumber && current.getAsBoolean()) prompt.run();
            } catch (RuntimeException failure) { notifyFallback("manual-deployment", failure); }
            Thread.startVirtualThread(() -> {
                synchronized (this) {
                    if (number != promptNumber) return;
                    try {
                        if (current.getAsBoolean()) {
                            submit.run();
                            return;
                        }
                    } catch (RuntimeException failure) {
                        notifyFallback("manual-deployment", failure);
                    }
                    if (!closed && isConnected() && getGame().getPhase().isDeployment() && isMyTurn()) retryDeployment();
                }
            });
        });
    }

    private boolean passingMeks;

    /** The unit that PrincessFixed would move now if the Meks that the program commands were not there, or null. */
    Entity otherToMove() {
        passingMeks = true;
        try {
            var other = super.getEntityToMove();
            return MixedUnits.commanded(other) ? null : GroundVehicles.candidate(this, other);
        } finally {
            passingMeks = false;
        }
    }

    @Override
    public boolean isRefusedThisPhase(Entity entity) {
        return passingMeks && MixedUnits.commanded(entity) || super.isRefusedThisPhase(entity);
    }

    @Override
    Entity getEntityToMove() {
        if (fixedMove || KitCapabilities.privateSeat(getGame())) return super.getEntityToMove();
        Game currentGame = getGame();
        if (currentGame != null && currentGame.getPhase().isMovement() && noEnemyLeft()) {
            Entity first = MixedTurns.first(currentGame, getMyTurn());
            return (first != null) ? first : super.getEntityToMove();
        }
        if (!closed && currentGame != null && currentGame.getPhase().isMovement() && programPlays()) {
            try (var ignored = LeagueSeat.bind(this)) {
                Guests.prepare(currentGame);
                if (FieldOrders.movementMenu(currentGame)) {
                    Entity chosen = FieldOrders.actor(this);
                    if (chosen != null) return chosen;
                    return super.getEntityToMove();
                }
                if (MixedUnits.active(currentGame) && currentGame.getEntitiesVector().stream().noneMatch(e ->
                      MixedUnits.commanded(e) && e.getOwnerId() == localPlayerNumber && !e.isDone() && !e.isImmobile()
                      && !isRefusedThisPhase(e) && (BotWire.waiting(currentGame, e) || e.isDeployed() && !e.isOffBoard())
                      && getMyTurn().isValidEntity(e, currentGame) && MixedTurns.available(currentGame, e))) {
                    var forced = MixedUnits.actors(this, getMyTurn()).stream().filter(Entity::isImmobile).findFirst();
                    if (forced.isPresent()) return forced.get();
                    if (FieldOrders.enabled()) {
                        var entry = FieldOrders.entryActor(this);
                        if (entry != null) return entry;
                    }
                    return GroundVehicles.candidate(this, super.getEntityToMove());
                }
                Entity selected;
                try {
                    selected = BotWire.activate(this, getEntitiesOwned(), this::isRefusedThisPhase);
                } catch (RuntimeException | LeagueSeat.Refusal failure) {
                    if (!withoutGuests(currentGame, failure)) throw failure;
                    selected = BotWire.activate(this, getEntitiesOwned(), this::isRefusedThisPhase);
                }
                if (selected != null) {
                    return selected;
                }
            } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
                if (failure instanceof InterruptedException) {
                    Thread.currentThread().interrupt();
                }
                notifyFallback("movement-activate", failure);
            }
        }
        return super.getEntityToMove();
    }

    /** Whether the program refused a request that described guests as Meks. They are contacts from now on, and the turn can be asked for again. */
    private boolean withoutGuests(Game game, Throwable failure) {
        if (!String.valueOf(failure.getMessage()).contains("worker refused request") || !Guests.any(game) || !Guests.withdraw(game)) return false;
        LOGGER.warn("{}: a guest's sheet was refused: {}", getName(), failure.getMessage());
        return true;
    }

    private void askFocus() {
        Runnable request = focus;
        focus = null;
        if (request == null || closed || !programPlays()) return;
        try (var ignored = LeagueSeat.bind(this)) {
            request.run();
        } catch (RuntimeException | LeagueSeat.Refusal | LinkageError failure) {
            notifyFallback("movement-init", failure);
        }
    }

    @Override
    protected MovePath calculateMoveTurn() {
        if (KitCapabilities.privateSeat(getGame())) return super.calculateMoveTurn();
        try {
            askFocus();
            return chooseMove();
        } finally {
            fixedMove = false;
        }
    }

    private SquadOrders.Option squadOrder(Game game, BattleArmor actor) {
        try {
            var hold = SquadOrders.attachedHold(game, actor);
            if (hold != null) return hold;
            var menu = SquadOrders.menu(game, actor, role);
            var answer = askNative(verifiedExecutable().toString(), menu.request());
            if (getGame() != game || isRefusedThisPhase(actor)) throw new IOException("stale squad turn");
            return menu.resolve(game, answer);
        } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
            if (failure instanceof InterruptedException) Thread.currentThread().interrupt();
            notifyFallback(game.getPhase().name(), failure);
            return null;
        }
    }

    @Override
    boolean unloadStranded(Entity unit) {
        if (KitCapabilities.stability() && RideOrders.enabled() && unit instanceof BattleArmor squad
              && programPlays() && hasLiveEnemy()) {
            try {
                var game = getGame();
                var menu = RideOrders.stranded(game, squad, role);
                if (menu != null) {
                    var reply = askNative(verifiedExecutable().toString(), menu.request());
                    if (game != getGame()) throw new IOException("stale passenger turn");
                    var choice = menu.resolve(game, reply);
                    BotDecisionLog.order(game, unit.getId(), aiType.displayName(), "native", false, "",
                          "RIDE1 stranded " + choice.action());
                    return choice.action().equals("UNLOAD");
                }
            } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
                if (failure instanceof InterruptedException) Thread.currentThread().interrupt();
                notifyFallback("movement", failure);
            }
        }
        return super.unloadStranded(unit);
    }

    private MovePath chooseMove() {
        Game currentGame = getGame();
        if (RideOrders.enabled() && !FieldOrders.movementMenu(currentGame) && MixedUnits.active(currentGame) && hasLiveEnemy() && programPlays()) {
            try {
                var ride = RideOrders.order(this, currentGame, getMyTurn());
                if (ride != null) {
                    recordDecision("MOVEMENT", ride.pair().host().getId(), ride.summary());
                    return ride.choice().path();
                }
            } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
                if (failure instanceof InterruptedException) Thread.currentThread().interrupt();
                notifyFallback("movement", failure);
                fixedMove = true;
                return super.calculateMoveTurn();
            }
        }
        if (noEnemyLeft()) {
            Entity entity = getEntityToMove();
            if (entity == null) return null;
            MovePath hold = new MovePath(currentGame, entity);
            if (ownsEmptyOrder(currentGame, entity, true)) recordDecision("MOVEMENT", entity.getId(), moveSummary(hold));
            return hold;
        }
        if (programPlays()) {
            try (var ignored = LeagueSeat.bind(this)) {
                Guests.prepare(currentGame);
                Entity entity = getEntityToMove();
                if (entity == null) {
                    return null;
                }
                if (FieldOrders.moving(currentGame, entity)) return fieldMove(entity);
                if (MixedUnits.active(currentGame) && MixedUnits.commanded(entity) && entity.isImmobile()) {
                    MovePath hold = new MovePath(currentGame, entity);
                    recordDecision("MOVEMENT", entity.getId(), moveSummary(hold));
                    return hold;
                }
                if (MixedUnits.active(currentGame) && GroundVehicles.commands(entity)) return vehicleMove(entity);
                // Keep the shared ACT/WAITS decision. Only replace the selected squad's path.
                if (entity instanceof BattleArmor squad && canMoveSquad(currentGame, squad))
                    return squadMove(currentGame, squad);
                MovePath path = MixedUnits.active(currentGame) && !MixedUnits.commanded(entity)
                      ? super.continueMovementFor(entity) : chooseNative(currentGame, entity);
                if (path != null) {
                    if (path.getEntity().isGround()) {
                        getMemory().getFriendlyHeatMap().updateTrackers(path);
                    }
                    if (!MixedUnits.active(currentGame) || MixedUnits.commanded(entity))
                        recordDecision("MOVEMENT", path.getEntity().getId(), moveSummary(path));
                    return path;
                }
            } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
                if (failure instanceof InterruptedException) {
                    Thread.currentThread().interrupt();
                }
                notifyFallback("movement", failure);
            }
        }
        fixedMove = true; // Princess calls both getEntityToMove and continueMovementFor virtually.
        return super.calculateMoveTurn();
    }

    @Override
    protected MovePath continueMovementFor(final Entity entity) {
        if (fixedMove || KitCapabilities.privateSeat(getGame())) return super.continueMovementFor(entity);
        askFocus();
        return continueMove(entity);
    }

    private MovePath chooseNative(Game game, Entity entity) {
        try {
            return ConventionalMines.dispense(game, entity, BotWire.choose(this, entity));
        } catch (RuntimeException | LeagueSeat.Refusal failure) {
            if (!withoutGuests(game, failure)) throw failure;
            return ConventionalMines.dispense(game, entity, BotWire.choose(this, entity));
        }
    }

    private MovePath fieldMove(Entity entity) throws Exception {
        var path = FieldOrders.move(this, entity);
        recordDecision("MOVEMENT", entity.getId(), moveSummary(path));
        return path;
    }

    private MovePath vehicleMove(Entity entity) throws Exception {
        var order = GroundVehicles.choose(this, entity);
        recordDecision("MOVEMENT", entity.getId(), order.row());
        return order.path();
    }

    private boolean canMoveSquad(Game game, BattleArmor squad) {
        return SquadOrders.enabled() && MixedUnits.active(game) && SquadOrders.supported(squad)
              && MixedTurns.available(game, squad) && !isRefusedThisPhase(squad);
    }

    private MovePath squadMove(Game game, BattleArmor squad) {
        var order = squadOrder(game, squad);
        if (order == null) return super.continueMovementFor(squad);
        recordDecision("MOVEMENT", squad.getId(), order.summary());
        return order.path();
    }

    private MovePath continueMove(final Entity entity) {
        Objects.requireNonNull(entity, "Entity is null.");
        Game currentGame = getGame();
        if (noEnemyLeft()) {
            MovePath hold = new MovePath(currentGame, entity);
            if (ownsEmptyOrder(currentGame, entity, true)) recordDecision("MOVEMENT", entity.getId(), moveSummary(hold));
            return hold;
        }
        if (MixedUnits.active(currentGame) && MixedUnits.commanded(entity) && entity.isImmobile()) {
            MovePath hold = new MovePath(currentGame, entity);
            recordDecision("MOVEMENT", entity.getId(), moveSummary(hold));
            return hold;
        }
        // Individual initiative names the unit even on its first move.
        if (KitCapabilities.stability() && entity instanceof BattleArmor squad && entity.mpUsed == 0
              && canMoveSquad(currentGame, squad) && programPlays()) return squadMove(currentGame, squad);
        boolean nativeEligible = !closed && currentGame != null && currentGame.getPhase().isMovement()
              && (!MixedUnits.active(currentGame) || MixedUnits.commanded(entity) || GroundVehicles.commands(entity) || FieldOrders.moving(currentGame, entity))
              && (entity.isDeployed() && entity.getPosition() != null || (MixedUnits.active(currentGame) || FieldOrders.enabled()) && BotWire.waiting(currentGame, entity) || FieldOrders.entering(currentGame, entity))
              && (entity.mpUsed > 0 || currentGame.getTurn() instanceof SpecificEntityTurn || MixedUnits.active(currentGame));
        if (nativeEligible && programPlays()) {
            try (var ignored = LeagueSeat.bind(this)) {
                Guests.prepare(currentGame);
                if (FieldOrders.moving(currentGame, entity)) return fieldMove(entity);
                if (MixedUnits.active(currentGame) && GroundVehicles.commands(entity)) return vehicleMove(entity);
                MovePath path = chooseNative(currentGame, entity);
                if (path != null) {
                    recordDecision("MOVEMENT", path.getEntity().getId(), moveSummary(path));
                    return path;
                }
            } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
                if (failure instanceof InterruptedException) {
                    Thread.currentThread().interrupt();
                }
                notifyFallback("movement-continue", failure);
            }
        }
        return super.continueMovementFor(entity);
    }

    private String staleTurn = "";

    @Override
    protected void calculateFiringTurn() {
        if (KitCapabilities.privateSeat(getGame())) {
            super.calculateFiringTurn();
            return;
        }
        if (!noEnemyLeft() && TargetMenu.selected(getGame()) && TargetMenu.excluded(getGame())) {
            mixedFailure("simultaneous fire of more than two players");
            super.calculateFiringTurn();
            return;
        }
        askFocus();
        Game currentGame = getGame();
        BattleArmor squad = SquadOrders.candidate(this, currentGame, getMyTurn());
        if (squad != null && programPlays()) {
            var order = squadOrder(currentGame, squad);
            if (order == null) {
                if (BlindFire.active(currentGame) && !isMyTurn()) return;
                super.calculateFiringTurn();
                return;
            }
            var actions = new Vector<EntityAction>(order.shots());
            recordDecision("FIRING", squad.getId(), order.summary());
            sendAttackData(squad.getId(), actions);
            fireAccepted();
            return;
        }
        if (noEnemyLeft()) {
            Entity emptyActor = getEntityToFire(getFireControlState());
            if (emptyActor == null) {
                emptyActor = MixedTurns.first(currentGame, getMyTurn());
            }
            if (emptyActor != null) {
                if (isRefusedThisPhase(emptyActor)) passForEligible(currentGame, getMyTurn());
                else {
                    var pass = new Vector<EntityAction>();
                    if (ownsEmptyOrder(currentGame, emptyActor, false)) {
                        recordDecision("FIRING", emptyActor.getId(), fireSummary(getGame(), pass));
                    }
                    sendAttackData(emptyActor.getId(), pass);
                }
                return;
            }
        }
        if (currentGame != null && programPlays()) {
            int slot = calculationIndex();
            try (var ignored = LeagueSeat.bind(this)) {
                Wire6.recall(currentGame);
                Guests.prepare(currentGame);
                List<Entity> pool = GroundVehicles.firingPool(this, BotWire.firePool(this, currentGame));
                if (pool.isEmpty()) {
                    Entity empty = WindowOrders.emptyShooter(this);
                    if (empty != null && BlindFire.eligible(currentGame,empty) && isMyTurn()) {
                        fireMixed(currentGame, new MixedUnits.Order(empty, new Vector<>()));
                        return;
                    }
                }
                if (X6.mines(currentGame)) {
                    for (Entity layer : pool) if (layer.isLayingMines()) {
                        var pass = new Vector<EntityAction>();
                        if (BlindFire.active(currentGame) && (slot != calculationIndex() || !BlindFire.eligible(currentGame, layer)))
                            throw new BlindFire.Stale();
                        // Empty attacks have no server action. Preserve this
                        // turn for the next shooter on the same side.
                        if (MixedUnits.commanded(layer)) BotWire.noteTurn(currentGame, layer);
                        boolean mixedPass = MixedUnits.active(currentGame);
                        if (mixedPass) recordDecision("FIRING", layer.getId(), fireSummary(getGame(), pass));
                        sendAttackData(layer.getId(), pass);
                        fireAccepted();
                        if (!mixedPass) recordDecision("FIRING", layer.getId(), fireSummary(getGame(), pass));
                        return;
                    }
                }
                if (!pool.isEmpty()) {
                    if (FieldOrders.firingMenu(currentGame)) {
                        fireMixed(currentGame, MixedUnits.choose(this, FieldOrders.ballot(currentGame, pool), false, true));
                        return;
                    }
                    boolean mixed = MixedUnits.active(currentGame);
                    boolean vehicles = pool.stream().anyMatch(GroundVehicles::fires);
                    var weighed = mixed ? MixedUnits.choose(this, pool, false, vehicles) : null;
                    if (weighed != null && GroundVehicles.fires(weighed.actor())) {
                        fireMixed(currentGame, weighed);
                        return;
                    }
                    // The offered menu compares targets of every kind. A Mek, or nothing, as its answer goes to the
                    // full planner of volleys at Meks, which knows twists and combinations.
                    boolean full = weighed != null && !weighed.atOther(currentGame)
                          && TargetMenu.enabled(currentGame, pool.getFirst()) && MixedUnits.enemyMek(currentGame, pool.getFirst());
                    if (weighed != null && !full) {
                        fireMixed(currentGame, weighed);
                        return;
                    }
                    BotWire.Turn nativeFire;
                    try {
                        nativeFire = BotWire.fireTurn(this, pool.getFirst());
                    } catch (RuntimeException | LeagueSeat.Refusal failure) {
                        if (failure instanceof BlindFire.Stale) throw failure;
                        if (!full && Guests.any(currentGame)) {
                            // MegaMek and the planner can differ on a shot at a guest. The menu holds only shots that MegaMek allows.
                            BlindFire.after(currentGame, () -> LOGGER.warn("The volley planner refused beside a guest", failure));
                            fireMixed(currentGame, MixedUnits.choose(this, pool, false, true));
                            return;
                        }
                        if (!full) throw failure;
                        BlindFire.after(currentGame, () -> LOGGER.warn("The volley planner refused, the mixed menu's order stands", failure));
                        nativeFire = null;
                    }
                    if (full && (nativeFire == null || nativeFire.shooter() == null || nativeFire.plan() == null)) {
                        fireMixed(currentGame, MixedUnits.choose(this, List.of(weighed.actor()), false));
                        return;
                    }
                    if (nativeFire != null && nativeFire.shooter() != null && nativeFire.plan() != null) {
                        List<EntityAction> actions = nativeFire.plan().actions();
                        if (full && nativeFire.shooter().getId() != weighed.actor().getId()) {
                            // The planner took another Mek first. Its own best target may be no Mek.
                            var own = MixedUnits.choose(this, List.of(nativeFire.shooter()), false);
                            if (own != null && own.atOther(currentGame)) {
                                fireMixed(currentGame, own);
                                return;
                            }
                        }
                        Entity chosen = nativeFire.shooter();
                        // The server's echo of a turned turret replaces the unit's object: only its number stays.
                        Entity present = currentGame.getEntity(chosen.getId());
                        if (BlindFire.active(currentGame) && (slot != calculationIndex() || present == null
                              || !BlindFire.eligible(currentGame, present)))
                            throw new BlindFire.Stale();
                        Wire6.remember(currentGame, chosen, actions);
                        if (mixed) recordDecision("FIRING", chosen.getId(), fireSummary(getGame(), actions));
                        sendAttackData(chosen.getId(), new Vector<>(actions));
                        fireAccepted();
                        if (!mixed) recordDecision("FIRING", chosen.getId(), fireSummary(getGame(), actions));
                        return;
                    }
                }
            } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
                if (failure instanceof InterruptedException) {
                    Thread.currentThread().interrupt();
                }
                if (failure instanceof BlindFire.Stale) {
                    if (!isMyTurn() || !BlindFire.active(currentGame) || slot != calculationIndex()) return;
                    String turn = currentGame.getCurrentRound() + ":" + slot + ":"
                          + BlindFire.remaining(currentGame, getLocalPlayer().getId());
                    if (!turn.equals(staleTurn)) {
                        staleTurn = turn;
                        requestFreshTurn();
                        return;
                    }
                    // One fresh start a turn. After a second one nobody would answer.
                    List<Entity> pool = BotWire.firePool(this, currentGame);
                    if (!pool.isEmpty()) BotWire.noteTurn(currentGame, pool.getFirst());
                }
                notifyFallback("firing", failure);
            }
        }
        if (!BlindFire.active(currentGame) || isMyTurn()) super.calculateFiringTurn();
    }

    private void fireMixed(Game currentGame, MixedUnits.Order order) {
        if (order == null) throw new IllegalArgumentException("no mixed volley");
        MixedUnits.load(this, order);
        if (MixedUnits.commanded(order.actor())) BotWire.noteTurn(currentGame, order.actor());
        recordDecision("FIRING", order.actor().getId(), fireSummary(getGame(), order.actions()));
        sendAttackData(order.actor().getId(), order.actions());
        fireAccepted();
    }

    @Override
    protected PhysicalOption calculatePhysicalTurn() {
        if (KitCapabilities.privateSeat(getGame()) || fixedPhase(getGame())) return super.calculatePhysicalTurn();
        askFocus();
        Game currentGame = getGame();
        if (noEnemyLeft()) {
            if (MixedUnits.active(currentGame) || KitCapabilities.stability()) {
                var pool = MixedUnits.actors(this, getMyTurn());
                if (!pool.isEmpty()) {
                    Entity actor = pool.getFirst();
                    var pass = new MixedUnits.Order(actor, new Vector<>()).physical();
                    recordDecision("PHYSICAL", actor.getId(), physicalSummary(pass));
                    return pass;
                }
            }
            return null;
        }
        if (!closed && currentGame != null && currentGame.getPhase().isPhysical()
              && physicalFailedRound != currentGame.getCurrentRound() && programPlays()) {
            try (var ignored = LeagueSeat.bind(this)) {
                Guests.prepare(currentGame);
                if (currentGame.getCurrentRound() != physicalRound) {
                    resetPhysicalForRound(currentGame.getCurrentRound());
                }
                Entity hint = MixedTurns.first(currentGame, getMyTurn());
                if (FieldOrders.attackMenu(currentGame)) {
                    var actors = MixedUnits.actors(this, getMyTurn());
                    if (actors.isEmpty()) return super.calculatePhysicalTurn();
                    var order = MixedUnits.choose(this, FieldOrders.ballot(currentGame, actors), true, true);
                    var option = order.physical();
                    recordDecision("PHYSICAL", order.actor().getId(), physicalSummary(option));
                    return option;
                }
                if (MixedUnits.active(currentGame)) {
                    var pool = MixedUnits.actors(this, getMyTurn());
                    if (pool.isEmpty()) return super.calculatePhysicalTurn();
                    hint = pool.getFirst();
                    if (MixedUnits.physicalMenu(currentGame) || !MixedUnits.enemyMek(currentGame, hint)) {
                        var ordinary = pool.stream().filter(a -> MixedUnits.mekOpponent(currentGame, a)).findFirst();
                        if (ordinary.isPresent() && currentGame.getChargesVector().stream()
                              .noneMatch(megamek.common.actions.PushAttackAction.class::isInstance)) {
                            // The sheet menu weighs every actor's blows at Meks and at the others together. A Mek
                            // as the best target, or none, goes to the full planner with its pushes and clubs.
                            var weighed = TargetMenu.enabled(currentGame, ordinary.get())
                                  ? MixedUnits.choose(this, pool, true) : null;
                            if (weighed != null && weighed.atOther(currentGame)) {
                                var option = weighed.physical();
                                recordDecision("PHYSICAL", weighed.actor().getId(), physicalSummary(option));
                                return option;
                            }
                            var planner = new LeaguePhysical();
                            PhysicalOption option;
                            try {
                                option = planner.choose(this, ordinary.get(), role);
                            } catch (RuntimeException | LeagueSeat.Refusal failure) {
                                if (!Guests.any(currentGame)) throw failure;
                                LOGGER.warn("The physical planner refused beside a guest", failure);
                                var order = MixedUnits.choose(this, pool, true);
                                recordDecision("PHYSICAL", order.actor().getId(), physicalSummary(order.physical()));
                                return order.physical();
                            }
                            recordDecision("PHYSICAL", planner.preparedActor(), physicalSummary(option));
                            return option;
                        }
                        var order = MixedUnits.choose(this, pool, true);
                        var option = order.physical();
                        recordDecision("PHYSICAL", order.actor().getId(), physicalSummary(option));
                        return option;
                    }
                }
                if (hint != null) {
                    PhysicalOption option = physical.choose(this, hint, role);
                    int actor = physical.preparedActor();
                    Entity chosen = currentGame.getEntity(actor);
                    if (option != null && chosen != null && chosen.getOwnerId() == localPlayerNumber) {
                        pendingNativePhysical = true;
                        pendingPhysicalActor = actor;
                        recordDecision("PHYSICAL", actor, physicalSummary(option));
                        return option;
                    }
                }
            } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
                if (failure instanceof InterruptedException) {
                    Thread.currentThread().interrupt();
                }
                physicalFailedRound = currentGame.getCurrentRound();
                pendingNativePhysical = false;
                pendingPhysicalActor = Entity.NONE;
                notifyFallback("physical", failure);
            }
        }
        return super.calculatePhysicalTurn();
    }

    @Override
    protected void disconnected() {
        retireNativeResources();
        super.disconnected();
    }

    @Override
    public synchronized void die() {
        retireNativeResources();
        super.die();
    }

    private void retireNativeResources() {
        closed = true;
        synchronized (this) { watchBoard(null); }
        focus = null;
        BotWire.release(getGame());
        pendingNativePhysical = false;
        pendingPhysicalActor = Entity.NONE;
        closeWorker();
        cleanupWorkerDirectory();
    }
}
