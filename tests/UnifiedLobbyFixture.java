import java.awt.Component;
import java.awt.Container;
import java.awt.GraphicsEnvironment;
import java.awt.event.InputEvent;
import java.awt.event.KeyEvent;
import java.io.File;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.atomic.AtomicReference;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

import javax.swing.AbstractButton;
import javax.swing.JCheckBox;
import javax.swing.JComponent;
import javax.swing.JMenu;
import javax.swing.JMenuBar;
import javax.swing.JMenuItem;
import javax.swing.JRadioButton;
import javax.swing.JRootPane;
import javax.swing.JTabbedPane;
import javax.swing.KeyStroke;
import javax.swing.SwingUtilities;
import javax.swing.border.Border;
import javax.swing.border.CompoundBorder;
import javax.swing.border.TitledBorder;

import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.ObjectMapper;
import megamek.client.bot.AIType;
import megamek.client.bot.BotClient;
import megamek.client.bot.BotFactory;
import megamek.client.bot.princess.BehaviorSettings;
import megamek.client.bot.princess.BotDecisionLog;
import megamek.client.bot.princess.GameLogCapture;
import megamek.client.bot.princess.GameLogSettings;
import megamek.client.bot.princess.GameLogUploader;
import megamek.client.bot.princess.LobbyCompatibility;
import megamek.client.bot.princess.Princess;
import megamek.client.bot.princess.SessionExport;
import megamek.client.bot.princess.SharePanel;
import megamek.client.bot.princess.UnifiedNativeBot;
import megamek.client.ui.Messages;
import megamek.client.ui.dialogs.buttonDialogs.BotConfigDialog;
import megamek.client.ui.dialogs.buttonDialogs.EditBotsDialog;
import megamek.common.Configuration;
import megamek.common.Player;
import megamek.common.board.Board;
import megamek.common.board.Coords;
import megamek.common.enums.GamePhase;
import megamek.common.equipment.AmmoType;
import megamek.common.equipment.EquipmentType;
import megamek.common.event.GameListenerAdapter;
import megamek.common.event.player.GamePlayerChatEvent;
import megamek.common.game.Game;
import megamek.common.loaders.MapSettings;
import megamek.common.loaders.MekFileParser;
import megamek.common.options.OptionsConstants;
import megamek.common.turns.SpecificEntityTurn;
import megamek.common.units.Entity;
import megamek.common.units.Terrains;
import megamek.common.util.AddBotUtil;
import megamek.server.Server;
import megamek.server.totalWarfare.TWGameManager;

/**
 * The lobby test: bot types and dialogs, the Game Log's menu, settings, capture and export, lobby compatibility notes, and
 * real decisions by the bot programs with the fall-back to Princess Fixed. Argument: MegaMek's data folder.
 */
public final class UnifiedLobbyFixture {
    private static final String CLEAN_BOARD = "GrassLands/16x17 Grasslands Open Terrain 2";
    private static final String QKD_4G_REL = "mekfiles/meks/3039u/Quickdraw QKD-4G.mtf";
    private static final String HBK_4G_REL = "mekfiles/meks/3039u/Hunchback HBK-4G.mtf";
    /** No bot program knows a Land-Air Mek. */
    private static final String UNKNOWN_REL = "mekfiles/meks/LAMS/Phoenix Hawk LAM Mk I PHX-HK1.mtf";
    private static final String FRANKEN_REL = "mekfiles/meks/XTRs/Royal Fantasy/Hunchback HBK-LGN-Pin 'Drizella'.mtf";
    private static final String DAISHI_C_REL = "mekfiles/meks/3050U/Daishi (Dire Wolf) C.mtf";
    private static final String SCORPION_1N_REL = "mekfiles/meks/3039u/Scorpion SCP-1N.mtf";
    private static final String ARES_ZEUS_REL = "mekfiles/meks/3145/Republic/Ares ARS-V1 Zeus.mtf";
    private static final String INFANTRY_REL = "mekfiles/infantry/3085/Davion/Firefighter Twenty-fourth Hellfire Firefighting Battalion 84th Avalon LI 17th Avalon Hussars.blk";
    private static final String VEHICLE_REL = "mekfiles/vehicles/3039u/Vedette Medium Tank.blk";

    private static final long JOIN_LIMIT_MS = 60_000L;

    private UnifiedLobbyFixture() {}

    public static void main(String[] args) throws Exception {
        if (args.length < 1) {
            throw new IllegalArgumentException("Usage: UnifiedLobbyFixture <data path>");
        }
        Path dataDir = Path.of(args[0]).toRealPath();
        Configuration.setDataDir(dataDir.toFile());
        EquipmentType.initializeTypes();

        verifyAITypesAndFactory();
        verifyBotExecutables();
        verifyBotConfigDialog();
        verifyEditBotsAndAddBotUtil();
        verifyTooltipAndHotkeyFixes();
        verifyGameLogMenuAndPath();
        verifyGameLogV2(dataDir);
        verifyLobbyCompatibility(dataDir);
        verifyFrankenMekJump(dataDir);
        verifyNativeBotsDecisionAndFallback(dataDir);

        System.out.println("UNIFIED-LOBBY-FIXTURE-PASS");
    }

