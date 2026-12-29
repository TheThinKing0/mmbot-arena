// SPDX-License-Identifier: GPL-3.0-or-later
package megamek.client.bot.princess;

import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.ObjectMapper;
import com.fasterxml.jackson.databind.node.ArrayNode;
import com.fasterxml.jackson.databind.node.ObjectNode;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.time.Instant;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.Enumeration;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.TreeMap;
import java.util.UUID;
import java.util.regex.Pattern;
import megamek.client.bot.AIType;
import megamek.client.bot.BotClient;
import megamek.common.CriticalSlot;
import megamek.common.Hex;
import megamek.common.units.EntityMovementType;
import megamek.common.Player;
import megamek.common.board.Board;
import megamek.common.equipment.AmmoMounted;
import megamek.common.equipment.Minefield;
import megamek.common.equipment.Mounted;
import megamek.common.equipment.WeaponMounted;
import megamek.common.game.Game;
import megamek.common.interfaces.ILocationExposureStatus;
import megamek.common.options.GameOptions;
import megamek.common.options.IOption;
import megamek.common.options.OptionsConstants;
import megamek.common.rules.core.CoreRulesManager;
import megamek.common.turns.SpecificEntityTurn;
import megamek.common.units.BipedMek;
import megamek.common.units.Crew;
import megamek.common.units.Entity;
import megamek.common.units.Mek;
import megamek.common.units.QuadMek;
import megamek.common.units.Terrain;
import megamek.common.units.Terrains;

/** Writes the Game Log's session.json and frames. They never hold player names, pilot names, chat or file paths. */
public final class GameLogCapture {
    public static final String FORMAT = "gamelog-v4";
    public static final String VERSION = "0.2.1";
    public static final int MAX_UNITS = 24;

    private static final int[] FRONT_LOCS = {
        Mek.LOC_HEAD,
        Mek.LOC_CENTER_TORSO,
        Mek.LOC_RIGHT_TORSO,
        Mek.LOC_LEFT_TORSO,
        Mek.LOC_RIGHT_ARM,
        Mek.LOC_LEFT_ARM,
        Mek.LOC_RIGHT_LEG,
        Mek.LOC_LEFT_LEG,
    };
    private static final int[] REAR_LOCS = {
        Mek.LOC_CENTER_TORSO,
        Mek.LOC_RIGHT_TORSO,
        Mek.LOC_LEFT_TORSO,
    };

    static final ObjectMapper JSON = new ObjectMapper();
    /** Which build this is: bot-build.json, written by stage_unified.py. */
    private static final JsonNode BUILD = readBuild();
    // Only release overrides. Never enumerate the environment (even a variable name can contain private text).
    private static final List<String> SETTINGS = List.of("QUEEN_TEST_BUNDLE", "BOT_POSITION_SCORE", "BOT_CONTACT",
            "BOT_COUNCIL_PLAN", "BOT_QUEEN_PLAN");
    private static final Pattern PLAN_PART = Pattern.compile(
            "(?:dice|vote|mirror|even|expect|luck|ends|quick|extra|voice|falls|heads)=\\d+|(?:move|fire)=\\d+(?:,\\d+){3}|margin=-?\\d+(?:\\.\\d+)?");
    private static final Pattern QUEEN_PART = Pattern.compile("(?:moves|shots|score|contact|kills)=\\d+|first=(?:share|loss|forecast)");

    private static boolean knownSetting(String name, String value) {
        if (value == null || value.length() > 256) return false;
        return switch (name) {
            case "QUEEN_TEST_BUNDLE" -> value.equals("1") || value.equals("2");
            case "BOT_POSITION_SCORE", "BOT_CONTACT" -> value.matches("[0-9]{1,10}");
            case "BOT_COUNCIL_PLAN", "BOT_QUEEN_PLAN" -> value.isEmpty() || java.util.Arrays.stream(value.split(";", -1))
                    .allMatch(part -> PLAN_PART.matcher(part).matches() || name.equals("BOT_QUEEN_PLAN") && QUEEN_PART.matcher(part).matches());
            default -> false;
        };
    }

    public record CapturedFrame(ObjectNode frame, long decisionCursor) {}

    private GameLogCapture() {}

    private static JsonNode readBuild() {
        try (var in = GameLogCapture.class.getResourceAsStream("/bot-build.json")) {
            if (in != null) {
                return JSON.readTree(in);
            }
        } catch (IOException unreadable) {
            // Recorded as unknown.
        }
        return JSON.createObjectNode().put("tag", "unknown").put("core", "unknown");
    }

