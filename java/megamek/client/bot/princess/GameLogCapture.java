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
import java.util.Enumeration;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.TreeMap;
import java.util.UUID;
import megamek.client.bot.AIType;
import megamek.client.bot.BotClient;
import megamek.common.CriticalSlot;
import megamek.common.Hex;
import megamek.common.units.EntityMovementType;
import megamek.common.Player;
import megamek.common.board.Board;
import megamek.common.equipment.AmmoMounted;
import megamek.common.equipment.Mounted;
import megamek.common.equipment.WeaponMounted;
import megamek.common.game.Game;
import megamek.common.options.GameOptions;
import megamek.common.options.IOption;
import megamek.common.options.OptionsConstants;
import megamek.common.rules.core.CoreRulesManager;
import megamek.common.turns.SpecificEntityTurn;
import megamek.common.units.BipedMek;
import megamek.common.units.Entity;
import megamek.common.units.Mek;
import megamek.common.units.QuadMek;
import megamek.common.units.Terrain;
import megamek.common.units.Terrains;

/** Writes the Game Log's frames. They never hold player names, pilot names, chat or file paths. */
public final class GameLogCapture {
    public static final String FORMAT = "gamelog-v3";
    public static final String VERSION = "0.1.2";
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

    public record CapturedFrame(ObjectNode frame, long decisionCursor) {}

    private GameLogCapture() {}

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