    private static void verifyAITypesAndFactory() throws Exception {
        AIType[] values = AIType.values();
        require(values.length == 5, "Expected 5 AIType values, got " + values.length);

        require("Princess Original".equals(AIType.PRINCESS.displayName()), "PRINCESS displayName mismatch");
        require("Princess Original".equals(AIType.PRINCESS.radioLabel()), "PRINCESS radioLabel mismatch");
        require("Princess".equals(AIType.PRINCESS.defaultBotName()), "PRINCESS defaultBotName mismatch");
        require(!AIType.PRINCESS.isNativeBot(), "PRINCESS must not be native");

        require("Princess Fixed".equals(AIType.PRINCESS_FIXED.displayName()), "PRINCESS_FIXED displayName mismatch");
        require("Princess Fixed".equals(AIType.PRINCESS_FIXED.radioLabel()), "PRINCESS_FIXED radioLabel mismatch");
        require("PrincessFixed".equals(AIType.PRINCESS_FIXED.defaultBotName()), "PRINCESS_FIXED defaultBotName mismatch");
        require(!AIType.PRINCESS_FIXED.isNativeBot(), "PRINCESS_FIXED must not be native");

        var threads = UnifiedNativeBot.class.getDeclaredMethod("programThreads", AIType.class, String.class, int.class);
        threads.setAccessible(true);
        Object[][] threadCases = { { AIType.COUNCIL, null, 1, 1 }, { AIType.COUNCIL, null, 6, 4 }, { AIType.COUNCIL, null, 16, 8 },
              { AIType.COUNCIL, "1", 16, 1 }, { AIType.COUNCIL, "99", 4, 8 }, { AIType.COUNCIL, "all", 6, 4 }, { AIType.QUEEN, "4", 16, 4 },
              { AIType.QUEEN, null, 16, 8 }, { AIType.PRINCESS_FIXED, "4", 16, 1 } };
        for (Object[] row : threadCases) {
            require(row[3].equals(threads.invoke(null, row[0], row[1], row[2])), "bot threads for " + java.util.Arrays.toString(row));
        }
        require(AIType.OFFERED.equals(List.of(AIType.QUEEN, AIType.COUNCIL)), "Expected Queen and Council in the Add Bot window");
        require("Queen v0.4".equals(AIType.QUEEN.displayName()), "QUEEN displayName mismatch");
        require("Queen v0.4".equals(AIType.QUEEN.radioLabel()), "QUEEN radioLabel mismatch");
        require("Queen v0.4".equals(AIType.QUEEN.defaultBotName()), "QUEEN defaultBotName mismatch");
        require(AIType.QUEEN.isNativeBot(), "QUEEN must be native");

        require("Council v0.4".equals(AIType.COUNCIL.displayName()), "COUNCIL displayName mismatch");
        require("Council v0.4".equals(AIType.COUNCIL.radioLabel()), "COUNCIL radioLabel mismatch");
        require("Council v0.4".equals(AIType.COUNCIL.defaultBotName()), "COUNCIL defaultBotName mismatch");
        require(AIType.COUNCIL.isNativeBot(), "COUNCIL must be native");

        require("Caspar".equals(AIType.CASPAR.displayName()), "CASPAR displayName mismatch");
        require("Caspar (Experimental)".equals(AIType.CASPAR.radioLabel()), "CASPAR radioLabel mismatch");
        require("Caspar".equals(AIType.CASPAR.defaultBotName()), "CASPAR defaultBotName mismatch");
        require(!AIType.CASPAR.isNativeBot(), "CASPAR must not be native");

        int nativeCount = 0;
        for (AIType aiType : values) {
            require(aiType.tooltip() != null && !aiType.tooltip().isBlank(),
                  "Missing tooltip for " + aiType);

            if (aiType == AIType.PRINCESS) continue; // Human selection only.
            BotClient bot = BotFactory.createBot(
                  aiType,
                  "Check-" + aiType.name(),
                  "127.0.0.1",
                  1,
                  new BehaviorSettings(),
                  false);
            try {
                require(bot instanceof Princess, "Expected Princess base for " + aiType);
                boolean isFixed = isPrincessFixed(bot);
                if (aiType == AIType.PRINCESS_FIXED) {
                    require(isFixed, "AIType.PRINCESS_FIXED must have isPrincessFixed() == true");
                } else if (aiType.isNativeBot()) {
                    nativeCount++;
                    require(bot instanceof UnifiedNativeBot,
                          "Native AI type must construct UnifiedNativeBot: " + aiType);
                    require(isFixed,
                          "Native AI type must use Princess Fixed (isPrincessFixed() == true): " + aiType);
                }
            } finally {
                bot.die();
            }
        }
        require(nativeCount == 2, "Expected exactly 2 new bots, got " + nativeCount);
        System.out.println("CHECK-1-OK AITypes=5 newBots=2 fixedGuards=true");
    }

    private static void verifyBotExecutables() {
        String botsDirProp = System.getProperty("megamek.bots.dir", "").trim();
        require(!botsDirProp.isEmpty(), "Expected -Dmegamek.bots.dir to be set");
        Path botsDir = Path.of(botsDirProp);
        for (String exe : List.of("queen.exe", "council.exe")) {
            Path p = botsDir.resolve(exe);
            require(Files.isRegularFile(p), "Missing bot executable: " + p);
        }
        System.out.println("CHECK-1B-OK botExes=queen.exe,council.exe");
    }

    private static void verifyBotConfigDialog() throws Exception {
        Method manualMethod = BotConfigDialog.class.getMethod("isManualNativeDeployment");
        require(manualMethod.getReturnType() == boolean.class,
              "BotConfigDialog.isManualNativeDeployment() must return boolean");

        if (GraphicsEnvironment.isHeadless()) {
            require(AIType.COUNCIL.isNativeBot(), "AIType.COUNCIL must be a native bot");
            require("council".equals(AIType.COUNCIL.nativeRole()),
                  "AIType.COUNCIL nativeRole must be council");
            System.out.println("CHECK-2-OK dialogMeta=verified headlessSwingSkipped=true default=QUEEN manualDeployDefault=false");
            return;
        }

        AtomicReference<Throwable> failure = new AtomicReference<>();
        SwingUtilities.invokeAndWait(() -> {
            BotConfigDialog dialog = null;
            try {
                dialog = new BotConfigDialog(null, null);
                require(dialog.getSelectedAIType() == AIType.QUEEN,
                      "Expected BotConfigDialog default QUEEN, got " + dialog.getSelectedAIType());
                require(!dialog.isManualNativeDeployment(),
                      "Expected BotConfigDialog manual deployment default false");

                List<String> titles = collectTitledBorders(dialog.getContentPane());
                require(titles.contains("New Bots"), "Missing 'New Bots' section header in BotConfigDialog: " + titles);
                require(titles.contains("Built-in Bots"), "Missing 'Built-in Bots' section header in BotConfigDialog: " + titles);

                JTabbedPane tabs = findFirst(dialog.getContentPane(), JTabbedPane.class);
                require(tabs != null, "Expected Behavior/Strategic Targets JTabbedPane in BotConfigDialog");
                require(!tabs.isVisible(), "Princess tabs must be hidden when QUEEN is selected");

                JCheckBox manualBox = findCheckBox(dialog.getContentPane(), "I will place this bot's force during Deployment");
                require(manualBox != null && manualBox.isVisible(), "Manual deploy checkbox must be visible for New Bots");

                for (AIType builtin : List.of(AIType.PRINCESS_FIXED, AIType.PRINCESS)) {
                    clickRadio(dialog.getContentPane(), builtin.name());
                    require(tabs.isVisible(), "Princess tabs must be visible for " + builtin);
                    require(!manualBox.isVisible(), "Manual deploy checkbox must be hidden for " + builtin);
                }

                for (AIType newBot : AIType.OFFERED) {
                    clickRadio(dialog.getContentPane(), newBot.name());
                    require(!tabs.isVisible(), "Princess tabs must be hidden for " + newBot);
                    require(manualBox.isVisible(), "Manual deploy checkbox must be visible for " + newBot);
                }
            } catch (Throwable t) {
                failure.set(t);
            } finally {
                if (dialog != null) {
                    dialog.dispose();
                }
            }
        });
        if (failure.get() != null) {
            throw new RuntimeException("BotConfigDialog verification failed", failure.get());
        }
        System.out.println("CHECK-2-OK dialog=verified twoSections=true tabToggle=true default=QUEEN manualDeployDefault=false");
    }

    private static void verifyEditBotsAndAddBotUtil() throws Exception {
        Method getTypes = EditBotsDialog.class.getMethod("getNewBotTypes");
        require(Map.class.isAssignableFrom(getTypes.getReturnType()),
              "EditBotsDialog.getNewBotTypes() must return Map");

        String usage = AddBotUtil.USAGE;
        require(!usage.contains("if Princess."), "AddBotUtil.USAGE still contains 'if Princess.' typo");
        for (String name : List.of("Council", "Queen", "PrincessFixed", "Princess")) {
            require(usage.contains(name), "AddBotUtil.USAGE missing bot name: " + name);
        }
        System.out.println("CHECK-2B-OK editBotsMeta=true addBotUsage=updated");
    }

