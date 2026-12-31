package megamek.client.bot.princess;

import com.fasterxml.jackson.databind.JsonNode;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.Callable;
import java.util.concurrent.Executors;
import java.util.concurrent.ThreadLocalRandom;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicReference;
import java.util.zip.ZipFile;

/** Local review of complete movement orders from a finished, consented Game Log. */
final class GameGraphMoves {
    private static final AtomicReference<AtomicBoolean> CURRENT = new AtomicReference<>();
    private static final int ROLLS = 128;
    private static final String[] FACINGS = {"N", "NE", "SE", "S", "SW", "NW"};
    private static final String[] MODES = {"hold", "walk", "run", "jump"};

    private static final Set<String> OTHER_ROWS = Set.of("GUEST", "CONTACT", "MIXED_GAME", "MIXED",
        "UNITS", "U1", "L1", "W1", "B1", "A1", "RT1", "TARGETS", "O1", "PRICE1", "GROUND",
        "IV6", "IVIN", "IVHOME");
    private static final Set<String> MEK_ROWS = Set.of("UNIT", "GONE", "X6", "CHECK", "SHOULDER", "PENDING",
        "LIMBS", "ROUNDS", "RUNONLY", "BOOST", "WAIT", "ACHIT", "WINDOW", "TAGGED", "LOAD");

    record Move(int round, int turn, String played, String mark, String note, boolean reviewed) {}
    private record Turn(int round, int turn) {}
    private record Unit(int player, String name, boolean supported) {}
    private record Request(Turn turn, int actor, String played, String order, Wire wire) {}
    private record Wire(String head, String board, String body) {}

    static void stop() {
        AtomicBoolean flag = CURRENT.get();
        if (flag != null) flag.set(true);
    }

    static List<Move> review(ZipFile archive, Path program, Path meks) throws IOException, InterruptedException {
        var stop = new AtomicBoolean();
        if (!CURRENT.compareAndSet(null, stop)) return List.of();
        int processors = Math.min(4, Runtime.getRuntime().availableProcessors());
        try (var workers = Executors.newFixedThreadPool(processors, task -> {
            Thread thread = new Thread(task, "game-graph-moves");
            thread.setDaemon(true);
            thread.setPriority(Thread.MIN_PRIORITY);
            return thread;
        })) {
            List<Request> requests = requests(archive);
            var tasks = new ArrayList<Callable<Move>>();
            for (Request request : requests) {
                tasks.add(() -> assess(request, program, meks, stop));
            }
            var finished = workers.invokeAll(tasks);
            List<Move> out = new ArrayList<>();
            for (int i = 0; i < finished.size(); i++) {
                try { out.add(finished.get(i).get()); }
                catch (java.util.concurrent.CancellationException | java.util.concurrent.ExecutionException ignored) {
                    out.add(ungraded(requests.get(i)));
                }
            }
            out.sort(Comparator.comparingInt(Move::round).thenComparingInt(Move::turn));
            return out;
        } finally {
            CURRENT.compareAndSet(stop, null);
        }
    }

    private static Move ungraded(Request request) {
        return new Move(request.turn().round(), request.turn().turn(), request.played(), "", "", false);
    }

