package megamek.client.bot.princess;

import java.awt.Desktop;
import java.awt.FlowLayout;
import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.time.LocalDateTime;
import java.time.format.DateTimeFormatter;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.TreeMap;
import java.util.UUID;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.TimeUnit;
import java.util.zip.ZipFile;

import javax.swing.JButton;
import javax.swing.JCheckBox;
import javax.swing.JPanel;

import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.node.ObjectNode;

import megamek.common.Player;
import megamek.common.game.Game;
import megamek.common.options.OptionsConstants;
import megamek.common.units.Mek;
import megamek.common.units.Entity;

/**
 * A page that shows who was ahead after each round of a game the player records. Off unless the player turns it on.
 *
 * The accepted end-of-round frames supply local SCORE requests. The fitted estimate is shared by Queen and Council.
 * A private build can ask while the game is open. The normal build asks after the Game Log exports the recording. The page is one HTML file with a drawing and no
 * script, written to the folder "graphs" inside the kit's own folder; with "during the game" on it is written again after
 * every round and reloads by itself. Nothing is sent anywhere, and the program that is asked is a process of its own, not
 * the one a bot plays with.
 */
final class GameGraph {
    // Every word a player sees.
    static final String BOX_AFTER = "Make a graph of each recorded game";
    static final String TIP_AFTER = "<html>Applies to your next recording. Saves a local graph when the recording ends.</html>";
    static final String BOX_LIVE = "Update it during the game";
    static final String TIP_LIVE = "<html>Writes the page again after every round. It shows how the bots' position score sees the game so far:"
        + "<br>help that a player at a table would not have.</html>";
    static final String BUTTON = "Show graph";
    static final String TIP_BUTTON = "Opens the graph of this game, or of the last one, in your browser.";
    static final String TITLE = "Who was ahead?";
    static final String HEADING = "Who was ahead, round by round";
    static final String AXIS = "Your estimated chance to win at the end of each round";
    static final String RUNNING = "The game is still being played. This page is written again after every round.";
    static final String WON = "You won.";
    static final String LOST = "The other side won.";
    static final String OPEN = "The recording ended before a result was available.";
    static final String DRAW = "The game ended in a draw.";
    static final String EXPLAIN = "Queen and Council share this fitted position estimate. It uses supported Meks, their condition, "
        + "and the board including supported buildings. It leaves out other unit types, pending artillery, mines, and future orders. "
        + "Simultaneous fire is reflected in the position after its damage resolves.";
    static final String NO_SCORE = "no estimate";
    static final String ROUND = "Round", CHANCE = "Queen and Council", EVENTS = "What happened";
    static final String MARKS = "A circle marks a hit to the head and a triangle marks a fall. "
        + "Filled marks are yours, open ones the other side's.";
    static final String HEAD = "hit in the head", FELL = "fell", YOURS = "yours", THEIRS = "theirs";
    static final String FOOT = "Made on this computer by MMBot Arena 0.4.";
    record Choice(boolean afterGame, boolean live, boolean moves) {
        Choice(boolean afterGame, boolean live) { this(afterGame, live, false); }
    }
    private record Point(int round, Double chance) {}
    private record Mark(int round, String kind, boolean mine, String name) {}
    record Seen(boolean mine, int head, boolean prone, String name) {}
    record Frame(int round, boolean movement, boolean end, int seat, int team, Map<Integer, Seen> units, String wire) {}

    private static volatile Path lastPage;
    private static final boolean PRIVATE_BUILD = false;

    private static boolean privateLive() {
        return PRIVATE_BUILD && KitCapabilities.enabled("megamek.gamegraph.privateLive");
    }
    private static boolean privateMoves() {
        return PRIVATE_BUILD && KitCapabilities.enabled("megamek.gamegraph.privateMarks");
    }