    static List<Entity> roster(Game g) {
        if (g.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND)) {
            throw new IllegalStateException("Double blind is unsupported");
        }
        switch (g.getPhase()) {
            case MOVEMENT, INITIATIVE_REPORT, MOVEMENT_REPORT, FIRING_REPORT, PHYSICAL_REPORT, END_REPORT -> {}
            default -> throw new IllegalStateException("Waiting for a public movement or report phase");
        }
        if (g.getPhase().isSimultaneous(g)) {
            throw new IllegalStateException("Simultaneous movement is unsupported");
        }
        if (!OptionsConstants.RULES_CORE.equals(g.getOptions().getOption(OptionsConstants.RULES_SYSTEM).stringValue())
                || !(Game.rulesManager instanceof CoreRulesManager)) {
            throw new IllegalStateException("The Game log requires Core Rules");
        }
        var all = new TreeMap<Integer, Entity>();
        for (Entity e : g.getEntitiesVector()) {
            if (e.isHidden()) {
                throw new IllegalStateException("Hidden units are unsupported");
            }
            if (!(e instanceof BipedMek || e instanceof QuadMek)) {
                throw new IllegalStateException("Unsupported unit · " + e.getClass().getSimpleName());
            }
            if ((!e.isDeployed() || e.getPosition() == null) && GameLogCapture.alive(e)) {
                throw new IllegalStateException("Waiting for deployment");
            }
            all.put(e.getId(), e);
        }
        for (Entity e : g.getOutOfGameEntitiesVector()) {
            if (e.isHidden()) {
                throw new IllegalStateException("Hidden units are unsupported");
            }
            if (e instanceof Mek) {
                all.putIfAbsent(e.getId(), e);
            }
        }
        if (all.size() > MAX_UNITS) {
            throw new IllegalStateException("Game log supports up to 24 units");
        }
        if (all.values().stream().map(GameLogCapture::side).distinct().count() != 2) {
            throw new IllegalStateException("Waiting for two sides");
        }
        return List.copyOf(all.values());
    }

    static String key(Game game, List<Entity> units) {
        var b = new StringBuilder();
        b.append(game.getCurrentRound()).append('/').append(game.getPhase()).append('/').append(game.getTurnIndex());
        for (var u : units) {
            b.append('|').append(u.getId()).append('/').append(u.getPosition())
                .append('/').append(u.getFacing()).append('/').append(u.getHeat()).append('/').append(u.getTotalArmor())
                .append('/').append(u.getTotalInternal()).append('/').append(u.isProne()).append('/').append(u.isShutDown())
                .append('/').append(u.isDone()).append('/').append(u.getCrew().getHits()).append('/').append(u.moved)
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
            throw new IllegalStateException("A player seat is required");
        }
        ObjectNode root = JSON.createObjectNode();
        root.put("format", FORMAT);
        root.put("version", VERSION);
        root.put("anonPlayerId", GameLogSettings.validOrNewUuid(anonPlayerId));

        // Hexes that are not level 0 and clear
        Board board = g.getBoard();
        ObjectNode boardNode = root.putObject("board");
        boardNode.put("width", board.getWidth());
        boardNode.put("height", board.getHeight());
        ArrayNode boardsArr = boardNode.putArray("boards");
        try {
            var ms = g.getMapSettings();
            if (ms != null && ms.getBoardsSelectedVector() != null && !ms.getBoardsSelectedVector().isEmpty()) {
                for (String name : ms.getBoardsSelectedVector()) {
                    if (name != null && !name.isBlank()) {
                        boardsArr.add(name);
                    }
                }
            }
        } catch (RuntimeException ignored) {
            // The board's own name is used below.
        }
        if (boardsArr.isEmpty()) {
            String bName = board.getBoardName();
            if (bName != null && !bName.isBlank()) {
                boardsArr.add(bName);
            }
        }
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
        optsNode.put("rulesSystem", opts.getOption(OptionsConstants.RULES_SYSTEM).stringValue());
        ObjectNode nonDefault = optsNode.putObject("nonDefault");
        Enumeration<IOption> en = opts.getOptions();
        while (en != null && en.hasMoreElements()) {
            IOption opt = en.nextElement();
            if (opt == null || opt.getName() == null) {
                continue;
            }
            String current = String.valueOf(opt.stringValue());
            String def = String.valueOf(opt.getDefault());
            if (!current.equals(def) && !looksLikeLocalPath(current)) {
                nonDefault.put(opt.getName(), current);
            }
        }

        ArrayNode rosterArr = root.putArray("roster");
        for (int i = 0; i < units.size(); i++) {
            Entity e = units.get(i);
            ObjectNode unitNode = rosterArr.addObject();
            unitNode.put("id", e.getId());
            unitNode.put("slot", i);
            unitNode.put("player", e.getOwnerId());
            unitNode.put("you", GameLogCapture.side(e) == side);
            unitNode.put("botType", detectBotType(g, e.getOwner(), side, localBots, localPlayerId));
            unitNode.put("chassis", e.getChassis() != null ? e.getChassis() : "");
            unitNode.put("model", e.getModel() != null ? e.getModel() : "");
            unitNode.put("bv", e.calculateBattleValue());
            unitNode.put("tonnage", e.getWeight());
            unitNode.put("walkMp", e.getOriginalWalkMP());
            unitNode.put("jumpMp", e.getOriginalJumpMP());
            unitNode.put("gunnery", e.getCrew() != null ? e.getCrew().getGunnery() : 4);
            unitNode.put("piloting", e.getCrew() != null ? e.getCrew().getPiloting() : 5);
        }
        return root;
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

    private static String formatTerrain(Hex hex) {
        int[] types = hex.getTerrainTypes();
        if (types == null || types.length == 0) {
            return "";
        }
        StringBuilder sb = new StringBuilder();
        for (int type : types) {
            Terrain t = hex.getTerrain(type);
            if (t == null) {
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
            }
        }
        return sb.toString();
    }

    private static boolean looksLikeLocalPath(String value) {
        if (value == null) {
            return false;
        }
        String lower = value.toLowerCase(Locale.ROOT);
        return lower.contains(":\\") || lower.contains("/users/") || lower.contains("\\users\\");
    }

    static ObjectNode capture(Game g, int side) {
        return captureWithDecisions(g, side, 0L).frame();
    }

    public static CapturedFrame captureWithDecisions(Game g, int side, long decisionCursor) {
        var units = roster(g);
        if (units.stream().noneMatch(u -> GameLogCapture.side(u) == side)) {
            throw new IllegalStateException("A player seat is required");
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
        var views = rec.putArray("views");
        rec.putArray("advice");
        for (int i = 0; i < units.size(); i++) {
            var e = units.get(i);
            if (!GameLogCapture.alive(e)) {
                continue;
            }
            EntityMovementType moveType = (e.moved != null) ? e.moved : EntityMovementType.MOVE_NONE;
            ObjectNode v = views.addObject()
                .put("id", e.getId())
                .put("you", GameLogCapture.side(e) == side)
                .put("quad", e instanceof QuadMek)
                .put("slot", i)
                .put("unit", "Mek " + (i + 1))
                .put("x", e.getPosition().getX())
                .put("y", e.getPosition().getY())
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
                .put("mpUsed", Math.max(0, e.mpUsed))
                .put("moveType", moveType.name())
                .put("hexesMoved", Math.max(0, e.delta_distance));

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
            throw new IllegalStateException("No active units");
        }

        BotDecisionLog.DrainResult drained = BotDecisionLog.drainSince(decisionCursor);
        ArrayNode decisionsArr = rec.putArray("decisions");
        for (BotDecisionLog.Entry entry : drained.entries()) {
            decisionsArr.addObject()
                .put("seq", entry.seq())
                .put("round", entry.round())
                .put("phase", entry.phase())
                .put("entityId", entry.entityId())
                .put("botType", entry.botType())
                .put("fallback", entry.fallback())
                .put("reason", entry.reason())
                .put("summary", entry.summary());
        }
        return new CapturedFrame(rec, drained.cursor());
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