    private static Move assess(Request request, Path program, Path meks, AtomicBoolean stop) {
        if (request.order() == null || request.wire() == null || stop.get()) return ungraded(request);
        long deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(60);
        Process child = null;
        try {
            String family = Long.toUnsignedString(ThreadLocalRandom.current().nextLong());
            var launch = new ProcessBuilder(program.toString(), meks.toString(), "--review-move", family + ";" + ROLLS + ";" + request.order())
                .directory(program.getParent().toFile()).redirectError(ProcessBuilder.Redirect.DISCARD);
            launch.environment().keySet().removeIf(k -> k.startsWith("BOT_") || k.startsWith("QUEEN_")
                || k.startsWith("FC_") || k.startsWith("W_"));
            launch.environment().put("BOT_THREADS", "1");
            child = KitCapabilities.configure(launch).start();
            try (var input = child.getOutputStream()) {
                input.write(request.wire().head().getBytes(StandardCharsets.UTF_8));
                input.write(request.wire().board().getBytes(StandardCharsets.UTF_8));
                input.write(request.wire().body().getBytes(StandardCharsets.UTF_8));
            }
            while (!child.waitFor(100, TimeUnit.MILLISECONDS)) {
                if (stop.get() || System.nanoTime() >= deadline) return ungraded(request);
            }
            String[] answer = new String(child.getInputStream().readNBytes(4096), StandardCharsets.UTF_8).strip().split("\t");
            if (answer.length < 3 || !"REVIEW".equals(answer[0])) return ungraded(request);
            String mark = "-".equals(answer[1]) ? "" : answer[1];
            if (mark.isEmpty()) return new Move(request.turn().round(), request.turn().turn(), request.played(), "", "", true);
            if (answer.length != 11 || !List.of("!!", "!", "?!", "?", "??").contains(mark)) return ungraded(request);
            int mode = Integer.parseInt(answer[9]);
            int best = Integer.parseInt(answer[5]);
            String name = unitName(request.wire().body(), best);
            String end = destination(Integer.parseInt(answer[8]), Integer.parseInt(answer[6]), Integer.parseInt(answer[7]), mode);
            String pick = best == request.actor() ? MODES[mode] + end
                : "move " + name + " first and " + MODES[mode] + end;
            String why = switch (mark) {
                case "!!" -> "Queen overlooked this move or ranked it low. She now rates it much higher than her pick.";
                case "!" -> "Queen overlooked this move or ranked it low. She now rates it clearly above her pick.";
                default -> "Queen rates this move lower.";
            };
            String line = why + " Queen would " + pick + ". For the moving side she estimates "
                + percent(answer[4]) + " for her pick and " + percent(answer[3]) + " for the played move.";
            return new Move(request.turn().round(), request.turn().turn(), request.played(), mark, line, true);
        } catch (InterruptedException stopped) {
            Thread.currentThread().interrupt();
            return ungraded(request);
        } catch (IOException | RuntimeException unavailable) {
            return ungraded(request);
        } finally {
            if (child != null && child.isAlive()) child.destroyForcibly();
        }
    }

    private static String percent(String number) {
        double chance = Double.parseDouble(number);
        if (!Double.isFinite(chance) || chance < 0 || chance > 1) throw new IllegalArgumentException("review probability");
        if (chance > 0.995) return "over 99%";
        if (chance < 0.005) return "under 1%";
        return String.format(java.util.Locale.ROOT, "%.1f%%", 100 * chance);
    }

    private static String unitName(String wire, int id) {
        String prefix = "UNIT\t" + id + "\t";
        return wire.lines().filter(line -> line.startsWith(prefix)).map(line -> line.split("\t", 5)[3]).findFirst().orElse("Mek");
    }

    private static String describe(int facing, int x, int y, int mode) {
        return MODES[mode] + destination(facing, x, y, mode);
    }

    private static String destination(int facing, int x, int y, int mode) {
        return (mode == 0 ? " at " : " to ") + GameLogCapture.loc(x, y) + " facing " + FACINGS[facing];
    }

    private static Turn turn(JsonNode row) {
        return new Turn(row.path("round").asInt(), row.path("turn").asInt(-1));
    }

