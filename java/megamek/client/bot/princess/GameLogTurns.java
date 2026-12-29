package megamek.client.bot.princess;

import com.fasterxml.jackson.databind.node.ArrayNode;
import com.fasterxml.jackson.databind.node.ObjectNode;
import java.util.Collections;
import java.util.Comparator;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import megamek.common.Player;
import megamek.common.board.Coords;
import megamek.common.game.Game;
import megamek.common.turns.SpecificEntityTurn;
import megamek.common.units.Entity;
import megamek.common.units.EntityMovementType;
import megamek.common.units.Mek;

/**
 * turns.jsonl of the Game Log: at the start of every movement, firing and physical turn, a person's too, what our bots' request says of the
 * game ({@link BotWire#snapshot}), and the same once at the end of each round. With it a game can be set up again exactly.
 *
 * <p>A row has type, round, phase, turn, player (whose turn), kind (MOVE, FIRE, PHYS, END), id (the unit the turn belongs to, or -1: any of
 * the player's), rows and hexes. rows are the request's, without its first and last line;
 * the third field of UNIT and GONE, 1 for an enemy of that player, is "?" here, and a row that has not changed since it was last written
 * is "=" and its first two fields. hexes are the lines of each hex that has changed;
 * before the first row every hex is level 0 and clear. Not in it: the bots' seed, session number and list of weapons. A game with a unit
 * our bots do not know has no rows.</p>
 */
final class GameLogTurns {
    private static final Set<String> REPEATED = Set.of("UNIT", "GONE", "CHECK", "SHOULDER", "PHYSICAL", "BOOST");

    private final Map<String, String> rows = new HashMap<>();
    private final Map<String, String> hexes = new HashMap<>();
    /** How a unit came to its hex in this round: went backward (1), direction (6: none). For a move that goes on after a fall. */
    private final Map<Integer, int[]> entered = new HashMap<>();
    private String last = "";

    void clear() {
        rows.clear();
        hexes.clear();
        entered.clear();
        last = "";
    }

    void moved(int id, int[][] path, Coords now) {
        if (path.length == 0 || now == null) {
            return;
        }
        var from = new Coords(path[0][0], path[0][1]);
        int facing = path[0][2];
        for (int i = 1; i <= path.length; i++) {  // MegaMek's path may end one hex short of a fall
            var to = i < path.length ? new Coords(path[i][0], path[i][1]) : now;
            facing = i < path.length ? path[i][2] : facing;
            if (!to.equals(from)) {
                int way = from.direction(to);
                if (to.equals(now)) {
                    entered.put(id, new int[] {Math.floorMod(way - facing, 6) == 3 ? 1 : 0, way});
                    return;
                }
            }
            from = to;
        }
    }

    /** The row of the turn that begins, or null if there is none to write. */
    ObjectNode turn(Game game, ObjectNode row) {
        var turn = game.getTurn();
        var phase = game.getPhase();
        String kind = phase.isMovement() ? "MOVE" : phase.isFiring() ? "FIRE" : phase.isPhysical() ? "PHYS" : null;
        if (turn == null || kind == null || turn.playerId() == Player.PLAYER_NONE) {
            return null;
        }
        var unit = game.getEntitiesVector().stream().filter(e -> e.getOwnerId() == turn.playerId() && turn.isValid(e.getOwnerId(), e, game))
            .min(Comparator.comparingInt(Entity::getId)).orElse(null);
        String key = game.getCurrentRound() + "/" + phase + "/" + game.getTurnIndex();
        // An accepted out-of-order shot removes a slot without advancing the index.
        if (BlindFire.active(game)) key += "/" + game.getTurnsList().size();
        if (unit == null || key.equals(last)) {
            return null;
        }
        if (kind.equals("MOVE") && game.getTurnIndex() == 0) {
            entered.clear();
        }
        ObjectNode made = write(game, row, kind, unit).put("player", turn.playerId())
            .put("id", turn instanceof SpecificEntityTurn one ? one.getEntityNum() : -1);
        last = key;
        return made;
    }

    /** The state at the end of a round, with what each unit did in it. */
    ObjectNode end(Game game, ObjectNode row) {
        var unit = game.getEntitiesVector().stream().filter(e -> e.isDeployed() && e.getPosition() != null)
            .min(Comparator.comparingInt(Entity::getId)).orElse(null);
        return unit == null ? null : write(game, row, "END", unit).put("player", unit.getOwnerId()).put("id", -1);
    }