    private final ExecutorService asks = Executors.newSingleThreadExecutor(r -> {
        Thread t = new Thread(r, "game-graph");
        t.setDaemon(true);
        return t;
    });
    private final Map<Integer, Point> points = new TreeMap<>();
    private final Map<Integer, String> pending = new TreeMap<>();
    private final java.util.Set<Integer> scoring = new java.util.HashSet<>();
    private final List<Mark> marks = new ArrayList<>();
    private Map<Integer, Seen> before = new HashMap<>();
    private final String stamp = LocalDateTime.now().format(DateTimeFormatter.ofPattern("yyyy-MM-dd-HHmmss"))
        + "-" + UUID.randomUUID();
    private Choice choice;
    private int seen;
    private String result = OPEN;
    private boolean completed;
    private List<GameGraphMoves.Move> reviewed;
    private boolean reviewingMoves;
    private boolean discarded;
    private int seatId = Player.PLAYER_NONE, seatTeam = Player.TEAM_NONE;
    private Path program, meks;

    /** Where the pages and the two switches are kept: "graphs" in the kit's own folder, the one that holds the bot programs' folder. Null outside a
     *  kit. A check gives another folder with megamek.gamegraph.dir, so that it leaves the kit as it found it. */
    static Path folder() {
        String other = System.getProperty("megamek.gamegraph.dir", "").trim();
        if (!other.isEmpty()) return Path.of(other).toAbsolutePath().normalize();
        String bots = System.getProperty("megamek.bots.dir", "").trim();
        if (bots.isEmpty()) return null;
        Path kit = Path.of(bots).toAbsolutePath().normalize().getParent();
        return kit == null ? null : kit.resolve("graphs");
    }

    static Choice load() {
        try {
            Path file = folder().resolve("settings.json");
            JsonNode node = GameLogCapture.JSON.readTree(Files.readString(file, StandardCharsets.UTF_8));
            boolean after = node.path("afterGame").asBoolean(false);
            return new Choice(after, after && privateLive() && node.path("live").asBoolean(false),
                after && privateMoves() && node.path("moves").asBoolean(false));
        } catch (IOException | RuntimeException none) {
            return new Choice(false, false);
        }
    }

    static void save(Choice c) throws IOException {
        Path dir = folder();
        Files.createDirectories(dir);
        put(dir.resolve("settings.json"), GameLogCapture.JSON.createObjectNode().put("afterGame", c.afterGame()).put("live", c.live()).put("moves", c.moves()).toPrettyString());
    }

    private static void put(Path file, String text) throws IOException {
        Path part = file.resolveSibling(file.getFileName() + ".part");
        Files.writeString(part, text, StandardCharsets.UTF_8);
        Files.move(part, file, StandardCopyOption.REPLACE_EXISTING);
    }

    /** The two switches and the button, for the Game Log window. */
    static JPanel controls() {
        JPanel row = new JPanel(new FlowLayout(FlowLayout.LEFT, 6, 0));
        JCheckBox after = new JCheckBox(BOX_AFTER), live = new JCheckBox(BOX_LIVE);
        JCheckBox moves = new JCheckBox("Review moves after the game");
        JButton stopReview = new JButton("Stop move review");
        JButton show = new JButton(BUTTON);
        after.setName("gamegraph.after"); live.setName("gamegraph.live"); show.setName("gamegraph.show");
        after.setToolTipText(TIP_AFTER); live.setToolTipText(TIP_LIVE); show.setToolTipText(TIP_BUTTON);
        Choice now = folder() == null ? new Choice(false, false) : load();
        after.setSelected(now.afterGame()); live.setSelected(now.live()); live.setEnabled(now.afterGame() && privateLive());
        after.setEnabled(folder() != null);
        moves.setName("gamegraph.moves");
        moves.setSelected(now.moves());
        moves.setEnabled(now.afterGame() && privateMoves());
        stopReview.addActionListener(e -> GameGraphMoves.stop());
        Runnable keep = () -> {
            live.setEnabled(after.isSelected() && privateLive());
            moves.setEnabled(after.isSelected() && privateMoves());
            if (!after.isSelected()) {
                live.setSelected(false);
                moves.setSelected(false);
            }
            try {
                save(new Choice(after.isSelected(), live.isSelected(), moves.isSelected()));
            } catch (IOException | RuntimeException failed) {
                after.setSelected(false); live.setSelected(false); live.setEnabled(false);
                moves.setSelected(false); moves.setEnabled(false);
            }
        };
        after.addActionListener(e -> keep.run());
        live.addActionListener(e -> keep.run());
        moves.addActionListener(e -> keep.run());
        show.addActionListener(e -> {
            Path page = lastPage != null ? lastPage : newest();
            try {
                if (page != null && Files.isRegularFile(page)) Desktop.getDesktop().browse(page.toUri());
            } catch (IOException | RuntimeException unavailable) {
                show.setToolTipText(page.toString());
            }
        });
        row.add(after);
        if (privateLive()) row.add(live);
        if (privateMoves()) {
            row.add(moves);
            row.add(stopReview);
        }
        row.add(show);
        return row;
    }

