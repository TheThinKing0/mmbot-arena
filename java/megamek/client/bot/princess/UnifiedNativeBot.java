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
    private final long planningSeed;

    private volatile ClientGUI uiRef;
    private volatile Path verifiedExe;
    volatile String verifiedSha256;
    private volatile String exeFailure;
    private volatile boolean exeChecked;

    private final Object workerLock = new Object();
    private NativeSeatWorker worker;
    private Path workerRootDir;
    private final AtomicInteger workerAttempt = new AtomicInteger();

    private volatile boolean closed;
    private volatile LeaguePhysical physical = new LeaguePhysical();
    private volatile int physicalRound = -1;
    private volatile int physicalFailedRound = -1;
    private volatile boolean pendingNativePhysical;
    private volatile int pendingPhysicalActor = Entity.NONE;
    private volatile int physicalEchoCount;

    /** The units given a place, by game, round and unit. */
    private final java.util.Set<String> placed = ConcurrentHashMap.newKeySet();

    private Board checkedBoard;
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
        this.manualDeploy = manualDeploy;
        this.planningSeed = resolvePlanningSeed();
        // Failure is not fatal: Princess Fixed plays instead.
        if (ensureExecutableVerified()) {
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
        if (closed) {
            throw new IOException(aiType.displayName() + " worker bot is closed.");
        }
        Path verified = verifiedExecutable();
        if (!Path.of(exe).toRealPath().equals(verified)) {
            throw new IOException(aiType.displayName() + " worker executable path differs from verified executable.");
        }
        try {
            NativeSeatWorker active = ensureWorker(verified);
            String reply = active.request(state, extra);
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
            if (closed) {
                throw new IOException(aiType.displayName() + " worker bot is closed.");
            }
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
            }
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
        String detail = (reason != null && reason.getMessage() != null && !reason.getMessage().isBlank())
              ? reason.getMessage()
              : (reason != null ? reason.getClass().getSimpleName() : "unsupported state");
        String phaseLabel = humanPhaseLabel(phaseKey);
        String humanReason = humanFallbackReason(reason, detail);
        int round = (getGame() != null) ? getGame().getCurrentRound() : -1;
        BotDecisionLog.record(round, phaseLabel, activeTurnEntityId(), aiType.displayName(), true, humanReason, "");
        LOGGER.warn("{}: [{}] native {} fallback to Princess Fixed: {}", getName(), role, phaseKey, detail);
        // Once per round for each reason.
        if (notices.add(getGameId() + ":" + round + ":" + humanReason)) {
            say("Princess Fixed played a turn for " + aiType.displayName() + " (" + phaseLabel + ": " + humanReason + ").");
        }
    }

    private String getGameId() {
        Game currentGame = getGame();
        return (currentGame == null) ? "" : currentGame.getUUIDString();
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
        if (message != null && message.startsWith("/") && !message.startsWith("/" + RadioCommand.COMMAND_NAME)) {
            super.sendChat(message);
        } else {
            LOGGER.info("{}: {}", getName(), message);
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

    private void recordDecision(String phase, int entityId, String summary) {
        try {
            int round = (getGame() != null) ? getGame().getCurrentRound() : -1;
            BotDecisionLog.record(round, phase, entityId, aiType.displayName(), false, "", summary);
        } catch (Throwable ignored) {
            // Recording must never disturb play.
        }
    }

    private static String moveSummary(MovePath path) {
        try {
            Coords dest = path.getFinalCoords();
            String pos = (dest != null) ? ("(" + dest.getX() + "," + dest.getY() + ")") : "(-,-)";
            String type = (path.getLastStepMovementType() != null)
                  ? path.getLastStepMovementType().name()
                  : "MOVE_NONE";
            return "dest=" + pos + " f=" + path.getFinalFacing() + " mp=" + path.getMpUsed() + " " + type;
        } catch (Throwable ignored) {
            return "move";
        }
    }

    private static String fireSummary(List<EntityAction> actions) {
        try {
            int targetId = -1;
            int weapons = 0;
            if (actions != null) {
                for (EntityAction action : actions) {
                    if (action instanceof AbstractAttackAction attack) {
                        if (targetId < 0) {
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
            if (option != null && option.toAction() != null) {
                AbstractAttackAction action = option.toAction();
                targetId = action.getTargetId();
                attackKind = action.getClass().getSimpleName();
            }
            return "kind=" + attackKind + " target=" + targetId + " actions=" + type;
        } catch (Throwable ignored) {
            return "physical";
        }
    }

    /** Why Princess Fixed plays this whole game, or null. The bot programs cannot play it: they would not see all of it. */
    private synchronized String wholeGameReason() {
        Game currentGame = getGame();
        if (currentGame == null) {
            return null;
        }
        // Once found, a reason holds to the end of the game.
        String id = currentGame.getUUIDString();
        if (!id.equals(reasonGame)) {
            gameReason = null;
            checkedBoard = null;
            reasonGame = id;
        }
        if (gameReason == null) {
            Board board = currentGame.getBoard();
            String terrain = (board != checkedBoard && board != null) ? LobbyCompatibility.unknownTerrain(board) : null;
            checkedBoard = board;
            String whole = LobbyCompatibility.wholeGame(currentGame);
            int meks = LobbyCompatibility.tooMany(currentGame);
            if (currentGame.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND)) {
                gameReason = "Double Blind is on";
            } else if (terrain != null) {
                gameReason = "the board has " + terrain;
            } else if (meks > 0) {
                gameReason = "it has " + meks + " Meks, and the new bots play games with up to " + LobbyCompatibility.MOST_MEKS;
            } else if (whole != null) {
                gameReason = whole.substring(0, 1).toLowerCase(Locale.ROOT) + whole.substring(1);
            }
        }
        return gameReason;
    }

    /** Whether the bot program is asked at all. Says so once per game if it is not. */
    private boolean programPlays() {
        if (closed) {
            return false;
        }
        String reason = wholeGameReason();
        if (reason == null) {
            return ensureExecutableVerified();
        }
        Game currentGame = getGame();
        if (notices.add(getGameId())) {
            LOGGER.warn("{}: Princess Fixed plays this whole game: {}", getName(), reason);
            BotDecisionLog.record(currentGame.getCurrentRound(), "GAME", -1, aiType.displayName(), true, reason, "");
            say("Princess Fixed plays this whole game for " + aiType.displayName() + ": " + reason + ".");
        }
        return false;
    }

    /** No enemy unit is left. Never true under Double Blind, where this client is not told of enemies it does not see. */
    private boolean noEnemyLeft() {
        return !closed && getGame() != null && wholeGameReason() == null && !hasLiveEnemy();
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
        super.initMovement();
        if (!programPlays() || noEnemyLeft() || !hasUnit()) {
            return;
        }
        try (var ignored = LeagueSeat.bind(this)) {
            BotWire.roundStart(this);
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
                mek.setAutoEject(false);
                sendUpdateEntity(mek);
            }
        }
    }

    @Override
    public void changePhase(GamePhase phase) {
        if (phase != null && phase.isInitiativeReport() && !closed) {
            switchOffAutomaticEjection();
        }
        if (phase != null && phase.isPhysical()) {
            int round = (getGame() != null) ? getGame().getCurrentRound() : -1;
            resetPhysicalForRound(round);
        }
        super.changePhase(phase);
    }

    @Override
    protected void changeTurnIndex(int index, int prevPlayerId) {
        Game currentGame = getGame();
        if (!closed && currentGame != null && currentGame.getPhase().isPhysical()) {
            int round = currentGame.getCurrentRound();
            if (round != physicalRound) {
                resetPhysicalForRound(round);
            }
            if (physicalFailedRound != round && programPlays()) {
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
        Game currentGame = getGame();
        if (!closed && currentGame != null && currentGame.getPhase().isPhysical()
              && physicalFailedRound != currentGame.getCurrentRound() && programPlays()) {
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
        if (unit == null || !currentGame.getPhase().isOffboard() || !programPlays()) {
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
                PhysicalOption fallback = super.calculatePhysicalTurn();
                Vector<EntityAction> fallbackActions = (fallback != null) ? fallback.getVector() : new Vector<>(0);
                super.sendAttackData(entityId, fallbackActions);
                return;
            }
        }
        super.sendAttackData(entityId, withoutTurning(entityId, attacks));
    }

    @Override
    protected void calculateDeployment() {
        if (manualDeploy) {
            if (tryManualDeploymentPrompt()) {
                return;
            }
            super.calculateDeployment();
            return;
        }
        try {
            Game currentGame = getGame();
            GameTurn turn = currentGame.getTurnForPlayer(localPlayerNumber);
            Entity unit = getEntityToDeploy(turn);
            if (unit instanceof BipedMek && programPlays()) {
                NativeDeployment.Placement order = programPlacement();
                if (order == null) {
                    order = NativeDeployment.choose(currentGame, unit);
                }
                // The server hands a turn back if it refuses a place; Princess Fixed knows of refused hexes.
                if (order != null && placed.add(getGameId() + ":" + currentGame.getCurrentRound() + ":" + order.actor())) {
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
            NativeDeployment.Placement order = DeployWire.choose(this);
            if (order != null) {
                recordDecision("DEPLOYMENT", order.actor(), "dest=" + order.hex() + " f=" + order.facing());
            }
            return order;
        } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
            if (failure instanceof InterruptedException) {
                Thread.currentThread().interrupt();
            }
            LOGGER.warn("{}: [{}] the bot program placed no unit: {}", getName(), role, failure.toString());
            reason = humanFallbackReason(failure, failure.getMessage());
        }
        BotDecisionLog.record(getGame().getCurrentRound(), "deployment", activeTurnEntityId(), aiType.displayName(), true, reason, "");
        return null;
    }

    private boolean tryManualDeploymentPrompt() {
        ClientGUI gui = uiRef;
        if (gui == null || gui.getFrame() == null) {
            return false;
        }
        Game currentGame = getGame();
        GameTurn turn = currentGame.getTurnForPlayer(localPlayerNumber);
        Entity unit = getEntityToDeploy(turn);
        if (!(unit instanceof BipedMek)) {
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
                if (NativeDeployment.legal(currentGame, unit, site, unit.getBoardId())) {
                    chosen.set(new NativeDeployment.Placement(unit.getId(), site, unit.getBoardId(),
                          Math.max(0, facing.getSelectedIndex()), 0));
                }
            }
        };
        try {
            if (SwingUtilities.isEventDispatchThread()) {
                prompt.run();
            } else {
                SwingUtilities.invokeAndWait(prompt);
            }
        } catch (Exception failure) {
            notifyFallback("manual-deployment", failure);
            return false;
        }
        NativeDeployment.Placement order = chosen.get();
        if (order == null) {
            return false;
        }
        deploy(order.actor(), order.hex(), order.board(), order.facing(), order.elevation(), List.of(), false);
        return true;
    }

    @Override
    Entity getEntityToMove() {
        Game currentGame = getGame();
        if (currentGame != null && currentGame.getPhase().isMovement() && noEnemyLeft()) {
            Entity first = currentGame.getFirstEntity(getMyTurn());
            return (first != null) ? first : super.getEntityToMove();
        }
        if (!closed && currentGame != null && currentGame.getPhase().isMovement() && programPlays()) {
            try (var ignored = LeagueSeat.bind(this)) {
                Entity selected = BotWire.activate(this, getEntitiesOwned(), this::isRefusedThisPhase);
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

    @Override
    protected MovePath calculateMoveTurn() {
        Game currentGame = getGame();
        if (noEnemyLeft()) {
            Entity entity = getEntityToMove();
            return (entity != null) ? new MovePath(currentGame, entity) : null;
        }
        if (programPlays()) {
            try (var ignored = LeagueSeat.bind(this)) {
                Entity entity = getEntityToMove();
                if (entity == null) {
                    return null;
                }
                MovePath path = BotWire.choose(this, entity);
                if (path != null) {
                    if (path.getEntity().isGround()) {
                        getMemory().getFriendlyHeatMap().updateTrackers(path);
                    }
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
        return super.calculateMoveTurn();
    }

    @Override
    protected MovePath continueMovementFor(final Entity entity) {
        Objects.requireNonNull(entity, "Entity is null.");
        Game currentGame = getGame();
        if (noEnemyLeft()) {
            return new MovePath(currentGame, entity);
        }
        boolean nativeEligible = !closed && currentGame != null && currentGame.getPhase().isMovement()
              && entity.isDeployed() && entity.getPosition() != null
              && (entity.mpUsed > 0 || currentGame.getTurn() instanceof SpecificEntityTurn);
        if (nativeEligible && programPlays()) {
            try (var ignored = LeagueSeat.bind(this)) {
                MovePath path = BotWire.choose(this, entity);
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

    @Override
    protected void calculateFiringTurn() {
        Game currentGame = getGame();
        if (noEnemyLeft()) {
            Entity emptyActor = getEntityToFire(getFireControlState());
            if (emptyActor == null) {
                emptyActor = currentGame.getFirstEntity(getMyTurn());
            }
            if (emptyActor != null) {
                sendAttackData(emptyActor.getId(), new Vector<>());
                return;
            }
        }
        if (currentGame != null && programPlays()) {
            try (var ignored = LeagueSeat.bind(this)) {
                List<Entity> pool = BotWire.firePool(this, currentGame);
                if (!pool.isEmpty()) {
                    BotWire.Turn nativeFire = BotWire.fireTurn(this, pool.getFirst());
                    if (nativeFire != null && nativeFire.shooter() != null && nativeFire.plan() != null) {
                        List<EntityAction> actions = nativeFire.plan().actions();
                        sendAttackData(nativeFire.shooter().getId(), new Vector<>(actions));
                        recordDecision("FIRING", nativeFire.shooter().getId(), fireSummary(actions));
                        return;
                    }
                }
            } catch (Exception | LeagueSeat.Refusal | LinkageError failure) {
                if (failure instanceof InterruptedException) {
                    Thread.currentThread().interrupt();
                }
                notifyFallback("firing", failure);
            }
        }
        super.calculateFiringTurn();
    }

    @Override
    protected PhysicalOption calculatePhysicalTurn() {
        Game currentGame = getGame();
        if (noEnemyLeft()) {
            return null;
        }
        if (!closed && currentGame != null && currentGame.getPhase().isPhysical()
              && physicalFailedRound != currentGame.getCurrentRound() && programPlays()) {
            try (var ignored = LeagueSeat.bind(this)) {
                if (currentGame.getCurrentRound() != physicalRound) {
                    resetPhysicalForRound(currentGame.getCurrentRound());
                }
                Entity hint = currentGame.getFirstEntity(getMyTurn());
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
        pendingNativePhysical = false;
        pendingPhysicalActor = Entity.NONE;
        closeWorker();
        cleanupWorkerDirectory();
    }
}