    private ObjectNode write(Game game, ObjectNode out, String kind, Entity unit) {
        String wire = kind.equals("END") ? "PHYS" : kind;
        var text = BotWire.snapshot(game, unit, wire, BotWire.POLICIES.iterator().next(), false, true);
        if (kind.equals("MOVE")) {
            var turns = game.getTurnsList();
            if (turns.size() > game.getTurnIndex() + 1) {
                text.append("SLOTS");
                for (int i = game.getTurnIndex() + 1; i < turns.size(); i++) {
                    text.append(enemies(game, turns.get(i).playerId(), unit.getOwnerId()) ? "\t1" : "\t0");
                }
                text.append('\n');
            }
            text.append(R1Movement.context(game, unit, unit.getOwner()));
            if (unit.isProne() && unit.mpUsed > 0) {
                int[] way = entered.getOrDefault(unit.getId(), new int[] {0, 6});
                text.append("WINDOW\t").append(unit.getId()).append('\t').append(List.of(EntityMovementType.MOVE_RUN, EntityMovementType.MOVE_SPRINT).contains(unit.moved) ? 2 : 1).append('\t').append(unit.delta_distance)
                    .append('\t').append(unit.mpUsed).append('\t').append(way[0]).append('\t').append(way[1]).append('\n');
            }
        } else {
            int[] used = new int[2];
            boolean blind = kind.equals("FIRE") && BlindFire.active(game);
            // The live declaration bundle can include cannon solutions and spotter hexes.
            String declared = kind.equals("FIRE") && !GameLogEvents.hasArtillery(game) ? BotWire.declRows(game, unit) : "";
            if (blind) {
                out.put("simultaneous_firing", 1);
                used[0] = (int) declared.lines().filter(s -> s.startsWith("DECL\t")).count();
            }
            for (int i = 0; !blind && i < game.getTurnIndex() && i < game.getTurnsList().size(); i++) {
                used[enemies(game, game.getTurnsList().get(i).playerId(), unit.getOwnerId()) ? 1 : 0]++;
            }
            text.append("USED\t").append(used[0]).append('\t').append(used[1]).append('\n');
            if (kind.equals("FIRE")) {
                text.append(declared);
            } else {
                for (Entity e : game.getEntitiesVector()) {
                    if (e instanceof Mek && !e.isDestroyed() && !e.isDoomed() && !e.getCrew().isDead() && e.isDeployed() && e.getPosition() != null) {
                        text.append("PHYSICAL\t").append(e.getId()).append('\t').append(Math.floorMod(e.getSecondaryFacing() - e.getFacing() + 3, 6) - 3);
                        for (boolean yes : new boolean[] {e.getAlreadyTwisted(), e.weaponFiredFrom(Mek.LOC_LEFT_ARM), e.weaponFiredFrom(Mek.LOC_RIGHT_ARM),
                              e.isSpotting(), e.getArmsFlipped(), e.weaponFiredFrom(Mek.LOC_LEFT_LEG), e.weaponFiredFrom(Mek.LOC_RIGHT_LEG)}) {
                            text.append(yes ? "\t1" : "\t0");
                        }
                        text.append('\n');
                    }
                }
            }
        }
        Map<Integer, String> custom = GameLogDesigns.labels(game);
        List<String> lines = LeaguePhysical.withMovementOrders(game, text.append("END\n").toString()).lines().toList();
        out.put("kind", kind);
        ArrayNode changedHexes = GameLogCapture.JSON.createArrayNode();
        ArrayNode said = out.putArray("rows");
        // Hexes stand first, each with the lines that belong to it before its HEX line.
        int at = 1;
        int lastHex = 0;
        for (int i = 0; i < lines.size(); i++) {
            lastHex = lines.get(i).startsWith("HEX\t") ? i : lastHex;
        }
        var hex = new StringBuilder();
        for (; at <= lastHex; at++) {
            String line = lines.get(at);
            if (hex.isEmpty() && (line.startsWith("WEATHER\t") || line.startsWith("GRAVITY\t"))) {
                said.add(line);
                continue;
            }
            hex.append(hex.isEmpty() ? "" : "\n").append(line);
            if (line.startsWith("HEX\t")) {
                String[] f = line.split("\t", 4);
                String place = f[1] + "\t" + f[2];
                String now = hex.toString();
                if (!now.equals(hexes.getOrDefault(place, "HEX\t" + place + "\t0".repeat(8)))) {
                    changedHexes.add(now);
                }
                hexes.put(place, now);
                hex.setLength(0);
            }
        }
        for (; at < lines.size() - 1; at++) {
            String line = lines.get(at);
            if (line.startsWith("GUEST\t")) continue;  // raw stand-in file, including names and free text
            if (line.startsWith("U1\t")) line = GameLogDesigns.publicSheet(line);
            if (line.startsWith("FOCUS\t")) {
                continue;  // a bot's plan, not the game's state
            }
            String[] f = line.split("\t", 3);
            if (f[0].equals("UNIT") || f[0].equals("GONE")) {
                String[] rest = f[2].split("\t", 3);  // enemy or not, name, the rest
                f[2] = "?\t" + custom.getOrDefault(Integer.parseInt(f[1]), rest[1]) + "\t" + rest[2];
                line = String.join("\t", f);
            }
            if (REPEATED.contains(f[0]) && f.length == 3) {
                String key = f[0] + "\t" + f[1];
                said.add(line.equals(rows.put(key, line)) ? "=" + key : line);
            } else {
                said.add(line);
            }
        }
        if (!changedHexes.isEmpty()) {
            out.set("hexes", changedHexes);
        }
        return out;
    }

    private static boolean enemies(Game game, int one, int other) {
        Player a = game.getPlayer(one);
        Player b = game.getPlayer(other);
        return a != null && b != null && a.isEnemyOf(b);
    }
}
