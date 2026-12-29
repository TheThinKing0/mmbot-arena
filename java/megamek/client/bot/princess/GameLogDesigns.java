package megamek.client.bot.princess;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.regex.Pattern;
import megamek.common.board.Board;
import megamek.common.game.Game;
import megamek.common.loaders.MapSettings;
import megamek.common.units.Entity;
import megamek.common.units.Mek;

/**
 * What the Game Log says of a design, and of a map. The names of a player's own design are what the player typed, so the log calls it "Custom Mek 1", numbered
 * within the game; two Meks of the same name share a number. A name that one of MegaMek's own Meks has stays. Maps likewise: "Custom map 1".
 */
final class GameLogDesigns {
    private static final Set<String> STOCK = stock("/stock-meks.txt");
    private static final Set<String> BOARDS = stock("/stock-boards.txt");
    /** The technical lines of a unit file, by their key. Names, sources, factions, quirks and descriptions are not among them. */
    private static final Pattern TECHNICAL = Pattern.compile("(?i)(config|techbase|rules level|mass|engine|structure|myomer|cockpit|gyro|ejection|heat sink kit"
        + "|clancaseoptedoutlocs|heat sinks|base chassis heat sinks|nocrit|walk mp|jump mp|([a-z]{2,3} )?armor|weapons):.*");

    private GameLogDesigns() {}

    /** Empty if the list is missing: then no name is kept. */
    private static Set<String> stock(String list) {
        try (var in = GameLogDesigns.class.getResourceAsStream(list)) {
            if (in != null) {
                return new HashSet<>(new String(in.readAllBytes(), StandardCharsets.UTF_8).lines().toList());
            }
        } catch (IOException unreadable) {
            // As if missing.
        }
        return Set.of();
    }

    /**
     * The map sheets as MegaMek names them: a path under data/boards, or only the last part of one; "[GENERATED]" and the like; with a mark in
     * front if the sheet is turned; a surprise map as a list of those it was drawn from. Only a player's own sheets get a label.
     */
    static List<String> maps(List<String> names) {
        var numbers = new LinkedHashMap<String, Integer>();
        var shown = new ArrayList<String>();
        for (String name : names) {
            var parts = new ArrayList<String>();
            for (String part : name.split("\n")) {
                String mark = "";
                for (String start : new String[] {MapSettings.BOARD_SURPRISE, MapSettings.BOARD_GENERATED, MapSettings.BOARD_RANDOM, Board.BOARD_REQUEST_ROTATION}) {
                    if (part.startsWith(start)) {
                        mark += start;
                        part = part.substring(start.length());
                    }
                }
                String path = part.replace('\\', '/').replaceAll("^/+", "");
                boolean stock = path.isEmpty() || BOARDS.contains(path)
                    || path.indexOf('/') < 0 && BOARDS.stream().anyMatch(board -> board.endsWith("/" + path));
                parts.add(mark + (stock ? part : "Custom map " + numbers.computeIfAbsent(path, ignored -> numbers.size() + 1)));
            }
            shown.add(String.join("\n", parts));
        }
        return shown;
    }

    /** The label of each unit with a name of the player's own, by unit id. */
    static Map<Integer, String> labels(Game game) {
        var units = new TreeMap<Integer, Entity>();
        game.getOutOfGameEntitiesVector().forEach(unit -> units.put(unit.getId(), unit));
        game.getEntitiesVector().forEach(unit -> units.put(unit.getId(), unit));
        var numbers = new LinkedHashMap<String, Integer>();
        var others = new LinkedHashMap<String, Integer>();
        var labels = new TreeMap<Integer, String>();
        for (Entity unit : units.values()) {
            String name = unit.getShortNameRaw();
            if (!(unit instanceof Mek)) {
                // Only Meks have a shipped stock-name list.
                labels.put(unit.getId(), "Custom unit " + others.computeIfAbsent(name, ignored -> others.size() + 1));
            } else if (!STOCK.contains(name)) {
                labels.put(unit.getId(), "Custom Mek " + numbers.computeIfAbsent(name, ignored -> numbers.size() + 1));
            }
        }
        return labels;
    }

    /** Only U1 names a unit. W1 and B1 name equipment types from the game. */
    static String publicSheet(String text) {
        return text.replaceAll("(?m)^(U1\\t[^\\n]*?\\t)design=[^\\t\\n]*", "$1design=3f");
    }

    /** The text with the names of the players' own designs replaced, longest first. */
    static String scrub(Game game, String text) {
        if (text == null || text.isEmpty()) {
            return text;
        }
        Map<Integer, String> labels = labels(game);
        var typed = new ArrayList<String[]>();
        labels.forEach((id, label) -> {
            Entity unit = game.getEntityFromAllSources(id);
            if (unit != null) {
                for (String name : new String[] {unit.getShortNameRaw(), unit.getFullChassis(), unit.getChassis(), unit.getModel()}) {
                    if (name != null && name.trim().length() > 2) {  // "A" would be found in every sentence
                        typed.add(new String[] {name, label});
                    }
                }
            }
        });
        typed.sort(Comparator.comparingInt((String[] pair) -> -pair[0].length()));
        for (String[] pair : typed) {
            text = text.replace(pair[0], pair[1]);
        }
        return text;
    }

    /**
     * The design as a unit file has it, without anything that a player can have typed: only technical lines, the weapons and the slots. MegaMek
     * writes the descriptions after the last location, and a line of those may look like a technical one, so nothing is read from there on.
     */
    static String design(Mek mek) {
        // getMtf writes these headers verbatim. A newline could introduce a fake technical line or slot.
        for (String field : new String[] {mek.getChassis(), mek.getClanChassisName(), mek.getModel(), mek.getSource(),
                mek.getPublished(), mek.getMissionRoles(), mek.getMul2Id(), mek.getUnitFileUUID(), mek.getRefitFromUUID()}) {
            if (field != null && (field.contains("\n") || field.contains("\r"))) return "";
        }
        var headers = new HashSet<String>();
        for (int location = 0; location < mek.locations(); location++) {
            if (mek.isFrankenMek() && (mek.getFrankenMekLocationSourceDisplayName(location).matches("(?s).*[\\r\\n].*")
                  || mek.getFrankenMekLocationSourceType(location).matches("(?s).*[\\r\\n].*"))) return "";
            headers.add(mek.getLocationName(location) + ":");
        }
        var kept = new StringBuilder();
        int left = headers.size();
        int slots = 0;
        int weapons = 0;
        for (String line : mek.getMtf().lines().toList()) {
            if (left == 0 && slots == 0) break;
            if (headers.contains(line)) {
                kept.append('\n').append(line).append('\n');
                slots = 12;  // MegaMek fills up with "-Empty-"
                left--;
            } else if (slots > 0 && !line.isBlank()) {
                kept.append(line).append('\n');
                slots--;
            } else if (weapons > 0) {
                kept.append(line).append('\n');
                weapons--;
            } else if (TECHNICAL.matcher(line).matches()) {
                kept.append(line).append('\n');
                if (line.toLowerCase(Locale.ROOT).startsWith("weapons:")) {
                    weapons = Integer.parseInt(line.substring(line.indexOf(':') + 1).trim());
                }
            }
        }
        return kept.toString();
    }
}