    private static List<Request> requests(ZipFile archive) throws IOException {
        var entry = archive.getEntry("session.json");
        if (entry == null) return List.of();
        JsonNode session;
        try (var input = archive.getInputStream(entry)) { session = GameLogCapture.JSON.readTree(input); }
        Map<Integer, Unit> roster = new HashMap<>();
        for (JsonNode unit : session.path("roster")) {
            String chassis = unit.path("chassis").asText();
            boolean supported = !unit.has("unitType") && !unit.has("unitKind") && !unit.has("targetSheetV1")
                && !unit.has("targetSheetUnavailable")
                && !chassis.startsWith("Custom Mek ");
            roster.put(unit.path("id").asInt(), new Unit(unit.path("player").asInt(),
                (chassis + " " + unit.path("model").asText()).trim(), supported));
        }
        boolean meksOnly = session.path("mixedUnitsVersion").asInt() != 0
            || roster.values().stream().anyMatch(unit -> !unit.supported());
        Map<Integer, Integer> teams = new HashMap<>();
        for (JsonNode player : session.path("players")) {
            int id = player.path("player").asInt();
            int team = player.path("team").asInt();
            teams.put(id, team <= 0 ? -1 - id : team);
        }
        // The estimator only understands two coalitions. Keep the page and leave estimates blank otherwise.
        boolean canScore = new HashSet<>(teams.values()).size() == 2;
        Map<Turn, List<JsonNode>> byTurn = new HashMap<>();
        List<JsonNode> moves = new ArrayList<>();
        GameGraph.readRows(archive, "events.jsonl", row -> {
            for (JsonNode extra : row.path("rosterV1")) {
                roster.putIfAbsent(extra.path("id").asInt(), new Unit(extra.path("player").asInt(),
                      (extra.path("chassis").asText() + " " + extra.path("model").asText()).trim(), false));
            }
            if ("move".equals(row.path("type").asText()) && row.path("phase").asText().equals("MOVEMENT")) {
                moves.add(row);
                byTurn.computeIfAbsent(turn(row), ignored -> new ArrayList<>()).add(row);
            }
        });
        Map<Turn, Wire> wires = new HashMap<>();
        Map<String, String> lastRows = new HashMap<>();
        int width = session.path("board").path("width").asInt();
        int height = session.path("board").path("height").asInt();
        if (width < 1 || height < 1) return List.of();
        // Keep a sparse map. Materialise one board for a revision, shared by all its requests.
        var board = new HashMap<Long, String>();
        var revision = new String[1];
        boolean floating = session.path("options").path("nonDefault").path("floating_crits").asBoolean();
        if (canScore) GameGraph.readRows(archive, "turns.jsonl", row -> {
            for (JsonNode change : row.path("hexes")) {
                String value = change.asText();
                String[] hex = value.substring(value.lastIndexOf('\n') + 1).split("\t", 4);
                int x = Integer.parseInt(hex[1]), y = Integer.parseInt(hex[2]);
                if (x < 0 || x >= width || y < 0 || y >= height) throw new IllegalArgumentException("hex coordinates");
                board.put((long) y * width + x, value);
                revision[0] = null;
            }
            List<String> rows = new ArrayList<>();
            for (JsonNode reference : row.path("rows")) {
                String value = reference.asText();
                if (value.startsWith("=")) {
                    value = lastRows.get(value.substring(1));
                    if (value == null) throw new IllegalArgumentException("unresolved turn row");
                } else {
                    String[] f = value.split("\t", 3);
                    if (f.length >= 2) lastRows.put(f[0] + "\t" + f[1], value);
                }
                rows.add(value);
            }
            Turn turn = turn(row);
            if (!"MOVE".equals(row.path("kind").asText()) || byTurn.getOrDefault(turn, List.of()).size() != 1) return;
            int actor = byTurn.get(turn).getFirst().path("id").asInt();
            Unit unit = roster.get(actor);
            int player = row.path("player").asInt();
            if (unit == null || !unit.supported() || unit.player() != player || !teams.containsKey(player)
                    || row.path("id").asInt(-1) >= 0 && row.path("id").asInt() != actor) return;
            Set<Integer> unsupported = new HashSet<>();
            if (meksOnly) {
                for (String value : rows) {
                    if (!(value.startsWith("UNIT\t") || value.startsWith("GONE\t"))) continue;
                    String[] fields = value.split("\t", -1);
                    int id = Integer.parseInt(fields[1]);
                    Unit shape = roster.get(id);
                    // A formerly substituted stock design can remain a UNIT
                    // after 0.2 removes its GUEST body from the log.
                    if (shape == null || !shape.supported() || fields.length != 28
                            || !LobbyCompatibility.equipmentAdmitted(fields[3], Integer.parseInt(fields[27]))) {
                        unsupported.add(id);
                    }
                }
            }
            String actorRow = "UNIT\t" + actor + "\t";
            if (unsupported.contains(actor) || rows.stream().noneMatch(line -> line.startsWith(actorRow))) return;
            StringBuilder wire = new StringBuilder("BOT2\tMOVE\tqueen\t")
                .append(turn.round()).append('\t').append(actor).append('\t').append(width).append('\t').append(height).append('\n');
            String head = wire.toString();
            wire.setLength(0);
            if (revision[0] == null) {
                var cells = new StringBuilder();
                for (int y = 0; y < height; y++) for (int x = 0; x < width; x++) {
                    String cell = board.get((long) y * width + x);
                    if (cell == null) cells.append("HEX\t").append(x).append('\t').append(y).append("\t0".repeat(8));
                    else cells.append(cell);
                    cells.append('\n');
                    if (cells.length() > SessionExport.MAX_LINE) return;
                }
                revision[0] = cells.toString();
            }
            for (String value : rows) {
                String[] f = value.split("\t", 4);
                if (OTHER_ROWS.contains(f[0])) continue;
                if (MEK_ROWS.contains(f[0]) && f.length >= 2) {
                    int id = Integer.parseInt(f[1]);
                    Unit other = roster.get(id);
                    if (unsupported.contains(id) || other != null && !other.supported()) continue;
                    if ("UNIT".equals(f[0]) || "GONE".equals(f[0])) {
                        if (other == null || !teams.containsKey(other.player()) || f.length != 4) return;
                        value = f[0] + "\t" + f[1]
                            + (teams.get(other.player()).equals(teams.get(player)) ? "\t0\t" : "\t1\t") + f[3];
                    }
                }
                wire.append(value).append('\n');
            }
            if (floating && !rows.contains("OPTIONS\tfloating_crits")) wire.append("OPTIONS\tfloating_crits\n");
            wires.put(turn, new Wire(head, revision[0], wire.append("END\n").toString()));
        });
        List<Request> result = new ArrayList<>();
        for (JsonNode event : moves) {
            int actor = event.path("id").asInt();
            Unit unit = roster.get(actor);
            if (unit == null || !event.has("x") || !event.has("y")) continue;
            int mode = switch (event.path("moveType").asText()) {
                case "MOVE_NONE" -> 0;
                case "MOVE_WALK" -> 1;
                case "MOVE_RUN" -> 2;
                case "MOVE_JUMP" -> 3;
                default -> -1;
            };
            Turn turn = turn(event);
            int x = event.path("x").asInt(), y = event.path("y").asInt(), facing = event.path("facing").asInt(-1);
            if (facing < 0 || facing >= FACINGS.length) continue;
            String played = unit.name() + " " + (mode < 0 ? "moved to " + GameLogCapture.loc(x, y) : describe(facing, x, y, mode));
            String order = unit.supported() ? order(event, mode, actor, x, y, facing) : null;
            if (order != null && meksOnly) order += ";meks";
            result.add(new Request(turn, actor, played, order, wires.get(turn)));
        }
        return result;
    }

    private static String order(JsonNode event, int mode, int actor, int x, int y, int facing) {
        JsonNode path = event.path("path");
        if (mode < 0 || path.isEmpty() || !event.path("done").asBoolean() || event.path("prone").asBoolean()
                || event.path("proneBefore").asBoolean() || event.path("hullDown").asBoolean() || event.path("masc").asBoolean()
                || event.path("supercharger").asBoolean()) return null;
        int mp = event.path("mp").asInt(-1), hexes = event.path("hexes").asInt(-1);
        if (mp < 0 || hexes < 0) return null;
        List<String> steps = new ArrayList<>();
        JsonNode previous = path.get(0);
        for (int i = 1; i < path.size(); i++) {
            JsonNode current = path.get(i);
            if (current.get(0).asInt() != previous.get(0).asInt() || current.get(1).asInt() != previous.get(1).asInt()) {
                steps.add(current.get(0).asInt() + ":" + current.get(1).asInt() + ":" + current.get(2).asInt());
            }
            previous = current;
        }
        return actor + ";" + x + ";" + y + ";" + facing + ";" + mode + ";" + mp + ";" + hexes + ";" + String.join(",", steps);
    }
}
