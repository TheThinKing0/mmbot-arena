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
 * game ({@link BotWire#snapshot}), and the same once at the end of each round. A snapshot is an observation, never a server replay.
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
    private String base = "";
    private long question;
    private final Map<Integer, Position> positions = new HashMap<>();
    private record Position(int x, int y, int facing, int elevation, int mp, int distance, boolean prone,
          boolean done, int transport, boolean deployed, boolean alive, int owner, int team) {}

    // A full BotWire scan per slot scales quadratically. Keep a phase base and the intervening changes.
    // A question without a complete wire lives in events, so legacy readers never replay an incomplete request.
    private static boolean incremental(Game game) {
        return game.getEntitiesVector().size() + game.getOutOfGameEntitiesVector().size() > 32
              || (long) game.getBoard().getWidth() * game.getBoard().getHeight() > 4096;
    }

    private void changes(Game game, ObjectNode row) {
        for (var e : game.getEntitiesVector()) {
            if (e instanceof megamek.common.units.EjectedCrew || e.isHidden()) continue;
            var at = e.getPosition();
            var pos = new Position(at == null ? -1 : at.getX(), at == null ? -1 : at.getY(), e.getFacing(),
                  at == null ? 0 : e.getElevation(), e.mpUsed, e.delta_distance, e.isProne(), e.isDone(),
                  e.getTransportId(), e.isDeployed(), GameLogCapture.alive(e), e.getOwnerId(),
                  e.getOwner() == null ? Player.TEAM_NONE : e.getOwner().getTeam());
            if (pos.equals(positions.put(e.getId(), pos))) continue;
            var state = row.withArray("positionsV1").addObject().put("id", e.getId())
                .put("player", pos.owner()).put("team", pos.team()).put("deployed", pos.deployed())
                .put("alive", pos.alive()).put("carrier", pos.transport()).put("done", pos.done())
                .put("mp", pos.mp()).put("distance", pos.distance()).put("prone", pos.prone());
            if (pos.deployed() && at != null) state.put("x", pos.x()).put("y", pos.y())
                .put("elevation", pos.elevation()).put("facing", pos.facing());
        }
    }

    void clear() {
        rows.clear();
        hexes.clear();
        entered.clear();
        positions.clear();
        question = 0;
        base = last = "";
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

    ObjectNode turn(Game game, ObjectNode row) {
        return turn(game, row, Player.PLAYER_NONE);
    }

    ObjectNode turn(Game game, ObjectNode row, int viewer) {
        boolean blind = BlindFire.privatePhase(game);
        if (blind && viewer == Player.PLAYER_NONE) return null;
        var turn = blind ? game.getTurnForPlayer(viewer) : game.getTurn();
        var phase = game.getPhase();
        if (turn == null || turn.playerId() == Player.PLAYER_NONE || !phase.usesTurns()) return null;
        String kind = phase.isMovement() ? "MOVE" : phase.isFiring() ? "FIRE" : phase.isPhysical() ? "PHYS" : null;
        String boundary = game.getCurrentRound() + "/" + phase;
        int slot = blind ? BlindFire.remaining(game, viewer) : game.getTurnIndex();
        String key = boundary + "/" + slot + "/" + turn.playerId() + "/" + (turn instanceof SpecificEntityTurn one ? one.getEntityNum() : -1);
        if (key.equals(last)) return null;
        boolean first = !boundary.equals(base);
        last = key;
        base = boundary;
        if (first) {
            positions.clear();
            if (phase.isMovement()) entered.clear();
        }
        row.put("player", turn.playerId()).put("id", turn instanceof SpecificEntityTurn one ? one.getEntityNum() : -1)
            .put("questionV1", ++question);
        var eligible = row.putArray("eligibleV1");
        Entity unit = null;
        for (var e : game.getEntitiesVector()) {
            if (e.getOwnerId() != turn.playerId() || e.isHidden() || !turn.isValid(e.getOwnerId(), e, game)) continue;
            eligible.add(e.getId());
            if (unit == null || e.getId() < unit.getId()) unit = e;
        }
        if (kind != null) row.put("kind", kind);
        if (unit != null && !(unit instanceof Mek) && row.path("id").asInt() < 0)
            row.put("id", unit.getId()).put("anchorOnlyV1", true);
        if (blind) {
            // A reconnect may have installed enemy actions, twists, modes and feeds in the live Game.
            // Never build a bot request from that object, even for a deferred write.
            return row.put("type", "question").put("simultaneous_firing", 1)
                .put("remainingV1", slot).put("gapV1", "private");
        }
        boolean compact = incremental(game);
        if (compact) changes(game, row);
        if (unit == null || kind == null || compact && !first)
            return row.put("type", "question").put("gapV1", unit == null ? "actor" : kind == null ? "phase" : "delta");
        try {
            return write(game, row, kind, unit);
        } catch (IllegalArgumentException | LeagueSeat.Refusal unsupported) {
            return row.put("type", "question").put("gapV1", "wire");
        }
    }

    /** The state at the end of a round, with what each unit did in it. */
    ObjectNode end(Game game, ObjectNode row) {
        var unit = game.getEntitiesVector().stream().filter(e -> e.isDeployed() && e.getPosition() != null)
            .min(Comparator.comparingInt(Entity::getId)).orElse(null);
        if (unit == null) return row.put("type", "question").put("kind", "END").put("gapV1", "empty");
        // A legacy request reader can only infer an unspecified END actor from a UNIT line.
        row.put("player", unit.getOwnerId()).put("id", unit instanceof Mek ? -1 : unit.getId());
        try {
            return write(game, row, "END", unit);
        } catch (IllegalArgumentException | LeagueSeat.Refusal unsupported) {
            return row.put("type", "question").put("kind", "END").put("gapV1", "wire");
        }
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
            for (int i = 0; i < game.getTurnIndex() && i < game.getTurnsList().size(); i++) {
                used[enemies(game, game.getTurnsList().get(i).playerId(), unit.getOwnerId()) ? 1 : 0]++;
            }
            text.append("USED\t").append(used[0]).append('\t').append(used[1]).append('\n');
            if (kind.equals("FIRE")) {
                // A cannon or spotter can carry a solution that was never public.
                if (!GameLogEvents.hasArtillery(game)) text.append(BotWire.declRows(game, unit));
            } else {
                for (Entity e : game.getEntitiesVector()) {
                    if (e instanceof Mek && !e.isDestroyed() && !e.isDoomed() && !e.getCrew().isDead() && e.isDeployed() && e.getPosition() != null) {
                        text.append("PHYSICAL\t").append(e.getId()).append('\t').append(Math.floorMod(e.getSecondaryFacing() - e.getFacing() + 3, 6) - 3);
                        for (boolean yes : new boolean[] {e.getAlreadyTwisted(), Wire6.limbBarred(e, Mek.LOC_LEFT_ARM), Wire6.limbBarred(e, Mek.LOC_RIGHT_ARM),
                              e.isSpotting(), e.getArmsFlipped(), Wire6.limbBarred(e, Mek.LOC_LEFT_LEG), Wire6.limbBarred(e, Mek.LOC_RIGHT_LEG)}) {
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
            if (hex.isEmpty() && (line.startsWith("WEATHER\t") || line.startsWith("GRAVITY\t")
                  || line.startsWith("LIMIT\t") || line.startsWith("OPTIONS\t"))) {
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
            // The turn actor can be remote. Actual feeds belong only to a local seat's snapshot.
            if (line.startsWith("OWNBIN\t")) continue;
            if (line.startsWith("FOCUS\t")) {
                continue;  // a bot's plan, not the game's state
            }
            String[] f = line.split("\t", 3);
            if (f[0].equals("C3V1") || f[0].equals("C3E1")) {
                // Same audience convention as UNIT. Recover allegiance from the recorded roster.
                f[2] = "?" + f[2].substring(f[2].indexOf('\t'));
                line = String.join("\t", f);
            }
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