    private static void verifyTooltipAndHotkeyFixes() throws Exception {
        Class<?> tipUtilCls = Class.forName("megamek.client.ui.clientGUI.tooltip.TipUtil");
        Method htmlSpacer = tipUtilCls.getDeclaredMethod("htmlSpacer", int.class);
        htmlSpacer.setAccessible(true);
        String spacer = (String) htmlSpacer.invoke(null, 3);
        require(spacer != null && spacer.contains("SRC=\"file:"),
              "TipUtil.htmlSpacer(3) must use URI-quoted SRC=\"file:..., got: " + spacer);
        int srcStart = spacer.indexOf("SRC=\"file:") + "SRC=\"".length();
        int srcEnd = spacer.indexOf('"', srcStart);
        require(srcEnd > srcStart, "TipUtil.htmlSpacer(3) missing closing quote on SRC URI: " + spacer);
        String uriValue = spacer.substring(srcStart, srcEnd);
        require(!uriValue.contains(" "), "TipUtil.htmlSpacer(3) URI must not contain raw spaces: " + uriValue);
        require(spacer.contains("\" WIDTH=3 HEIGHT=3>"),
              "TipUtil.htmlSpacer(3) must keep quoted URI before WIDTH/HEIGHT: " + spacer);

        Class<?> clientGuiCls = Class.forName("megamek.client.ui.clientGUI.ClientGUI");
        Method ignoreHotKeys = clientGuiCls.getMethod("shouldIgnoreHotKeys");
        require(ignoreHotKeys.getReturnType() == boolean.class,
              "ClientGUI.shouldIgnoreHotKeys() must return boolean");

        Class.forName("megamek.client.ui.clientGUI.tooltip.PilotToolTip");
        System.out.println("CHECK-2D-OK tipSpacerUri=quoted pilotToolTip=loaded shouldIgnoreHotKeys=boolean");
    }

    private static void verifyGameLogMenuAndPath() throws Exception {
        JMenuBar bar = new JMenuBar();
        JMenu viewMenu = new JMenu(Messages.getString("CommonMenuBar.ViewMenu"));
        bar.add(viewMenu);
        JRootPane rootPane = new JRootPane();

        Method install = SharePanel.class.getDeclaredMethod("installMenu", JMenuBar.class, JRootPane.class, Runnable.class);
        install.setAccessible(true);
        install.invoke(null, bar, rootPane, (Runnable) () -> {});

        JMenuItem found = null;
        for (Component c : viewMenu.getMenuComponents()) {
            if (c instanceof JMenuItem item && "gamelog.menuItem".equals(item.getName())) {
                found = item;
                break;
            }
        }
        require(found != null, "Expected JMenuItem named gamelog.menuItem under View menu");
        require("Game Log".equals(found.getText()), "Expected menu text 'Game Log', got " + found.getText());
        KeyStroke expectedStroke = KeyStroke.getKeyStroke(KeyEvent.VK_L, InputEvent.CTRL_DOWN_MASK | InputEvent.SHIFT_DOWN_MASK);
        require(expectedStroke.equals(found.getAccelerator()),
              "Expected Ctrl+Shift+L accelerator on Game Log menu item, got " + found.getAccelerator());
        require("Open local game log and review controls".equals(found.getToolTipText()),
              "Unexpected Game Log tooltip: " + found.getToolTipText());

        String localAppData = System.getenv("LOCALAPPDATA");
        if (localAppData != null && !localAppData.isBlank()) {
            Class<?> captureCls = Class.forName("megamek.client.bot.princess.GameLogCapture");
            Method localOut = captureCls.getDeclaredMethod("localOutput");
            localOut.setAccessible(true);
            Path out = (Path) localOut.invoke(null);
            require(out.getFileName().toString().equals("Game Log")
                  && out.getParent().getParent().equals(Path.of(localAppData).toRealPath()),
                  "Expected GameLogCapture.localOutput() to be <product>\\Game Log in LOCALAPPDATA, got " + out);
        }

        Field toggleField = SharePanel.class.getDeclaredField("TOGGLE");
        toggleField.setAccessible(true);
        require(expectedStroke.equals(toggleField.get(null)), "SharePanel.TOGGLE must be Ctrl+Shift+L");

        System.out.println("CHECK-2C-OK gameLogMenu=Game Log accel=Ctrl+Shift+L folder=ok");
    }