    /** The version sent with a log: the release's number, or one that names the commit of a candidate kit. */
    static String clientVersion() {
        return BUILD.path("clientVersion").asText(VERSION);
    }

    static Path localOutput() {
        String local = System.getenv("LOCALAPPDATA");
        if (local == null || local.isBlank()) {
            throw new IllegalStateException("Windows local application data is unavailable.");
        }
        Path root = Path.of(local);
        if (!root.isAbsolute() || root.getRoot().toString().startsWith("\\")) {
            throw new IllegalStateException("Expected a local Windows application-data folder.");
        }
        try {
            root = root.toRealPath();
            if (root.getRoot().toString().startsWith("\\")) {
                throw new IllegalStateException("Windows local application data is redirected to a network path.");
            }
            Path kit = root.resolve("MMBot Arena");
            Path output = kit.resolve("Game Log");
            for (Path directory : List.of(kit, output)) {
                if (Files.exists(directory, LinkOption.NOFOLLOW_LINKS)
                        && (!Files.isDirectory(directory) || !directory.toRealPath().equals(directory))) {
                    throw new IllegalStateException("The Game log folder is redirected.");
                }
            }
            return output;
        } catch (IOException failure) {
            throw new IllegalStateException("Windows local Game log storage is unavailable.", failure);
        }
    }

    /** A normal wait for a public position, distinct from a recorder failure. */
    static final class Unavailable extends IllegalStateException {
        Unavailable(String message) { super(message); }
    }