    private static Path newest() {
        Path dir = folder();
        if (dir == null || !Files.isDirectory(dir)) return null;
        try (var files = Files.list(dir)) {
            return files.filter(p -> p.getFileName().toString().matches("graph-.*\\.html")).max(Path::compareTo).orElse(null);
        } catch (IOException none) {
            return null;
        }
    }

    synchronized void start() {
        choice = load();
    }

    /** Prepare a projection at the same instant as the Game Log frame. */
    synchronized Frame prepare(Game game, Player seat, ObjectNode rec) {
        if (choice == null || !choice.afterGame() || discarded || asks.isShutdown()
                || seat.isObserver() || seat.isGameMaster()) return null;
        try {
            if (!publicPosition(game)) return null;
            Map<Integer, Seen> units = new HashMap<>();
            var labels = GameLogDesigns.labels(game);
            Entity anchor = null;
            boolean enemyMek = false;
            for (JsonNode view : rec.path("views")) {
                int id = view.path("id").asInt();
                Entity unit = game.getEntity(id);
                if (!(unit instanceof Mek)) continue;
                boolean mine = view.path("you").asBoolean();
                units.put(id, new Seen(mine, view.path("armorLocs").path(0).asInt()
                    + view.path("internalLocs").path(0).asInt(), view.path("prone").asBoolean(),
                    labels.getOrDefault(id, (unit.getChassis() + " " + unit.getModel()).trim())));
                if (mine && MixedUnits.commanded(unit) && (anchor == null || id < anchor.getId())) anchor = unit;
                if (!mine && MixedUnits.commanded(unit)) enemyMek = true;
            }
            String phase = rec.path("phase").asText();
            int round = rec.path("round").asInt();
            boolean end = "END_REPORT".equals(phase) && round > 0;
            String wire = null;
            if (end && anchor != null && enemyMek
                    && game.getEntitiesVector().stream().filter(GameLogCapture::alive)
                          .map(GameLogCapture::side).distinct().count() == 2 && !pending.containsKey(round) && !points.containsKey(round) && !scoring.contains(round)) {
                try {
                    wire = BotWire.snapshot(game, anchor, "SCORE", "queen").append("END\n").toString();
                } catch (RuntimeException | LinkageError | LeagueSeat.Refusal unsupported) {
                    // That round has no estimate.
                }
            }
            return new Frame(round, "MOVEMENT".equals(phase), end, seat.getId(), seat.getTeam(), units, wire);
        } catch (RuntimeException | LinkageError | LeagueSeat.Refusal unsupported) {
            return null;
        }
    }