    private static void verifyGameLogV2(Path dataDir) throws Exception {
        String uuidRegex = "^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$";
        require(GameLogUploader.isConfigured(), "GameLogUploader must default to configured endpoint");
        require("https://logs.nubattlevalue.com/api/gamelog".equals(GameLogUploader.DEFAULT_UPLOAD_URL),
              "Unexpected default upload URL: " + GameLogUploader.DEFAULT_UPLOAD_URL);
        require("https://logs.nubattlevalue.com/api/gamelog".equals(GameLogUploader.configuredEndpoint()),
              "Unexpected configured endpoint: " + GameLogUploader.configuredEndpoint());
        require(GameLogUploader.MAX_UPLOAD_BYTES == 512L * 1024L,
              "Expected 512 KB upload cap, got " + GameLogUploader.MAX_UPLOAD_BYTES);

        String prevUploadUrl = System.getProperty(GameLogUploader.UPLOAD_URL_PROPERTY);
        try {
            System.setProperty(GameLogUploader.UPLOAD_URL_PROPERTY, "http://insecure.example/upload");
            require(!GameLogUploader.isConfigured(), "GameLogUploader must reject non-HTTPS URLs");
            System.setProperty(GameLogUploader.UPLOAD_URL_PROPERTY, "off");
            require(!GameLogUploader.isConfigured(), "GameLogUploader must disable for 'off'");
            System.setProperty(GameLogUploader.UPLOAD_URL_PROPERTY, "NONE");
            require(!GameLogUploader.isConfigured(), "GameLogUploader must disable for 'NONE'");
        } finally {
            if (prevUploadUrl == null) {
                System.clearProperty(GameLogUploader.UPLOAD_URL_PROPERTY);
            } else {
                System.setProperty(GameLogUploader.UPLOAD_URL_PROPERTY, prevUploadUrl);
            }
        }

        Path settingsTemp = Files.createTempDirectory("gamelog-settings-check-");
        String anonId;
        try {
            Path settingsFile = settingsTemp.resolve("settings.json");
            GameLogSettings def = GameLogSettings.load(settingsFile);
            require(!def.prompted() && !def.saveLogs() && !def.autoUpload(),
                  "GameLogSettings defaults must all be false");
            require(def.anonPlayerId().matches(uuidRegex),
                  "GameLogSettings default anonPlayerId must be UUID: " + def.anonPlayerId());

            GameLogSettings saved = GameLogSettings.save(settingsFile, true, false, true, def.anonPlayerId());
            require(saved.prompted() && saved.autoUpload() && saved.saveLogs(),
                  "Invariant violated: autoUpload=true must force saveLogs=true");
            GameLogSettings reloaded = GameLogSettings.load(settingsFile);
            require(reloaded.prompted() && reloaded.saveLogs() && reloaded.autoUpload()
                  && reloaded.anonPlayerId().equals(def.anonPlayerId()),
                  "GameLogSettings reload mismatch");

            GameLogSettings regen = GameLogSettings.regenerateId(settingsFile);
            require(!regen.anonPlayerId().equals(def.anonPlayerId()),
                  "regenerateId() must produce a new UUID");
            require(regen.anonPlayerId().matches(uuidRegex),
                  "Regenerated anonPlayerId must be UUID: " + regen.anonPlayerId());
            require(regen.prompted() && regen.saveLogs() && regen.autoUpload(),
                  "regenerateId() must preserve consent flags");
            anonId = regen.anonPlayerId();
        } finally {
            try (var walk = Files.walk(settingsTemp)) {
                walk.sorted(Comparator.reverseOrder()).forEach(p -> {
                    try {
                        Files.deleteIfExists(p);
                    } catch (Exception ignored) {
                    }
                });
            }
        }

        Board board = new Board();
        Path boardPath = dataDir.resolve("boards/" + CLEAN_BOARD + ".board");
        try (var in = Files.newInputStream(boardPath)) {
            board.load(in);
        }

        Game game = newCoreGame();
        game.setBoard(board);
        game.getMapSettings().setBoardsSelectedVector(List.of(CLEAN_BOARD));
        game.setRoundCount(1);
        game.getOptions().getOption(OptionsConstants.BASE_FRIENDLY_FIRE).setValue(true);

        Player p1 = new Player(1, "TesterPII");
        Player p2 = new Player(2, "OtherTesterPII");
        p1.setTeam(1);
        p2.setTeam(2);
        game.addPlayer(1, p1);
        game.addPlayer(2, p2);
        game.setupTeams();

        for (int i = 0; i < 10; i++) {
            Player owner = (i < 5) ? p1 : p2;
            Entity unit = loadEntity(dataDir, QKD_4G_REL, i + 1, owner);
            unit.setBoardId(0);
            unit.setPosition(new Coords(2 + (i % 5) * 2, (i < 5) ? 2 : 13));
            unit.setFacing((i < 5) ? 3 : 0);
            unit.setDeployed(true);
            unit.getCrew().setName("SecretPilot", 0);
            if (i == 0) {
                var cs = unit.getCritical(megamek.common.units.Mek.LOC_CENTER_TORSO, 0);
                if (cs != null) {
                    cs.setDestroyed(true);
                }
            }
            game.addEntity(unit);
        }
        game.setPhase(GamePhase.MOVEMENT);
        game.setTurnVector(List.of(new SpecificEntityTurn(1, 1), new SpecificEntityTurn(2, 6)));
        game.setTurnIndex(0, Player.PLAYER_NONE);

        System.setProperty("megamek.bots.diagnostics", "true");
        BotDecisionLog.reset();
        BotDecisionLog.record(game, 1, "MOVEMENT", 6, "Council", false, "", "dest=(2,10) f=0 mp=3 MOVE_WALK");
        BotDecisionLog.record(game, 1, "MOVEMENT", 7, "Queen", true, "unsupported unit or rule", "");

        System.clearProperty("megamek.bots.diagnostics");
        int side = GameLogCapture.sideOf(p1);
        var sessionNode = GameLogCapture.buildSession(game, side, Map.of(), p1.getId(), anonId);
        var captured = GameLogCapture.captureWithDecisions(game, side, 0L);
        var frameNode = captured.frame();

        require("gamelog-v4".equals(sessionNode.path("format").asText()), "Expected format=gamelog-v4");
        require(sessionNode.path("anonPlayerId").asText().matches(uuidRegex),
              "Expected UUID anonPlayerId in session.json");
        require(anonId.equals(sessionNode.path("anonPlayerId").asText()),
              "Expected exact anonPlayerId in session.json");
        require(sessionNode.path("board").path("hexes").isArray(), "Expected board.hexes array");
        require(sessionNode.path("roster").size() == 10, "Expected 10 roster units");
        var firstRoster = sessionNode.path("roster").get(0);
        require(!firstRoster.path("chassis").asText().isBlank(), "Missing chassis in roster");
        require(firstRoster.path("bv").asInt() > 0, "Missing bv in roster");
        require(firstRoster.path("gunnery").asInt() >= 0, "Missing gunnery in roster");
        require(firstRoster.path("piloting").asInt() >= 0, "Missing piloting in roster");

        require(frameNode.path("activeId").asInt() == 1, "Expected activeId=1");
        var firstView = frameNode.path("views").get(0);
        require(firstView.path("armorLocs").size() == 11, "Expected 11 armorLocs");
        require(firstView.path("internalLocs").size() == 8, "Expected 8 internalLocs");
        require(firstView.path("weapons").isArray() && !firstView.path("weapons").isEmpty(), "Expected weapons");
        require(firstView.path("crits").isArray() && !firstView.path("crits").isEmpty(), "Expected crits");
        require(frameNode.path("decisions").isArray() && frameNode.path("decisions").size() == 2,
              "Expected 2 decisions in captured frame, got " + frameNode.path("decisions").size());

        Path tempRoot = Files.createTempDirectory("gamelog-v4-check-");
        try {
            Path sessionDir = tempRoot.resolve("session");
            Path exportDir = tempRoot.resolve("exports");
            Files.createDirectories(sessionDir);
            Files.createDirectories(exportDir);

            Path sessionFile = sessionDir.resolve("session.json");
            Path framesFile = sessionDir.resolve("frames.jsonl");
            Path flagsFile = sessionDir.resolve("flags.jsonl");
            Files.writeString(sessionFile, sessionNode.toString() + "\n", StandardCharsets.UTF_8);
            Files.writeString(framesFile, frameNode.toString() + "\n", StandardCharsets.UTF_8);
            String flagLine = "{\"frame\":\"" + frameNode.path("frame").asText()
                  + "\",\"kind\":\"interesting\",\"unit\":1,\"candidate\":-1,\"note\":\"\",\"reviewOnly\":true}\n";
            Files.writeString(flagsFile, flagLine, StandardCharsets.UTF_8);

            Path zipPath = SessionExport.save(framesFile, flagsFile, exportDir, true, false);
            String zipName = zipPath.getFileName().toString();
            require(zipName.startsWith("game-log-") && zipName.endsWith(".zip"),
                  "Unexpected ZIP filename: " + zipName);
            long zipBytes = Files.size(zipPath);
            long rawBytes = 0L;

            ObjectMapper mapper = new ObjectMapper();
            boolean sawSession = false;
            boolean sawFrames = false;
            boolean sawFlags = false;
            boolean sawReview = false;
            try (ZipFile zf = new ZipFile(zipPath.toFile())) {
                var entries = zf.entries();
                while (entries.hasMoreElements()) {
                    ZipEntry entry = entries.nextElement();
                    byte[] data = zf.getInputStream(entry).readAllBytes();
                    rawBytes += data.length;
                    String text = new String(data, StandardCharsets.UTF_8);
                    require(!text.contains("TesterPII"), "PII player name leaked in " + entry.getName());
                    require(!text.contains("OtherTesterPII"), "PII opponent name leaked in " + entry.getName());
                    require(!text.contains("SecretPilot"), "PII pilot name leaked in " + entry.getName());
                    require(!text.contains("C:\\Users"), "Local path leaked in " + entry.getName());
                    switch (entry.getName()) {
                        case "session.json" -> {
                            sawSession = true;
                            JsonNode n = mapper.readTree(text);
                            require("gamelog-v4".equals(n.path("format").asText()), "ZIP session format mismatch");
                            require(anonId.equals(n.path("anonPlayerId").asText()),
                                  "ZIP session missing/mismatched anonPlayerId");
                            require(n.path("board").path("hexes").isArray(), "ZIP session missing board.hexes");
                            require(n.path("roster").size() == 10, "ZIP session roster count mismatch");
                        }
                        case "frames.jsonl" -> {
                            sawFrames = true;
                            JsonNode n = mapper.readTree(text.strip());
                            JsonNode v = n.path("views").get(0);
                            require(v.path("armorLocs").size() == 11, "ZIP frame armorLocs != 11");
                            require(v.path("internalLocs").size() == 8, "ZIP frame internalLocs != 8");
                            require(!v.path("weapons").isEmpty(), "ZIP frame weapons empty");
                            require(!v.path("crits").isEmpty(), "ZIP frame crits empty");
                            require(!n.path("decisions").isEmpty(), "ZIP frame decisions empty");
                        }
                        case "flags.jsonl" -> {
                            sawFlags = true;
                            require(!text.isBlank(), "ZIP flags.jsonl empty");
                        }
                        case "review.txt" -> {
                            sawReview = true;
                            require(text.startsWith("Game Log"),
                                  "Unexpected review.txt header: " + text);
                        }
                        default -> {}
                    }
                }
            }
            require(sawSession && sawFrames && sawFlags && sawReview,
                  "Missing expected ZIP entries: session=" + sawSession + " frames=" + sawFrames
                        + " flags=" + sawFlags + " review=" + sawReview);
            double ratio = (rawBytes > 0) ? ((double) zipBytes / (double) rawBytes) : 1.0;
            System.out.println(String.format(java.util.Locale.US,
                  "CHECK-2E-OK format=gamelog-v4 units=10 rawBytes=%d zipBytes=%d ratio=%.3f uploaderDefault=https://logs.nubattlevalue.com/api/gamelog settingsRoundTrip=ok anonUuid=ok piiLeak=0",
                  rawBytes, zipBytes, ratio));
        } finally {
            try (var walk = Files.walk(tempRoot)) {
                walk.sorted(Comparator.reverseOrder()).forEach(p -> {
                    try {
                        Files.deleteIfExists(p);
                    } catch (Exception ignored) {
                    }
                });
            }
        }
    }