    static List<Entity> roster(Game g) {
        if (g.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND)) {
            throw new Unavailable("Double blind is unsupported");
        }
        switch (g.getPhase()) {
            case MOVEMENT, INITIATIVE_REPORT, MOVEMENT_REPORT, FIRING_REPORT, PHYSICAL_REPORT, END_REPORT -> {}
            default -> throw new Unavailable("Waiting for a public movement or report phase");
        }
        if (g.getPhase().isSimultaneous(g)) {
            throw new Unavailable("Simultaneous movement is unsupported");
        }
        if (!OptionsConstants.RULES_CORE.equals(g.getOptions().getOption(OptionsConstants.RULES_SYSTEM).stringValue())
                || !(Game.rulesManager instanceof CoreRulesManager)) {
            throw new Unavailable("The Game log requires Core Rules");
        }
        boolean mixed = MixedUnits.active(g);
        var all = new TreeMap<Integer, Entity>();
        for (Entity e : g.getEntitiesVector()) {
            if (e.isHidden()) {
                throw new Unavailable("Hidden units are unsupported");
            }
            if (!(e instanceof BipedMek || e instanceof QuadMek || BigMeks.enabled() && e.isTripodMek()) && !(mixed && !(e instanceof Mek))) {
                throw new Unavailable("Unsupported unit · " + e.getClass().getSimpleName());
            }
            if ((!e.isDeployed() || e.getPosition() == null) && GameLogCapture.alive(e) && !mixed) {
                throw new Unavailable("Waiting for deployment");
            }
            if (!mixed || !(e instanceof megamek.common.units.EjectedCrew)) all.put(e.getId(), e);
        }
        for (Entity e : g.getOutOfGameEntitiesVector()) {
            if (e.isHidden()) {
                throw new Unavailable("Hidden units are unsupported");
            }
            if (e instanceof Mek || mixed && MixedUnits.otherUnit(e)) {
                all.putIfAbsent(e.getId(), e);
            }
        }
        if (all.size() > MAX_UNITS) {
            throw new Unavailable("Game log supports up to 24 units");
        }
        if (all.values().stream().map(GameLogCapture::side).distinct().count() != 2) {
            throw new Unavailable("Waiting for two sides");
        }
        return List.copyOf(all.values());
    }

    /** Changes when there is something new to record. */
    static String key(Game game, int round, List<Entity> units) {
        var b = new StringBuilder();
        b.append(round).append('/').append(game.getPhase()).append('/').append(game.getTurnIndex());
        for (var u : units) {
            b.append('|').append(u.getId()).append('/').append(u.getPosition())
                .append('/').append(u.getFacing()).append('/').append(u.getHeat()).append('/').append(u.getTotalArmor())
                .append('/').append(u.getTotalInternal()).append('/').append(u.isProne()).append('/').append(u.isShutDown())
                .append('/').append(u.isDone()).append('/').append(crew(JSON.createObjectNode(), u.getCrew())).append('/').append(u.moved)
                .append('/').append(GameLogCapture.alive(u)).append('/').append(u.getSecondaryFacing())
                .append('/').append(u.getAlreadyTwisted());
        }
        return b.toString();
    }

    /** The recording's {@code session.json}: map, options and units. */
    public static ObjectNode buildSession(Game g, int side, Map<String, ?> localBots) {
        return buildSession(g, side, localBots, -1);
    }

    public static ObjectNode buildSession(Game g, int side, Map<String, ?> localBots, int localPlayerId) {
        return buildSession(g, side, localBots, localPlayerId, GameLogSettings.load().anonPlayerId());
    }

    public static ObjectNode buildSession(
            Game g,
            int side,
            Map<String, ?> localBots,
            int localPlayerId,
            String anonPlayerId) {
        var units = roster(g);
        if (units.stream().noneMatch(u -> GameLogCapture.side(u) == side)) {
            throw new Unavailable("A player seat is required");
        }
        ObjectNode root = JSON.createObjectNode();
        root.put("format", FORMAT);
        root.put("version", VERSION);
        markMixed(g, root);
        root.putObject("build").put("tag", BUILD.path("tag").asText()).put("core", BUILD.path("core").asText());
        root.put("anonPlayerId", GameLogSettings.validOrNewUuid(anonPlayerId));

        // Hexes that are not level 0 and clear
        Board board = g.getBoard();
        ObjectNode boardNode = root.putObject("board");
        boardNode.put("width", board.getWidth());
        boardNode.put("height", board.getHeight());
        var sheets = new ArrayList<String>();
        try {
            var ms = g.getMapSettings();
            if (ms != null && ms.getBoardsSelectedVector() != null && !ms.getBoardsSelectedVector().isEmpty()) {
                for (String name : ms.getBoardsSelectedVector()) {
                    if (name != null && !name.isBlank()) {
                        sheets.add(name);
                    }
                }
            }
        } catch (RuntimeException ignored) {
            // The board's own name is used below.
        }
        if (sheets.isEmpty()) {
            String bName = board.getBoardName();
            if (bName != null && !bName.isBlank()) {
                sheets.add(bName);
            }
        }
        ArrayNode boardsArr = boardNode.putArray("boards");
        GameLogDesigns.maps(sheets).forEach(boardsArr::add);
        ArrayNode hexesArr = boardNode.putArray("hexes");
        for (int y = 0; y < board.getHeight(); y++) {
            for (int x = 0; x < board.getWidth(); x++) {
                Hex hex = board.getHex(x, y);
                if (hex == null) {
                    continue;
                }
                int level = hex.getLevel();
                String terrainStr = formatTerrain(hex);
                if (level == 0 && terrainStr.isEmpty()) {
                    continue;
                }
                ArrayNode entry = hexesArr.addArray();
                entry.add(x);
                entry.add(y);
                entry.add(level);
                entry.add(terrainStr);
            }
        }

        ObjectNode optsNode = root.putObject("options");
        GameOptions opts = g.getOptions();
        optsNode.put("rulesSystem", OptionsConstants.RULES_CORE);  // checked by roster
        ObjectNode nonDefault = optsNode.putObject("nonDefault");
        Enumeration<IOption> en = opts.getOptions();
        while (en != null && en.hasMoreElements()) {
            IOption opt = en.nextElement();
            if (opt == null || opt.getName() == null) {
                continue;
            }
            String current = String.valueOf(opt.stringValue());
            String def = String.valueOf(opt.getDefault());
            if (!current.equals(def) && safeOption(opt.getName(), current)) {
                nonDefault.put(opt.getName(), current);
            }
        }

        root.set("conditions", conditions(g));

        Map<Integer, String> custom = GameLogDesigns.labels(g);
        ArrayNode rosterArr = root.putArray("roster");
        for (int i = 0; i < units.size(); i++) {
            Entity e = units.get(i);
            ObjectNode unitNode = rosterArr.addObject();
            unitNode.put("id", e.getId());
            unitNode.put("slot", i);
            unitNode.put("player", e.getOwnerId());
            unitNode.put("you", GameLogCapture.side(e) == side);
            unitNode.put("botType", detectBotType(g, e.getOwner(), side, localBots, localPlayerId));
            String label = custom.get(e.getId());
            unitNode.put("chassis", label != null ? label : e.getChassis() != null ? e.getChassis() : "");
            unitNode.put("model", label == null && e.getModel() != null ? e.getModel() : "");
            unitNode.put("bv", e.calculateBattleValue());
            unitNode.put("tonnage", e.getWeight());
            unitNode.put("walkMp", e.getOriginalWalkMP());
            unitNode.put("jumpMp", e.getOriginalJumpMP());
            unitNode.put("gunnery", e.getCrew() != null ? e.getCrew().getGunnery() : 4);
            unitNode.put("piloting", e.getCrew() != null ? e.getCrew().getPiloting() : 5);
            recordTarget(unitNode, e, side);
            if (e instanceof Mek) asDesigned(unitNode, e);
            else contactKind(unitNode, e);
        }

        ArrayNode players = root.putArray("players");
        for (Player player : g.getPlayersList()) {
            if (units.stream().anyMatch(u -> u.getOwnerId() == player.getId())) {
                players.addObject().put("player", player.getId()).put("team", player.getTeam());
            }
        }
        ArrayNode bots = root.putArray("bots");
        for (Player player : g.getPlayersList()) {
            if ((player.isBot() || player.isGhost()) && localBots != null && localBots.get(player.getName()) instanceof BotClient bot) {
                var row = bots.addObject().put("player", player.getId());
                describeBot(row, bot.getAIType());
                if (bot instanceof UnifiedNativeBot nativeBot) row.put("program", nativeBot.verifiedSha256);
            }
        }
        return root;
    }

    /** Armor, internal structure, equipment by location and slot as designed. */
    private static void asDesigned(ObjectNode row, Entity e) {
        ArrayNode armor = row.putArray("designArmor");
        for (int loc : FRONT_LOCS) {
            armor.add(Math.max(0, e.getOArmor(loc)));
        }
        for (int loc : REAR_LOCS) {
            armor.add(Math.max(0, e.getOArmor(loc, true)));
        }
        ArrayNode internal = row.putArray("designInternal");
        for (int loc : FRONT_LOCS) {
            internal.add(Math.max(0, e.getOInternal(loc)));
        }
        if (e instanceof Mek mek) {
            try {
                row.put("design", GameLogDesigns.design(mek));
            } catch (RuntimeException unwritable) {
                // The rest of the log does without.
            }
        }
    }

    /** Weather and the other planetary conditions, by MegaMek's own names. */
    static ObjectNode conditions(Game g) {
        var now = g.getPlanetaryConditions();
        return JSON.createObjectNode()
            .put("weather", now.getWeather().name())
            .put("wind", now.getWind().name())
            .put("windDirection", now.getWindDirection().name())
            .put("windMin", now.getWindMin().name())
            .put("windMax", now.getWindMax().name())
            .put("shiftingWindDirection", now.shiftingWindDirection())
            .put("shiftingWindStrength", now.shiftingWindStrength())
            .put("light", now.getLight().name())
            .put("fog", now.getFog().name())
            .put("blowingSand", now.getBlowingSand().name())
            .put("temperature", now.getTemperature())
            .put("atmosphere", now.getAtmosphere().name())
            .put("taint", now.getAtmosphericTaint().name())
            .put("gravity", now.getGravity())
            .put("emi", now.getEMI().name())
            .put("terrainAffected", now.isTerrainAffected());
    }

    private static final String[] MINES = {"conventional", "commandDetonated", "vibrabomb", "active", "emp", "inferno", "tripwire", "pitfall"};

    /** The minefields this player knows of, as [x, y, kind, density, setting, player number]. */
    static ArrayNode minefields(Game g) {
        var known = new ArrayList<Minefield>();
        for (var hexes = g.getMinedCoords(); hexes.hasMoreElements(); ) {
            known.addAll(g.getMinefields(hexes.nextElement()));
        }
        known.sort(Comparator.comparingInt((Minefield m) -> m.getCoords().getY()).thenComparingInt(m -> m.getCoords().getX())
            .thenComparingInt(Minefield::getType).thenComparingInt(Minefield::getPlayerId));
        ArrayNode rows = JSON.createArrayNode();
        for (Minefield m : known) {
            rows.addArray().add(m.getCoords().getX()).add(m.getCoords().getY())
                .add(m.getType() >= 0 && m.getType() < MINES.length ? MINES[m.getType()] : "type" + m.getType())
                .add(m.getDensity()).add(m.getSetting()).add(m.getPlayerId());
        }
        return rows;
    }

    /** The build of a bot that plays on this computer: Queen and Council also have a program and its settings. */
    private static void describeBot(ObjectNode row, AIType type) {
        row.put("botType", labelForAIType(type)).put("build", BUILD.path("tag").asText());
        String role = type == null ? null : type.nativeRole();
        if (role == null) {
            return;
        }
        JsonNode built = BUILD.path("settings").path(role);
        ObjectNode settings = JSON.createObjectNode();
        for (String name : SETTINGS) {
            String value = System.getenv(name);
            JsonNode preset = built.path(name);
            if (knownSetting(name, value)) settings.put(name, value);
            else if (value == null && (preset.isTextual() || preset.isNumber()) && knownSetting(name, preset.asText())) settings.set(name, preset);
        }
        row.set("settings", built.isObject() || !settings.isEmpty() ? settings : null);  // null: staged without a word on them
    }

    /**
     * "crew": hits taken and whether unconscious, for each crew member; "inCommand": the one who pilots; and that one's skills.
     * Six hits are death. Names stay out: players type them.
     */
    private static ObjectNode crew(ObjectNode view, Crew crew) {
        if (crew == null) {
            return view;
        }
        ArrayNode members = view.putArray("crew");
        for (int i = 0; i < crew.getSlotCount(); i++) {
            members.addArray().add(crew.getHits(i)).add(crew.isUnconscious(i));
        }
        return view.put("inCommand", crew.getCurrentPilotIndex()).put("gunnery", crew.getGunnery()).put("piloting", crew.getPiloting());
    }

    private static String detectBotType(
            Game g,
            Player owner,
            int localSide,
            Map<String, ?> localBots,
            int localPlayerId) {
        if (owner == null) {
            return "Unknown";
        }
        if (!owner.isBot() && !owner.isGhost()) {
            return owner.getId() == localPlayerId || localPlayerId < 0 && sideOf(owner) == localSide ? "Human" : "Remote";
        }
        if (localBots != null) {
            Object bot = localBots.get(owner.getName());
            if (bot instanceof BotClient bc) {
                return labelForAIType(bc.getAIType());
            }
        }
        Map<String, AIType> botTypes = g.getBotTypes();
        if (botTypes != null) {
            AIType saved = botTypes.get(owner.getName());
            if (saved != null) {
                return labelForAIType(saved);
            }
        }
        if (localPlayerId >= 0 && owner.getId() == localPlayerId) {
            return "Human";
        }
        if (!owner.isBot()) {
            return (localPlayerId < 0 && sideOf(owner) == localSide) ? "Human" : "Remote";
        }
        return "Remote bot";
    }

    private static String labelForAIType(AIType type) {
        if (type == null) {
            return "Unknown";
        }
        return switch (type) {
            case COUNCIL, QUEEN -> type.displayName();
            case PRINCESS_FIXED -> "Princess Fixed";
            case PRINCESS -> "Princess Original";
            case CASPAR -> "Caspar";
        };
    }

    private static final java.util.Set<Integer> INCLINES = java.util.Set.of(Terrains.INCLINE_TOP, Terrains.INCLINE_BOTTOM, Terrains.INCLINE_HIGH_TOP,
        Terrains.INCLINE_HIGH_BOTTOM);

    /**
     * The hex's terrain as a board file has it: name, level and, where it has a say in the game, exits: the sides to which a road, a bridge, a
     * building or a cliff goes on. A game's map can be built again from this and the levels, also a generated one or one of several sheets.
     * Inclines are left out: MegaMek works them out from the levels, only to draw them, and only if the player's display settings ask for it.
     */
    static String formatTerrain(Hex hex) {
        int[] types = hex.getTerrainTypes();
        if (types == null || types.length == 0) {
            return "";
        }
        StringBuilder sb = new StringBuilder();
        for (int type : types) {
            Terrain t = hex.getTerrain(type);
            if (t == null || INCLINES.contains(type)) {
                continue;
            }
            if (!sb.isEmpty()) {
                sb.append(';');
            }
            String name = Terrains.getName(type);
            sb.append(name != null ? name : ("t" + type));
            int lvl = t.getLevel();
            if (lvl != Terrain.LEVEL_NONE) {
                sb.append(':').append(lvl);
                if (t.hasExitsSpecified() || t.getExits() != 0 || Terrains.exitableTerrain(type)) {
                    sb.append(':').append(t.getExits());
                }
            }
        }
        return sb.toString();
    }

    private static boolean safeOption(String name, String value) {
        if (value.equals("true") || value.equals("false") || value.matches("-?\\d+(?:\\.\\d+)?(?:[eE][+-]?\\d+)?")) return true;
        // Imported CHOICE options can contain arbitrary strings. Only keep the choices offered for this key.
        return switch (name) {
            case OptionsConstants.RULES_SYSTEM -> List.of(OptionsConstants.RULES_CORE, OptionsConstants.RULES_TW).contains(value);
            case OptionsConstants.ALLOWED_TECH_LEVEL -> List.of(megamek.common.TechConstants.T_SIMPLE_NAMES).contains(value);
            case OptionsConstants.GAME_MASTER_VOTE_THRESHOLD -> List.of(OptionsConstants.GAME_MASTER_VOTE_UNANIMOUS,
                    OptionsConstants.GAME_MASTER_VOTE_MAJORITY).contains(value);
            case OptionsConstants.ADVANCED_GHOST_TARGET_MODE -> List.of(OptionsConstants.GHOST_TARGET_MODE_LEGACY,
                    OptionsConstants.GHOST_TARGET_MODE_STANDARD).contains(value);
            case OptionsConstants.ADVANCED_NEURAL_INTERFACE_MODE -> List.of(OptionsConstants.NEURAL_INTERFACE_MODE_OFF,
                    OptionsConstants.NEURAL_INTERFACE_MODE_PILOT_ONLY, OptionsConstants.NEURAL_INTERFACE_MODE_FULL_TRACKING).contains(value);
            default -> false;
        };
    }

    // A log started from a save has no declaration events for earlier rounds.
    // Never carry a launch solution in a log, even for the firing side.
    private static void inbound(ObjectNode frame, Game game) {
        if (!Wire6.artilleryEnabled()) return;
        var rows = JSON.createArrayNode();
        for (var a : java.util.Collections.list(game.getArtilleryAttacks())) {
            int due = (int) Wire6.flight(a, "coreDue");
            if (due < game.getCurrentRound() || due <= 0) continue;
            rows.addObject().put("id", a.getEntityId()).put("weapon", a.getWeaponId())
                  .put("payload", (String) Wire6.flight(a, "coreLoad")).put("due", due);
        }
        for (var a : game.getEnemyArtilleryInbound()) {
            int due = (int) Wire6.flight(a, "due");
            if (due < game.getCurrentRound() || due <= 0) continue;
            rows.addObject().put("id", a.firingEntityId()).put("weapon", (int) Wire6.flight(a, "mount"))
                  .put("payload", (String) Wire6.flight(a, "payload")).put("due", due);
        }
        if (!rows.isEmpty()) frame.set("artilleryV1", rows);
    }

    static ObjectNode capture(Game g, int side) {
        return captureWithDecisions(g, side, 0L).frame();
    }

    public static CapturedFrame captureWithDecisions(Game g, int side, long decisionCursor) {
        var units = roster(g);
        if (units.stream().noneMatch(u -> GameLogCapture.side(u) == side)) {
            throw new Unavailable("A player seat is required");
        }
        int activeId = (g.getTurn() instanceof SpecificEntityTurn st) ? st.getEntityNum() : -1;
        var rec = JSON.createObjectNode()
            .put("round", g.getCurrentRound())
            .put("phase", g.getPhase().name())
            .put("features", FORMAT)
            .put("reviewOnly", true)
            .put("quad", units.stream().anyMatch(QuadMek.class::isInstance))
            .put("pilotFlee", g.getOptions().booleanOption(OptionsConstants.ADVANCED_GROUND_MOVEMENT_EJECTED_PILOTS_FLEE))
            .put("turn", g.getTurnIndex())
            .put("activeId", activeId)
            .put("frame", UUID.randomUUID().toString())
            .put("width", g.getBoard().getWidth())
            .put("height", g.getBoard().getHeight());
        inbound(rec, g);
        markMixed(g, rec);
        var views = rec.putArray("views");
        rec.putArray("advice");
        for (int i = 0; i < units.size(); i++) {
            var e = units.get(i);
            if (!GameLogCapture.alive(e) || e.getPosition() == null || !e.isDeployed()) {
                continue;
            }
            EntityMovementType moveType = (e.moved != null) ? e.moved : EntityMovementType.MOVE_NONE;
            ObjectNode v = views.addObject()
                .put("id", e.getId())
                .put("you", GameLogCapture.side(e) == side)
                .put("quad", e instanceof QuadMek)
                .put("slot", i)
                .put("unit", (e instanceof Mek ? "Mek " : "Unit ") + (i + 1))
                .put("x", e.getPosition().getX())
                .put("y", e.getPosition().getY())
                .put("elevation", e.getElevation())
                .put("facing", e.getFacing())
                .put("secondaryFacing", e.getSecondaryFacing())
                .put("armor", Math.max(0, e.getTotalArmor()))
                .put("internal", Math.max(0, e.getTotalInternal()))
                .put("heat", Math.max(0, e.getHeat()))
                .put("prone", e.isProne())
                .put("shutdown", e.isShutDown())
                .put("destroyed", e.isDestroyed())
                .put("immobile", e.isImmobile())
                .put("moved", moveType != EntityMovementType.MOVE_NONE)
                .put("done", e.isDone())
                .put("mpUsed", Math.max(0, e.mpUsed))
                .put("moveType", moveType.name())
                .put("hexesMoved", Math.max(0, e.delta_distance));

            int[] big = BigMeks.state(e);
            if (big.length != 0) {
                var extension = v.putArray("big");
                for (int value : big) extension.add(value);
            }
            recordTarget(v, e, side);
            crew(v, e.getCrew());
            if (!(e instanceof Mek)) {
                contactKind(v, e);
                continue;
            }

            ArrayNode armorLocs = v.putArray("armorLocs");
            for (int loc : FRONT_LOCS) {
                armorLocs.add(Math.max(0, e.getArmor(loc)));
            }
            for (int loc : REAR_LOCS) {
                armorLocs.add(Math.max(0, e.getArmor(loc, true)));
            }

            ArrayNode internalLocs = v.putArray("internalLocs");
            for (int loc : FRONT_LOCS) {
                internalLocs.add(Math.max(0, e.getInternal(loc)));
            }

            ArrayNode breached = v.putArray("breached");
            for (int loc : FRONT_LOCS) {
                if (e.getLocationStatus(loc) == ILocationExposureStatus.BREACHED) {
                    breached.add(e.getLocationAbbr(loc));
                }
            }

            ArrayNode weaponsArr = v.putArray("weapons");
            for (Mounted<?> m : e.getEquipment()) {
                if (!(m instanceof WeaponMounted || m instanceof AmmoMounted)) {
                    continue;
                }
                int eqNum = e.getEquipmentNum(m);
                String shortName = (m.getType() != null && m.getType().getShortName() != null)
                        ? m.getType().getShortName()
                        : m.getShortName();
                boolean destroyed = m.isDestroyed() || m.isMissing();
                boolean jammed = m.isJammed();
                int shotsLeft = Math.max(0, m.getUsableShotsLeft());
                ArrayNode item = weaponsArr.addArray();
                item.add(eqNum);
                item.add(shortName != null ? shortName : "");
                item.add(destroyed);
                item.add(jammed);
                item.add(shotsLeft);
            }

            ArrayNode critsArr = v.putArray("crits");
            for (int loc : FRONT_LOCS) {
                int slotCount = e.getNumberOfCriticalSlots(loc);
                for (int s = 0; s < slotCount; s++) {
                    CriticalSlot cs = e.getCritical(loc, s);
                    if (cs == null || (!cs.isDestroyed() && !cs.isHit() && !cs.isDamaged())) {
                        continue;
                    }
                    String name;
                    if (cs.getType() == CriticalSlot.TYPE_SYSTEM) {
                        name = (e instanceof Mek mek) ? mek.getSystemName(cs.getIndex()) : ("sys" + cs.getIndex());
                    } else if (cs.getMount() != null && cs.getMount().getType() != null
                            && cs.getMount().getType().getShortName() != null) {
                        name = cs.getMount().getType().getShortName();
                    } else {
                        name = "eq" + cs.getIndex();
                    }
                    critsArr.add(e.getLocationAbbr(loc) + ":" + s + ":" + name);
                }
            }
        }
        if (views.isEmpty()) {
            throw new Unavailable("No active units");
        }

        return new CapturedFrame(rec, decisions(g, decisionCursor, rec));
    }

    private static void recordTarget(ObjectNode row, Entity e, int viewerSide) {
        if (!TargetMenu.selected(e.getGame()) || !MixedUnits.otherUnit(e) || !MixedUnits.live(e) || !e.isDeployed() || e.isHidden()
              || e.getPosition() == null) return;
        try {
            var sheet = new StringBuilder();
            TargetSheets.append(sheet, e, side(e) != viewerSide);
            // The design label already follows the anonymisation policy in the roster.
            // Never put arbitrary names, even hex encoded, into a public log.
            row.put("targetSheetV1", GameLogDesigns.publicSheet(sheet.toString()));
        } catch (RuntimeException unsupported) {
            row.put("targetSheetUnavailable", true);
        }
    }

    private static void markMixed(Game game, ObjectNode row) {
        if (TargetMenu.selected(game)) {
            row.put("unitsVersion", 1);
            if (game.getOptions().booleanOption(megamek.common.options.OptionsConstants.ADVANCED_COMBAT_TAC_OPS_VEHICLE_EFFECTIVE))
                row.put("tacops_vehicle_effective", true);
        }
        if (MixedUnits.active(game)) {
            row.put("mixedUnitsVersion", 1).put("mixedUnitState", TargetMenu.selected(game) ? "sheets" : "contact-only").put("trainingEligible", false);
        }
    }

    private static void contactKind(ObjectNode row, Entity unit) {
        row.put("unitType", unit.getClass().getSimpleName());
        // Identify contacts with the shared model's kind names without admitting a rule sheet.
        if (unit instanceof megamek.common.battleArmor.BattleArmor) row.put("unitKind", "ba");
        else if (unit.isConventionalInfantry()) row.put("unitKind", "infantry");
        else if (unit.getClass() == megamek.common.units.VTOL.class) row.put("unitKind", "vtol");
        else if (unit.getClass() == megamek.common.units.Tank.class) {
            switch (unit.getMovementMode()) {
                case TRACKED, WHEELED, HOVER -> row.put("unitKind", "ground");
                default -> { }
            }
        }
    }

    // Only fixed text from UnifiedNativeBot, even if a future caller passes a program reply.
    private static final java.util.Set<String> REASONS = java.util.Set.of("", "Double Blind is on", "hidden units",
            "the bot program is not running", "a unit or rule it does not support", "its route could not be played",
            "it took too long to decide", "a situation it does not support");
    private static final java.util.Set<String> PHASES = java.util.Set.of("GAME", "DEPLOYMENT", "MOVEMENT", "FIRING", "PHYSICAL",
            "deployment", "movement", "firing", "physical", "turn");
    private static final Pattern SUMMARY = Pattern.compile("move|fire|physical|target=-?\\d+ weapons=\\d+"
            + "|dest=Coords \\(-?\\d+, -?\\d+\\); \\d+ f=\\d+"
            + "|dest=\\((?:-?\\d+,-?\\d+|-,-)\\) f=-?\\d+ mp=\\d+ MOVE_(?:NONE|WALK|RUN|JUMP|SPRINT|SKID|CAREFUL_STAND)"
            + "|kind=(?:physical|(?:Punch|Kick|Club|Push|Charge|Dfa|BrushOff|Thrash)AttackAction) target=-?\\d+ actions=\\d+");

    /** Puts the bots' reasons since the given one into the row, and says which is the last. */
    static long decisions(Game g, long since, ObjectNode row) {
        BotDecisionLog.DrainResult drained = BotDecisionLog.drainSince(g, since);
        markMixed(g, row);
        ArrayNode decisionsArr = row.putArray("decisions");
        for (BotDecisionLog.Entry entry : drained.entries()) {
            String reason = GameLogDesigns.scrub(g, entry.reason());
            String summary = GameLogDesigns.scrub(g, entry.summary());
            var decision = decisionsArr.addObject()
                .put("seq", entry.seq())
                .put("round", entry.round())
                .put("phase", PHASES.contains(entry.phase()) || java.util.Arrays.stream(megamek.common.enums.GamePhase.values())
                      .anyMatch(p -> p.name().equals(entry.phase()))
                      ? entry.phase() : "unknown")
                .put("entityId", entry.entityId())
                .put("botType", AIType.OFFERED.stream().anyMatch(type -> type.displayName().equals(entry.botType())) ? entry.botType() : "unknown")
                .put("fallback", entry.fallback())
                .put("reason", REASONS.contains(reason) ? reason : "unknown")
                .put("summary", SUMMARY.matcher(summary).matches() ? summary : "");
            if (java.util.Set.of("native", "manual", "princess-fixed").contains(entry.decider())) {
                decision.put("decider", entry.decider()).put("turn", entry.turn());
            }
        }
        return drained.cursor();
    }

    static void append(Path file, JsonNode node) throws IOException {
        Files.writeString(file, node + "\n", StandardCharsets.UTF_8,
                StandardOpenOption.CREATE, StandardOpenOption.APPEND);
    }

    static void mark(Path file, JsonNode frame, String kind, int actor, int candidate, String note)
            throws IOException {
        var flag = JSON.createObjectNode().put("frame", frame.get("frame").asText()).put("kind", kind)
            .put("unit", actor).put("candidate", candidate).put("note", note)
            .put("at", Instant.now().toString()).put("model", frame.path("model").asText())
            .put("reviewOnly", true);
        append(file, flag);
    }

    /** The team, or an id per player without teams. */
    static int side(Entity e) {
        return sideOf(e.getOwner());
    }

    public static int sideOf(megamek.common.Player p) {
        return p.getTeam() == megamek.common.Player.TEAM_NONE ? 1000 + p.getId() : p.getTeam();
    }

    static boolean alive(Entity e) {
        return !e.isDestroyed() && !e.isDoomed() && !e.isCarcass()
                && e.getRemovalCondition() == megamek.common.interfaces.IEntityRemovalConditions.REMOVE_UNKNOWN;
    }

    static final String[] DIR = {"N", "NE", "SE", "S", "SW", "NW"};
    static String loc(int x, int y) {
        return String.format(Locale.US, "%02d%02d", x + 1, y + 1);
    }
}