    /** Keep only projections of frames the Game Log accepted. */
    synchronized void accept(Frame frame) {
        if (frame == null || discarded || asks.isShutdown()) return;
        int round = frame.round();
        seatId = frame.seat();
        seatTeam = frame.team();
        seen = Math.max(seen, round);
        frame.units().forEach((id, status) -> {
            Seen was = before.get(id);
            if (was != null && status.head() < was.head())
                marks.add(new Mark(round, HEAD, status.mine(), status.name()));
            if (was != null && status.prone() && !was.prone() && !frame.movement())
                marks.add(new Mark(round, FELL, status.mine(), status.name()));
        });
        before = frame.units();
        if (!frame.end() || pending.containsKey(round) || points.containsKey(round) || scoring.contains(round)) return;
        pending.put(round, frame.wire());
        if (choice.live()) asks.execute(() -> {
            score(round);
            write(false);
        });
    }

    private static boolean publicPosition(Game game) {
        var options = game.getOptions();
        // Hidden Units is enabled by default in Core. Only score the public
        // roster accepted by the Game Log, with no hidden units in the snapshot.
        return !options.booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND)
            && game.getEntitiesVector().stream().noneMatch(Entity::isHidden)
            && game.getOutOfGameEntitiesVector().stream().noneMatch(Entity::isHidden);
    }

    private void score(int round) {
        String wire;
        synchronized (this) {
            if (discarded || !pending.containsKey(round)) return;
            wire = pending.remove(round);
            scoring.add(round);
        }
        Double chance = null;
        if (wire != null) {
            try {
                chance = 1 / (1 + Math.exp(-ask(wire)));
            } catch (IOException | InterruptedException | RuntimeException | LeagueSeat.Refusal unavailable) {
                // The page says "no estimate" for this round.
            }
        }
        synchronized (this) {
            scoring.remove(round);
            if (!discarded) points.put(round, new Point(round, chance));
        }
    }

    /** The saved Game Log supplies the set of recorded rounds and the result. */
    synchronized void finish(Path log) {
        if (choice == null || !choice.afterGame() || discarded || seen == 0) return;
        asks.execute(() -> {
            try (var archive = new ZipFile(log.toFile())) {
                readResult(archive);
                List<Integer> rounds;
                synchronized (this) { rounds = new ArrayList<>(pending.keySet()); }
                rounds.forEach(this::score);
                reviewingMoves = completed && choice.moves();
                write(true);
                if (reviewingMoves) {
                    try {
                        loadProgram();
                        reviewed = GameGraphMoves.review(archive, program, meks);
                    } catch (IOException | RuntimeException | LeagueSeat.Refusal unavailable) {
                        reviewed = List.of();
                    } catch (InterruptedException stopped) {
                        Thread.currentThread().interrupt();
                        reviewed = List.of();
                    } finally {
                        reviewingMoves = false;
                        write(true);
                    }
                }
            } catch (IOException | RuntimeException unavailable) {
                // The Game Log is still available if its graph could not be made.
            }
        });
        asks.shutdown();
    }

    synchronized void discard() {
        discarded = true;
        pending.clear();
        if (asks.isShutdown()) return;
        asks.execute(() -> {
            try {
                Path dir = folder();
                if (dir != null) {
                    Path page = dir.resolve("graph-" + stamp + ".html");
                    Files.deleteIfExists(page);
                    if (page.equals(lastPage)) lastPage = null;
                }
            } catch (IOException | RuntimeException kept) {
                // The Game Log handles its own files.
            }
        });
        asks.shutdown();
    }

    private void readResult(ZipFile archive) throws IOException {
        readRows(archive, "frames.jsonl", row -> {
            int round = row.path("round").asInt();
            seen = Math.max(seen, round);
            // The player can become an observer before a final projection is available.
            if (round > 0 && "END_REPORT".equals(row.path("phase").asText()))
                points.putIfAbsent(round, new Point(round, null));
        });
        readRows(archive, "events.jsonl", row -> {
            if (!"end".equals(row.path("type").asText()) || !row.path("finished").asBoolean()) return;
            completed = true;
            if (row.has("winningTeam")) result = row.path("winningTeam").asInt() == seatTeam ? WON : LOST;
            else if (row.has("winningPlayer")) result = row.path("winningPlayer").asInt() == seatId ? WON : LOST;
            else result = DRAW;
        });
    }

    static void readRows(ZipFile archive, String name, java.util.function.Consumer<JsonNode> accept) throws IOException {
        var entry = archive.getEntry(name);
        if (entry == null) return;
        try (var reader = new BufferedReader(new InputStreamReader(archive.getInputStream(entry), StandardCharsets.UTF_8))) {
            for (String line; (line = reader.readLine()) != null; )
                if (!line.isBlank()) accept.accept(GameLogCapture.JSON.readTree(line));
        }
    }

    private void loadProgram() throws IOException {
        if (program == null) {
            Path bots = Path.of(System.getProperty("megamek.bots.dir", "")).toAbsolutePath().normalize();
            Path exe = (Files.isRegularFile(bots.resolve("queen.exe")) ? bots.resolve("queen.exe") : bots.resolve("queen")).toRealPath();
            LeagueSeat.verifyExecutable("queen", exe);
            String data = System.getProperty("megamek.data.dir", "").trim();
            meks = (data.isEmpty() ? megamek.common.Configuration.unitsDir().toPath() : Path.of(data).resolve("mekfiles")).resolve("meks").toRealPath();
            program = exe;
        }
    }

    /** The fitted log odds from one local SCORE request. */
    private double ask(String wire) throws IOException, InterruptedException {
        loadProgram();
        Process child = KitCapabilities.configure(new ProcessBuilder(program.toString(), meks.toString())).directory(program.getParent().toFile())
            .redirectError(ProcessBuilder.Redirect.DISCARD).start();
        try {
            try (var out = child.getOutputStream()) {
                out.write(wire.getBytes(StandardCharsets.UTF_8));
            }
            if (!child.waitFor(5, TimeUnit.SECONDS)) throw new IOException("no answer");
            byte[] answer = child.getInputStream().readNBytes(8192);
            String[] f = new String(answer, StandardCharsets.UTF_8).strip().split("\t");
            if (f.length != 2 || !f[0].equals("SCORE")) throw new IOException("unexpected answer");
            double odds = Double.parseDouble(f[1]);
            if (!Double.isFinite(odds)) throw new IOException("invalid estimate");
            return odds;
        } finally {
            child.destroyForcibly();
        }
    }

    private synchronized void write(boolean finished) {
        if (discarded) return;
        Path dir = folder();
        if (dir == null) return;
        try {
            Files.createDirectories(dir);
            Path page = dir.resolve("graph-" + stamp + ".html");
            put(page, page(finished));
            lastPage = page;
        } catch (IOException | RuntimeException failed) {
            // The game goes on without the page.
        }
    }

    private static String esc(String s) {
        return s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;").replace("\"", "&quot;");
    }

    private static String percent(Double chance) {
        return chance == null ? NO_SCORE : Math.round(100 * chance) + "%";
    }

    private synchronized String page(boolean finished) {
        int rounds = Math.max(1, seen);
        double left = 52, right = 16, top = 40, bottom = 36, width = 900, height = 360;
        double step = (width - left - right) / rounds;
        var b = new StringBuilder(16384);
        b.append("<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
        if (!finished || reviewingMoves) b.append("<meta http-equiv=\"refresh\" content=\"20\">\n");
        b.append("<title>").append(TITLE).append("</title>\n<style>\n")
         .append(":root { color-scheme: light dark; --surface: #ffffff; --text: #191919; --text2: #666666; --grid: #e6e6e6; --line: #257de0; }\n")
         .append("@media (prefers-color-scheme: dark) { :root { --surface: #191919; --text: #efefef; --text2: #9c9c9c; --grid: #333333; --line: #338ced; } }\n")
         .append("body { margin: 0 auto; max-width: 940px; padding: 20px; background: var(--surface); color: var(--text); font: 15px/1.45 system-ui, \"Segoe UI\", sans-serif; }\n")
         .append("h1 { font-size: 22px; margin: 0 0 6px; } p { margin: 6px 0; } .sub { color: var(--text2); }\n")
         .append("svg { display: block; width: 100%; height: auto; } svg text { fill: var(--text2); font-size: 12px; }\n")
         .append("table { border-collapse: collapse; width: 100%; margin-top: 14px; font-size: 14px; }\n")
         .append("th, td { text-align: left; padding: 4px 8px; border-bottom: 1px solid var(--grid); } th { color: var(--text2); font-weight: 500; }\n")
         .append("</style></head><body>\n<h1>").append(HEADING).append("</h1>\n<p>")
         .append(finished ? result : RUNNING).append("</p>\n<p class=\"sub\">").append(AXIS).append("</p>\n");
        b.append(String.format(Locale.ROOT, "<svg viewBox=\"0 0 %.0f %.0f\" role=\"img\"><title>%s</title>\n", width, height, HEADING));
        for (int g = 0; g <= 4; g++) {
            double y = top + (height - top - bottom) * (1 - g / 4.0);
            b.append(String.format(Locale.ROOT, "<line x1=\"%.1f\" x2=\"%.1f\" y1=\"%.1f\" y2=\"%.1f\" stroke=\"var(--%s)\" stroke-width=\"%s\"%s/>"
                + "<text x=\"%.1f\" y=\"%.1f\" text-anchor=\"end\">%d%%</text>\n", left, width - right, y, y, g == 2 ? "text2" : "grid", g == 2 ? "1.5" : "1",
                g == 2 ? " stroke-dasharray=\"6 4\"" : "", left - 8, y + 4, 25 * g));
        }
        for (int r = 1; r <= rounds; r++) {
            if (r != rounds && (r - 1) % Math.max(1, (rounds + 15) / 16) != 0) continue;
            b.append(String.format(Locale.ROOT, "<text x=\"%.1f\" y=\"%.1f\" text-anchor=\"middle\">%d</text>\n", left + step * r, height - bottom + 18, r));
        }
        b.append(String.format(Locale.ROOT, "<text x=\"%.1f\" y=\"%.1f\" text-anchor=\"middle\">%s</text>\n", (left + width - right) / 2, height - 2, ROUND));
        var path = new StringBuilder();
        boolean pen = false;
        int previousRound = 0;
        for (Point p : points.values()) {
            if (p.round() != previousRound + 1) pen = false;
            previousRound = p.round();
            if (p.chance() == null) { pen = false; continue; }
            path.append(pen ? 'L' : 'M').append(String.format(Locale.ROOT, "%.1f,%.1f", left + step * p.round(), top + (height - top - bottom) * (1 - p.chance())));
            pen = true;
        }
        b.append("<path d=\"").append(path).append("\" fill=\"none\" stroke=\"var(--line)\" stroke-width=\"2\" stroke-linejoin=\"round\" stroke-linecap=\"round\"/>\n");
        for (Point p : points.values()) {
            if (p.chance() == null) continue;
            b.append(String.format(Locale.ROOT, "<circle cx=\"%.1f\" cy=\"%.1f\" r=\"4\" fill=\"var(--line)\" stroke=\"var(--surface)\" stroke-width=\"2\"><title>%s %d: %s</title></circle>\n",
                left + step * p.round(), top + (height - top - bottom) * (1 - p.chance()), ROUND, p.round(), percent(p.chance())));
        }
        Map<Integer, Integer> stacked = new HashMap<>();
        for (Mark m : marks) {
            int k = stacked.merge(m.round(), 1, Integer::sum) - 1;
            double x = left + step * m.round() - 6 - 12 * k, y = top - 16;
            String fill = m.mine() ? "var(--text)" : "var(--surface)", tip = esc(ROUND + " " + m.round() + ": " + m.name() + " (" + (m.mine() ? YOURS : THEIRS) + ") " + m.kind());
            String shape = m.kind().equals(HEAD) ? String.format(Locale.ROOT, "<circle cx=\"%.1f\" cy=\"%.1f\" r=\"4.5\"", x, y)
                : String.format(Locale.ROOT, "<polygon points=\"%.1f,%.1f %.1f,%.1f %.1f,%.1f\"", x - 5, y - 4, x + 5, y - 4, x, y + 5);
            b.append(shape).append(" fill=\"").append(fill).append("\" stroke=\"var(--text)\" stroke-width=\"1.5\"><title>").append(tip).append("</title>")
             .append(shape.startsWith("<circle") ? "</circle>" : "</polygon>").append('\n');
        }
        if (finished && reviewed != null) {
            Map<Integer, Integer> atRound = new HashMap<>();
            for (var move : reviewed) {
                if (move.mark().isEmpty()) continue;
                int index = atRound.merge(move.round(), 1, Integer::sum) - 1;
                Point point = points.get(move.round());
                double chance = point == null || point.chance() == null ? 0.5 : point.chance();
                double x = left + step * move.round() - 9 * index;
                double y = top + (height - top - bottom) * (1 - chance) - 10 - 10 * (index % 3);
                b.append(String.format(Locale.ROOT, "<text x=\"%.1f\" y=\"%.1f\" text-anchor=\"middle\" font-weight=\"bold\"><title>%s</title>%s</text>\n",
                    x, y, esc(move.note()), move.mark()));
            }
        }
        b.append("</svg>\n<p class=\"sub\">").append(MARKS).append("</p>\n<p>").append(EXPLAIN).append("</p>\n");
        if (finished && reviewingMoves) b.append("<p>Reviewing movement orders locally. Marks will appear here when the review ends.</p>\n");
        if (finished && reviewed != null) {
            long count = reviewed.stream().filter(GameGraphMoves.Move::reviewed).count();
            b.append("<p>Queen reviewed ").append(count).append(" of ").append(reviewed.size()).append(" recorded movement orders.</p>\n");
            b.append("<p>Move marks use the supported Meks. The review leaves out other units and their turns, and information removed from the log.</p>\n");
        }
        b.append("<table><tr><th>").append(ROUND).append("</th><th>").append(CHANCE).append("</th><th>").append(EVENTS).append("</th>");
        if (finished && reviewed != null) b.append("<th>Movement</th>");
        b.append("</tr>\n");
        for (int r = 1; r <= rounds; r++) {
            int round = r;
            var what = new StringBuilder();
            for (Mark m : marks) {
                if (m.round() == r) what.append(what.isEmpty() ? "" : "; ").append(esc(m.name())).append(" (").append(m.mine() ? YOURS : THEIRS).append(") ").append(m.kind());
            }
            // A round without a point was not recorded at its end; one whose point has no number could not be read by the program.
            Point point = points.get(round);
            String chance = point == null ? "" : percent(point.chance());
            b.append("<tr><td>").append(r).append("</td><td>").append(chance).append("</td><td>").append(what).append("</td>");
            if (finished && reviewed != null) {
                b.append("<td>");
                for (var move : reviewed) {
                    if (move.round() != r) continue;
                    b.append("<div>").append(esc(move.played()));
                    if (!move.mark().isEmpty()) {
                        b.append(" <abbr title=\"").append(esc(move.note())).append("\"><strong>")
                            .append(move.mark()).append("</strong></abbr>");
                    }
                    b.append("</div>");
                }
                b.append("</td>");
            }
            b.append("</tr>\n");
        }
        b.append("</table>\n<p class=\"sub\">").append(FOOT).append("</p>\n</body></html>\n");
        return b.toString();
    }
}