    /** The server keeps the thrust of a FrankenMek's jets at takeoff and sends the Mek on. MegaMek's own filter drops whoever receives it. */
    private static void verifyFrankenMekJump(Path dataDir) throws Exception {
        Player owner = new Player(1, "Human");
        var mek = (megamek.common.units.Mek) loadEntity(dataDir, FRANKEN_REL, 1, owner);
        require(mek.isFrankenMek(), "Expected a FrankenMek: " + FRANKEN_REL);
        mek.recordJumpTakeoff();
        var marshaller = megamek.common.net.marshalling.PacketMarshallerFactory.getInstance()
              .getMarshaller(megamek.common.net.marshalling.PacketMarshaller.NATIVE_SERIALIZATION_MARSHALING);
        var bytes = new java.io.ByteArrayOutputStream();
        marshaller.marshall(new megamek.common.net.packets.Packet(megamek.common.net.enums.PacketCommand.ENTITY_UPDATE, 1, mek), bytes);
        var received = marshaller.unmarshall(new java.io.ByteArrayInputStream(bytes.toByteArray()));
        require(received != null && received.getObject(1) instanceof megamek.common.units.Mek, "A FrankenMek that jumped did not arrive");
        System.out.println("CHECK-3B-OK a FrankenMek that jumped is received");
    }

    private static void verifyLobbyCompatibility(Path dataDir) throws Exception {
        // Supported: QKD-4G against QKD-4G, Core rules, clear ground
        Game cleanGame = newCoreGame();
        Player p1 = new Player(1, "Human");
        Player p2 = new Player(2, "Bot");
        p1.setTeam(1);
        p2.setTeam(2);
        p2.setBot(true);
        cleanGame.addPlayer(1, p1);
        cleanGame.addPlayer(2, p2);
        cleanGame.addEntity(loadEntity(dataDir, QKD_4G_REL, 1, p1));
        cleanGame.addEntity(loadEntity(dataDir, QKD_4G_REL, 2, p2));

        MapSettings cleanMap = groundMap(CLEAN_BOARD);
        List<String> cleanIssues = LobbyCompatibility.issues(cleanGame, cleanMap);
        require(cleanIssues.isEmpty(), "Expected 0 issues for clean QKD-4G Core setup, got: " + cleanIssues);

        // Unsupported designs
        Game unknownGame = newCoreGame();
        unknownGame.addPlayer(1, p1);
        Entity unknownMek = loadEntity(dataDir, UNKNOWN_REL, 1, p2);
        unknownGame.addEntity(unknownMek);
        cleanGame.getOptions().getOption(OptionsConstants.ADVANCED_GROUND_MOVEMENT_EJECTED_PILOTS_FLEE).setValue(false);
        List<String> crewIssues = LobbyCompatibility.issues(cleanGame, cleanMap);
        require(crewIssues.size() == 1 && crewIssues.get(0).startsWith("Ejected Crews Flee: off."), "Expected the crew note, got: " + crewIssues);
        cleanGame.getOptions().getOption(OptionsConstants.ADVANCED_GROUND_MOVEMENT_EJECTED_PILOTS_FLEE).setValue(true);
        List<String> unknownIssues = LobbyCompatibility.issues(unknownGame, cleanMap);
        requireOnly(unknownIssues, unknownMek.getDisplayName() + ": Princess Fixed plays this unit.");
        assertSoftWording(unknownIssues);

        Game daishiGame = newCoreGame();
        daishiGame.addPlayer(1, p1);
        daishiGame.addEntity(loadEntity(dataDir, DAISHI_C_REL, 1, p1));
        List<String> daishiIssues = LobbyCompatibility.issues(daishiGame, cleanMap);
        require(daishiIssues.isEmpty(), "Daishi C: " + daishiIssues);
        assertSoftWording(daishiIssues);

        // Not bipeds
        Game quadGame = newCoreGame();
        quadGame.addPlayer(1, p1);
        quadGame.addEntity(loadEntity(dataDir, SCORPION_1N_REL, 1, p1));
        List<String> quadIssues = LobbyCompatibility.issues(quadGame, cleanMap);
        require(quadIssues.isEmpty(), "Scorpion SCP-1N: " + quadIssues);
        assertSoftWording(quadIssues);
        Game tripodGame = newCoreGame();
        tripodGame.addPlayer(1, p1);
        tripodGame.addEntity(loadEntity(dataDir, ARES_ZEUS_REL, 1, p1));
        List<String> tripodIssues = LobbyCompatibility.issues(tripodGame, cleanMap);
        require(tripodIssues.isEmpty(), "Ares Zeus: " + tripodIssues);
        assertSoftWording(tripodIssues);

        Game vehGame = newCoreGame();
        vehGame.addPlayer(1, p1);
        vehGame.addPlayer(2, p2);
        Entity tank = loadEntity(dataDir, VEHICLE_REL, 1, p1);
        vehGame.addEntity(tank);
        requireOnly(LobbyCompatibility.issues(vehGame, cleanMap));
        tank.setOwner(p2);
        requireOnly(LobbyCompatibility.issues(vehGame, cleanMap));  // the bots play their own vehicles
        Entity platoon = loadEntity(dataDir, INFANTRY_REL, 2, p1);
        vehGame.addEntity(platoon);
        requireOnly(LobbyCompatibility.issues(vehGame, cleanMap));
        platoon.setOwner(p2);
        requireOnly(LobbyCompatibility.issues(vehGame, cleanMap), platoon.getDisplayName() + ": Princess Fixed plays this unit.");

        // Unsupported options and map type
        Game optGame = newCoreGame();
        optGame.getOptions().getOption(OptionsConstants.ADVANCED_DOUBLE_BLIND).setValue(true);
        optGame.getOptions().getOption(OptionsConstants.RULES_SYSTEM).setValue("Total Warfare");
        List<String> optIssues = LobbyCompatibility.issues(optGame, cleanMap);
        boolean privateSeat = megamek.client.bot.princess.KitCapabilities.optionsTail();
        require(privateSeat ? optIssues.isEmpty() : optIssues.stream().anyMatch(s -> s.contains("Core Rules")),
              "Expected Core Rules issue, got: " + optIssues);
        require((LobbyCompatibility.blocked(optGame) == null) == privateSeat && LobbyCompatibility.blocked(cleanGame) == null,
              "Double Blind admission disagrees with the kit profile");
        assertSoftWording(optIssues);

        MapSettings spaceMap = MapSettings.getInstance();
        spaceMap.setMedium(MapSettings.MEDIUM_SPACE);
        List<String> spaceIssues = LobbyCompatibility.issues(cleanGame, spaceMap);
        require(spaceIssues.stream().anyMatch(s -> s.toLowerCase().contains("ground")),
              "Expected non-ground map issue, got: " + spaceIssues);
        assertSoftWording(spaceIssues);

        // Terrain that the programs do not know: the bots choose from a shorter list of orders, so there is nothing to say
        String unsupportedBoard = findBoardWithUnsupportedTerrain(dataDir);
        {
            List<String> terrainIssues = LobbyCompatibility.issues(cleanGame, groundMap(unsupportedBoard));
            requireOnly(terrainIssues);
        }

        // A hidden unit's name must not appear
        Game hiddenGame = newCoreGame();
        hiddenGame.addPlayer(1, p1);
        Entity hiddenMek = loadEntity(dataDir, UNKNOWN_REL, 1, p1);
        hiddenMek.setHidden(true);
        hiddenGame.addEntity(hiddenMek);
        List<String> hiddenIssues = LobbyCompatibility.issues(hiddenGame, cleanMap);
        require(hiddenIssues.stream().anyMatch(s -> s.startsWith("Princess Fixed plays until the first initiative with all the hidden units revealed")),
              "Expected anonymous hidden-units warning, got: " + hiddenIssues);
        require(hiddenIssues.stream().noneMatch(s -> s.contains("Phoenix Hawk") || s.contains("PHX-HK1")),
              "Hidden unit warning must not leak unit identity: " + hiddenIssues);
        assertSoftWording(hiddenIssues);

        // No Team: nothing to say
        p1.setTeam(Player.TEAM_NONE);
        requireOnly(LobbyCompatibility.issues(cleanGame, cleanMap));
        p2.setTeam(Player.TEAM_NONE);
        requireOnly(LobbyCompatibility.issues(cleanGame, cleanMap));
        p1.setTeam(1);
        p2.setTeam(2);

        // Walking on from an edge: the bots do it themselves
        p1.setStartingPos(Board.START_N);
        requireOnly(LobbyCompatibility.issues(cleanGame, cleanMap));
        p2.setStartingPos(Board.START_S);
        requireOnly(LobbyCompatibility.issues(cleanGame, cleanMap));
        p1.setStartingPos(Board.START_ANY);
        p2.setStartingPos(Board.START_ANY);

        // Map size
        MapSettings sized = groundMap(CLEAN_BOARD);
        sized.setBoardSize(64, 64);
        sized.setMapSize(2, 2);
        sized.setBoardsSelectedVector(Collections.nCopies(4, CLEAN_BOARD));
        requireOnly(LobbyCompatibility.issues(cleanGame, sized));
        sized.setBoardSize(64, 65);
        requireOnly(LobbyCompatibility.issues(cleanGame, sized));

        // Ammunition
        Entity hunchback = loadEntity(dataDir, HBK_4G_REL, 3, p1);
        cleanGame.addEntity(hunchback);
        requireOnly(LobbyCompatibility.issues(cleanGame, cleanMap));
        load(hunchback, AmmoType.Munitions.M_PRECISION);
        requireOnly(LobbyCompatibility.issues(cleanGame, cleanMap));
        // Core p.192: a gun that fires caseless rounds can fire nothing else, so the programs refuse the first bin alone. Princess Fixed plays
        // such a Mek for a bot. A person's own needs no word.
        load(hunchback, AmmoType.Munitions.M_CASELESS);
        requireOnly(LobbyCompatibility.issues(cleanGame, cleanMap));
        hunchback.setOwner(p2);
        requireOnly(LobbyCompatibility.issues(cleanGame, cleanMap), hunchback.getDisplayName() + ": Princess Fixed plays this unit.");
        require(LobbyCompatibility.blocked(cleanGame) == null, "Mixed caseless rounds must not stop a game with a new bot");
        hunchback.setOwner(p1);
        load(hunchback, AmmoType.Munitions.M_STANDARD);
        requireOnly(LobbyCompatibility.issues(cleanGame, cleanMap));

        System.out.println("CHECK-3-OK compatibility=clean+unknown+daishi+quad+tripod+options+terrain+hiddenAnon+noTeam+edge+mapSize+ammunition+softWording");
    }

    /** Puts the munition in the unit's first bin, as the lobby's unit window does. */
    private static void load(Entity unit, AmmoType.Munitions munition) {
        var bin = unit.getAmmo().get(0);
        bin.changeAmmoType(AmmoType.getMunitionsFor(bin.getType().getAmmoType()).stream()
              .filter(type -> type.getRackSize() == bin.getType().getRackSize() && type.getMunitionType().contains(munition))
              .findFirst().orElseThrow());
    }

    private static void requireOnly(List<String> issues, String... expected) {
        require(issues.equals(List.of(expected)), "Expected " + List.of(expected) + ", got: " + issues);
        assertSoftWording(issues);
    }

    private static void assertSoftWording(List<String> issues) {
        for (String s : issues) {
            String lower = s.toLowerCase(java.util.Locale.ROOT);
            require(!lower.contains("native"), "LobbyCompatibility must not mention 'native': " + s);
            require(!lower.contains("before marking ready"), "LobbyCompatibility must not use imperative ready text: " + s);
            require(!lower.contains("clear this setting"), "LobbyCompatibility must not use imperative clear text: " + s);
            require(!lower.contains("choose a board without buildings"), "LobbyCompatibility must not use imperative board text: " + s);
        }
    }

    private static void verifyNativeBotsDecisionAndFallback(Path dataDir) throws Exception {
        Board board = new Board();
        Path boardPath = dataDir.resolve("boards/" + CLEAN_BOARD + ".board");
        try (var in = Files.newInputStream(boardPath)) {
            board.load(in);
        }

        for (AIType aiType : AIType.OFFERED) {
            long[] moveMs = verifySingleNativeBot(aiType, dataDir, board, false);
            verifySingleNativeBot(aiType, dataDir, board, true);
            System.out.println("BOT-OK name=" + aiType.displayName()
                  + " qkdDecision=accepted persistentWorker=reused actSkip1Unit=ok"
                  + " move1Ms=" + moveMs[0] + " move2Ms=" + moveMs[1]
                  + " fallback=Princess Fixed autoDeploy=dryGround connected=true");
        }
        System.out.println("CHECK-4-OK newBots=2 decision+persistentWorker+actSkip+autoDeploy+fallbackVerified");
    }

    private static long[] verifySingleNativeBot(AIType aiType, Path dataDir, Board board, boolean fallbackTest)
            throws Exception {
        long[] moveTimingsMs = new long[] { -1L, -1L };
        Set<Thread> earlierThreads = Thread.getAllStackTraces().keySet();
        TWGameManager gameManager = new SlowLobbyGameManager();
        Server server = new Server("", 0, gameManager);
        BotClient bot = null;
        List<String> chatMessages = Collections.synchronizedList(new ArrayList<>());
        try {
            int port = server.getPort();
            bot = BotFactory.createBot(
                  aiType,
                  "Test-" + aiType.name() + (fallbackTest ? "-FB" : ""),
                  "127.0.0.1",
                  port,
                  new BehaviorSettings(),
                  false);
            require(bot instanceof UnifiedNativeBot, "Expected UnifiedNativeBot for " + aiType);
            require(isPrincessFixed(bot), "New bot must have isPrincessFixed() == true: " + aiType);

            Path wireLog = Files.createTempFile("unified-wire-" + aiType.nativeRole() + "-", ".jsonl");
            String prevLog = System.getProperty("queen.live.log");
            System.setProperty("queen.live.log", wireLog.toString());
            try {
                require(bot.connect(), "Failed to connect " + aiType + " to local Server port " + port);
                long deadline = System.currentTimeMillis() + 5000;
                while ((bot.getLocalPlayerNumber() < 0 || bot.getLocalPlayer() == null)
                      && System.currentTimeMillis() < deadline) {
                    Thread.sleep(20);
                }
                int botPid = bot.getLocalPlayerNumber();
                require(botPid >= 0, aiType + " did not receive a player id from local Server");
                awaitLobbyJoin(bot, aiType);
                int humanPid = botPid + 1;

                Player serverBot = server.getGame().getPlayer(botPid);
                if (serverBot != null) {
                    serverBot.setTeam(2);
                }

                server.getGame().addGameListener(new GameListenerAdapter() {
                    @Override
                    public void gamePlayerChat(GamePlayerChatEvent e) {
                        if (e.getMessage() != null) {
                            chatMessages.add(e.getMessage());
                        }
                    }
                });

                Game game = bot.getGame();
                game.reset();
                game.setBoard(board);
                game.setRoundCount(1);
                game.getOptions().initialize();
                game.getOptions().getOption(OptionsConstants.RULES_SYSTEM).setValue(OptionsConstants.RULES_CORE);

                Player botPlayer = new Player(botPid, bot.getName());
                Player human = new Player(humanPid, "Human");
                botPlayer.setTeam(2);
                human.setTeam(1);
                botPlayer.setStartingPos(Board.START_S);
                human.setStartingPos(Board.START_N);
                game.addPlayer(botPid, botPlayer);
                game.addPlayer(humanPid, human);
                game.setupTeams();
                // 2D6 + 20 cannot tie with 2D6.
                game.getTeamForPlayer(human).getInitiative().addRoll(20, "");
                game.getTeamForPlayer(botPlayer).getInitiative().addRoll(0, "");
                require(game.getPlayersList().size() == 2,
                      aiType + " expected 2 players before move check, got " + game.getPlayersList().size());

                Entity humanQkd = loadEntity(dataDir, QKD_4G_REL, 1, human);
                humanQkd.setBoardId(0);
                humanQkd.setPosition(new Coords(7, 2));
                humanQkd.setFacing(3);
                humanQkd.setDeployed(true);
                game.addEntity(humanQkd);

                String unitRel = fallbackTest ? UNKNOWN_REL : QKD_4G_REL;
                int unitId = fallbackTest ? 3 : 2;
                Entity botUnit = loadEntity(dataDir, unitRel, unitId, botPlayer);
                botUnit.setBoardId(0);
                botUnit.setPosition(fallbackTest ? new Coords(8, 13) : new Coords(7, 13));
                botUnit.setFacing(0);
                botUnit.setDeployed(true);
                game.addEntity(botUnit);

                bot.initialize();

                game.setPhase(GamePhase.MOVEMENT);
                game.setTurnVector(List.of(
                      new SpecificEntityTurn(botPid, botUnit.getId()),
                      new SpecificEntityTurn(humanPid, humanQkd.getId())));
                Method initMove = findMethod(bot.getClass(), "initMovement");
                initMove.invoke(bot);
                // Set the turn index without an event, or the bot's listener would act beside this test.
                Field turnIndexField = megamek.common.game.AbstractGame.class.getDeclaredField("turnIndex");
                turnIndexField.setAccessible(true);
                turnIndexField.setInt(game, 0);
                Method getEntityToMove = findMethod(bot.getClass(), "getEntityToMove");
                if (!fallbackTest) {
                    Entity selected = (Entity) getEntityToMove.invoke(bot);
                    require(selected != null && selected.getId() == botUnit.getId(),
                          aiType + " 1-unit ACT short-circuit returned wrong unit: " + selected);
                }
                Method calcMove = findMethod(bot.getClass(), "calculateMoveTurn");
                long t1Start = System.nanoTime();
                Object movePath = calcMove.invoke(bot);
                moveTimingsMs[0] = (System.nanoTime() - t1Start) / 1_000_000L;
                require(movePath != null,
                      aiType + " returned null move path (fallbackTest=" + fallbackTest + ")");
                require(bot.isConnected(), aiType + " disconnected (fallbackTest=" + fallbackTest + ")");
                require(isPrincessFixed(bot), aiType + " must remain on Princess Fixed");

                if (!fallbackTest) {
                    Field workerField = UnifiedNativeBot.class.getDeclaredField("worker");
                    workerField.setAccessible(true);
                    Field attemptField = UnifiedNativeBot.class.getDeclaredField("workerAttempt");
                    attemptField.setAccessible(true);

                    Object workerAfterMove1 = workerField.get(bot);
                    int attemptsAfterMove1 = ((java.util.concurrent.atomic.AtomicInteger) attemptField.get(bot)).get();
                    require(workerAfterMove1 != null,
                          aiType + " expected live persistent worker after move 1");
                    require(attemptsAfterMove1 == 1,
                          aiType + " expected workerAttempt==1 after move 1, got " + attemptsAfterMove1);

                    // A second move request must use the same worker.
                    botUnit.setPosition(new Coords(6, 13));
                    botUnit.setFacing(0);
                    botUnit.setDone(false);
                    long t2Start = System.nanoTime();
                    Object movePath2 = calcMove.invoke(bot);
                    moveTimingsMs[1] = (System.nanoTime() - t2Start) / 1_000_000L;
                    require(movePath2 != null, aiType + " returned null move path on second decision");

                    Object workerAfterMove2 = workerField.get(bot);
                    int attemptsAfterMove2 = ((java.util.concurrent.atomic.AtomicInteger) attemptField.get(bot)).get();
                    require(workerAfterMove2 == workerAfterMove1,
                          aiType + " did not reuse the same persistent worker instance on move 2");
                    require(attemptsAfterMove2 == 1,
                          aiType + " spawned a new worker on move 2 (workerAttempt=" + attemptsAfterMove2 + ")");
                }

                // Chat arrives asynchronously.
                Thread.sleep(100);
                for (String msg : chatMessages) {
                    require(!msg.contains("UNSUPPORTED\t"), "Raw UNSUPPORTED token leaked into chat: " + msg);
                    require(!msg.contains("C:\\") && !msg.contains("Users\\"),
                          "Raw filesystem path leaked into chat: " + msg);
                    require(!msg.toLowerCase(java.util.Locale.ROOT).contains("sha256"),
                          "Raw SHA-256 reference leaked into chat: " + msg);
                }

                String wire = Files.readString(wireLog);
                String role = aiType.nativeRole();
                if (!fallbackTest) {
                    require(wire.contains("\"policy\":\"" + role + "\""),
                          aiType + " missing policy in wire log: " + wire);
                    require(wire.contains("\"used\":\"" + role + "\"")
                                && wire.contains("\"decision\":\"accepted\""),
                          aiType + " did not execute decision on supported QKD-4G state: " + wire);
                    require(!wire.contains("\"decision\":\"fallback\""),
                          aiType + " unexpectedly fell back on supported QKD-4G state: " + wire);

                    Entity deployQkd = loadEntity(dataDir, QKD_4G_REL, 4, botPlayer);
                    deployQkd.setBoardId(0);
                    deployQkd.setDeployed(false);
                    game.addEntity(deployQkd);
                    game.setPhase(GamePhase.DEPLOYMENT);
                    game.setTurnVector(List.of(new SpecificEntityTurn(botPid, deployQkd.getId())));
                    // Without the turn event, which would start the bot's own calculation beside this call.
                    turnIndexField.setInt(game, 0);
                    Method calcDeploy = findMethod(bot.getClass(), "calculateDeployment");
                    calcDeploy.invoke(bot);
                    require(bot.isConnected(), aiType + " disconnected during auto-deploy check");
                } else {
                    // The bot's only Mek is one that Princess Fixed plays: its program is not asked.
                    require(!wire.contains("\"decision\":"), aiType + " asked its program to move a Land-Air Mek: " + wire);
                }
            } finally {
                if (prevLog == null) {
                    System.clearProperty("queen.live.log");
                } else {
                    System.setProperty("queen.live.log", prevLog);
                }
                Files.deleteIfExists(wireLog);
            }
        } finally {
            if (bot != null) {
                bot.die();
            }
            server.die();
            awaitServerThreads(earlierThreads);
        }
        return moveTimingsMs;
    }

    /**
         * Waits until the client has handled everything the server sends on joining; handled later, it would wipe the test
         * position. The server answers a marked player update only after the whole join.
         */
    private static void awaitLobbyJoin(BotClient bot, AIType aiType) throws Exception {
        Player marked = bot.getLocalPlayer().copy();
        marked.setStartingPos(Board.START_CENTER);
        bot.sendPlayerInfo(marked);
        long deadline = System.nanoTime() + JOIN_LIMIT_MS * 1_000_000L;
        while (bot.getLocalPlayer() == null || bot.getLocalPlayer().getStartingPos() != Board.START_CENTER) {
            require(System.nanoTime() < deadline, aiType + " did not finish joining the lobby in " + JOIN_LIMIT_MS + " ms");
            Thread.sleep(5);
        }
        SwingUtilities.invokeAndWait(() -> {});
        require(bot.getGame().getPhase().isLounge(), aiType + " joined in phase " + bot.getGame().getPhase());
    }

    /** A server that loses its last player rebuilds its lobby on another thread. Waits until that is done. */
    private static void awaitServerThreads(Set<Thread> earlierThreads) throws InterruptedException {
        long deadline = System.nanoTime() + JOIN_LIMIT_MS * 1_000_000L;
        for (Thread thread : Thread.getAllStackTraces().keySet()) {
            String name = thread.getName();
            if (!earlierThreads.contains(thread)
                  && (name.equals("Packet Pump") || name.equals("Connection Listener") || name.matches("Connection \\d+"))) {
                thread.join(Math.max(1L, (deadline - System.nanoTime()) / 1_000_000L));
                require(!thread.isAlive(), "Server thread still running after shutdown: " + name);
            }
        }
    }

    /** -Dfixture.slowLobbyMs=N delays both lobby broadcasts by N ms, as a slow disk does. */
    private static final class SlowLobbyGameManager extends TWGameManager {
        private static final long DELAY_MS = Long.getLong("fixture.slowLobbyMs", 0L);

        @Override
        public void sendCurrentInfo(int connectionId) {
            delay();
            super.sendCurrentInfo(connectionId);
        }

        @Override
        public void resetGame() {
            delay();
            super.resetGame();
        }

        private static void delay() {
            try {
                Thread.sleep(DELAY_MS);
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
            }
        }
    }

    private static List<String> collectTitledBorders(Container root) {
        List<String> titles = new ArrayList<>();
        collectTitledBordersInto(root, titles);
        return titles;
    }

    private static void collectTitledBordersInto(Component c, List<String> titles) {
        if (c instanceof JComponent jc) {
            extractTitle(jc.getBorder(), titles);
        }
        if (c instanceof Container container) {
            for (Component child : container.getComponents()) {
                collectTitledBordersInto(child, titles);
            }
        }
    }

    private static void extractTitle(Border b, List<String> titles) {
        if (b instanceof TitledBorder tb && tb.getTitle() != null) {
            titles.add(tb.getTitle());
        } else if (b instanceof CompoundBorder cb) {
            extractTitle(cb.getOutsideBorder(), titles);
            extractTitle(cb.getInsideBorder(), titles);
        }
    }

    private static <T extends Component> T findFirst(Container root, Class<T> type) {
        for (Component c : root.getComponents()) {
            if (type.isInstance(c)) {
                return type.cast(c);
            }
            if (c instanceof Container child) {
                T nested = findFirst(child, type);
                if (nested != null) {
                    return nested;
                }
            }
        }
        return null;
    }

    private static JCheckBox findCheckBox(Container root, String text) {
        for (Component c : root.getComponents()) {
            if (c instanceof JCheckBox cb && text.equals(cb.getText())) {
                return cb;
            }
            if (c instanceof Container child) {
                JCheckBox nested = findCheckBox(child, text);
                if (nested != null) {
                    return nested;
                }
            }
        }
        return null;
    }

    private static void clickRadio(Container root, String actionCommand) {
        AbstractButton radio = findRadio(root, actionCommand);
        require(radio != null, "Missing radio button with actionCommand=" + actionCommand);
        radio.doClick();
    }

    private static JRadioButton findRadio(Container root, String actionCommand) {
        for (Component c : root.getComponents()) {
            if (c instanceof JRadioButton rb && actionCommand.equals(rb.getActionCommand())) {
                return rb;
            }
            if (c instanceof Container child) {
                JRadioButton nested = findRadio(child, actionCommand);
                if (nested != null) {
                    return nested;
                }
            }
        }
        return null;
    }

    private static boolean isPrincessFixed(BotClient bot) {
        try {
            Method m = bot.getClass().getMethod("isPrincessFixed");
            return Boolean.TRUE.equals(m.invoke(bot));
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException("Missing isPrincessFixed() on " + bot.getClass().getName(), e);
        }
    }

    private static Method findMethod(Class<?> cls, String name) {
        Class<?> current = cls;
        while (current != null) {
            for (Method m : current.getDeclaredMethods()) {
                if (m.getName().equals(name) && m.getParameterCount() == 0) {
                    m.setAccessible(true);
                    return m;
                }
            }
            current = current.getSuperclass();
        }
        throw new IllegalStateException("Missing zero-arg method " + name + " on " + cls.getName());
    }

    private static Game newCoreGame() {
        Game game = new Game();
        game.getOptions().initialize();
        game.getOptions().getOption(OptionsConstants.RULES_SYSTEM).setValue(OptionsConstants.RULES_CORE);
        return game;
    }

    private static MapSettings groundMap(String boardName) {
        MapSettings settings = MapSettings.getInstance();
        settings.setMedium(MapSettings.MEDIUM_GROUND);
        settings.setBoardsSelectedVector(List.of(boardName));
        settings.setBoardsAvailableVector(List.of(boardName));
        return settings;
    }

    private static Entity loadEntity(Path dataDir, String rel, int id, Player owner) throws Exception {
        File file = dataDir.resolve(rel).toFile();
        Entity entity = new MekFileParser(file).getEntity();
        entity.setId(id);
        entity.setOwner(owner);
        return entity;
    }

    /** The programs know buildings, swamp and magma, but no fuel tank. */
    private static String findBoardWithUnsupportedTerrain(Path dataDir) throws Exception {
        Path boards = dataDir.resolve("boards");
        try (var stream = Files.walk(boards)) {
            for (Path p : stream.filter(f -> f.toString().endsWith(".board")).sorted().toList()) {
                if (!Files.readString(p, java.nio.charset.StandardCharsets.ISO_8859_1).contains("fuel_tank:")) continue;
                String name = boards.relativize(p).toString().replace('\\', '/');
                return name.substring(0, name.length() - ".board".length());
            }
        }
        throw new AssertionError("No board with a fuel tank");
    }

    private static void require(boolean condition, String message) {
        if (!condition) {
            throw new AssertionError(message);
        }
    }
}
