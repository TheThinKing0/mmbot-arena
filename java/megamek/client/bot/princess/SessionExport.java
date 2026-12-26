package megamek.client.bot.princess;

import com.fasterxml.jackson.core.JsonParser;
import com.fasterxml.jackson.databind.DeserializationFeature;
import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.ObjectMapper;
import com.fasterxml.jackson.databind.node.ObjectNode;
import java.io.IOException;
import java.io.Reader;
import java.nio.channels.FileChannel;
import java.nio.channels.OverlappingFileLockException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.nio.file.StandardOpenOption;
import java.time.LocalDateTime;
import java.util.HashMap;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.UUID;
import java.util.zip.Deflater;
import java.util.zip.ZipEntry;
import java.util.zip.ZipOutputStream;

/** Saves one recording as a ZIP. Recordings without {@code session.json} are in the older format. */
public final class SessionExport {
    private static final ObjectMapper JSON = new ObjectMapper()
        .enable(JsonParser.Feature.STRICT_DUPLICATE_DETECTION)
        .enable(DeserializationFeature.FAIL_ON_TRAILING_TOKENS);
    private static final Set<String> PHASES = Set.of("MOVEMENT", "INITIATIVE_REPORT",
        "MOVEMENT_REPORT", "FIRING_REPORT", "PHYSICAL_REPORT", "END_REPORT");
    private static final Set<String> KINDS = Set.of("interesting", "bot_mistake", "disagree");
    static final int MAX_UNITS = 24;
    static final long MAX_RAW_BYTES = 5L * 1024 * 1024;
    static final long MAX_ZIP_BYTES = 2L * 1024 * 1024;
    private static final int MAX_LINE = 4 * 1024 * 1024;

    private record Unit(int id, boolean ownTeam) {}
    private record Sample(int index, Map<Integer, Integer> units) {}

    private static final String CONSENT = ".automatic-export";
    private static final Map<Path, FileChannel> ACTIVE = new HashMap<>();

    private SessionExport() {}

    /** Called on the file worker before recording. The lock keeps crash recovery away. */
    static synchronized void optIn(Path session, boolean flags, boolean notes) throws IOException {
        Files.createDirectories(session);
        session = session.toRealPath();
        if (ACTIVE.containsKey(session)) {
            throw new IOException("Automatic export is already enabled");
        }
        var channel = lease(session);
        if (channel == null) {
            throw new IOException("Recording is already open");
        }
        try {
            Path marker = session.resolve(CONSENT);
            if (Files.exists(marker, LinkOption.NOFOLLOW_LINKS)) {
                throw new IOException("Recording already has an export choice");
            }
            Path temp = Files.createTempFile(session, ".export-choice-", ".tmp");
            try {
                Files.writeString(temp, UUID.randomUUID() + "\n" + flags + "\n" + (flags && notes) + "\n");
                Files.move(temp, marker, StandardCopyOption.ATOMIC_MOVE);
            } finally {
                Files.deleteIfExists(temp);
            }
            ACTIVE.put(session, channel);
        } catch (IOException | RuntimeException failure) {
            channel.close();
            throw failure;
        }
    }

    /** Deletes the recording. Only files this class and SharePanel write are touched. */
    static synchronized void discard(Path session) throws IOException {
        if (!Files.isDirectory(session)) {
            return;
        }
        session = session.toRealPath();
        var active = ACTIVE.remove(session);
        try (var channel = active == null ? lease(session) : active) {
            if (channel == null) {
                throw new IOException("Recording is already open");
            }
            for (String name : new String[] {CONSENT, "session.json", "frames.jsonl", "events.jsonl", "turns.jsonl", "flags.jsonl"}) {
                Files.deleteIfExists(session.resolve(name));
            }
        }
        Files.deleteIfExists(session.resolve(".export-lock"));
        Files.delete(session);
    }

    /** Called after the last write. After a failed save the marker stays, so a later start tries again. */
    static synchronized Path finish(Path session, Path output) throws IOException {
        return complete(session, output, false);
    }

    private static Path complete(Path session, Path output, boolean recovering) throws IOException {
        if (!Files.isDirectory(session, LinkOption.NOFOLLOW_LINKS)) {
            return null;
        }
        session = session.toRealPath();
        Path marker = session.resolve(CONSENT);
        if (recovering && ACTIVE.containsKey(session)) {
            return null;
        }
        var active = ACTIVE.remove(session);
        if (active == null && !Files.isRegularFile(marker, LinkOption.NOFOLLOW_LINKS)) {
            return null;
        }
        try (var channel = active == null ? lease(session) : active) {
            if (channel == null || !Files.isRegularFile(marker, LinkOption.NOFOLLOW_LINKS)) {
                return null;
            }
            require(Files.size(marker) <= 64);
            var choice = Files.readAllLines(marker);
            require(choice.size() == 3
                && choice.get(0).matches("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
                && Set.of("true", "false").contains(choice.get(1))
                && Set.of("true", "false").contains(choice.get(2)));
            Path destination = output.resolve("game-log-" + choice.get(0) + ".zip");
            Path frames = session.resolve("frames.jsonl");
            Path flags = session.resolve("flags.jsonl");
            Path sessionFile = session.resolve("session.json");
            require(!Files.isSymbolicLink(frames) && !Files.isSymbolicLink(flags)
                && !Files.isSymbolicLink(sessionFile));
            if (!Files.exists(destination, LinkOption.NOFOLLOW_LINKS)) {
                if (!Files.isRegularFile(frames) || Files.size(frames) == 0) {
                    Files.delete(marker);
                    return null;
                }
                saveTo(frames, flags, destination, Boolean.parseBoolean(choice.get(1)),
                    Boolean.parseBoolean(choice.get(2)), recovering);
            }
            require(Files.isRegularFile(destination, LinkOption.NOFOLLOW_LINKS));
            Files.delete(marker);
            return destination;
        }
    }

    static synchronized void recover(Path sessions, Path output) throws IOException {
        if (!Files.isDirectory(sessions)) {
            return;
        }
        IOException failed = null;
        try (var entries = Files.list(sessions)) {
            for (Path session : entries.toList()) {
                try {
                    complete(session, output, true);
                } catch (IOException failure) {
                    if (failed == null) {
                        failed = failure;
                    } else {
                        failed.addSuppressed(failure);
                    }
                }
            }
        }
        if (failed != null) {
            throw failed;
        }
    }

    private static FileChannel lease(Path session) throws IOException {
        var channel = FileChannel.open(session.resolve(".export-lock"), StandardOpenOption.CREATE,
            StandardOpenOption.WRITE, LinkOption.NOFOLLOW_LINKS);
        try {
            if (channel.tryLock() != null) {
                return channel;
            }
        } catch (OverlappingFileLockException busy) {
            // Another worker in this JVM has the recording.
        } catch (IOException | RuntimeException failure) {
            channel.close();
            throw failure;
        }
        channel.close();
        return null;
    }

    public static Path save(Path frames, Path flags, Path directory, boolean includeFlags,
            boolean includeNotes) throws IOException {
        return saveTo(frames, flags, directory.resolve("game-log-" + UUID.randomUUID() + ".zip"),
            includeFlags, includeNotes, false);
    }

    /** With turns.jsonl if the ZIP can then still be sent, else without it. */
    private static Path saveTo(Path frames, Path flags, Path destination, boolean includeFlags,
            boolean includeNotes, boolean recovering) throws IOException {
        if (Files.isRegularFile(frames.resolveSibling("turns.jsonl"), LinkOption.NOFOLLOW_LINKS)) {
            try {
                return saveTo(frames, flags, destination, includeFlags, includeNotes, recovering, true);
            } catch (IOException withoutTurns) {
                // Too large, or a turn row that cannot be read: the rest of the game is worth more.
            }
        }
        return saveTo(frames, flags, destination, includeFlags, includeNotes, recovering, false);
    }

    private static Path saveTo(Path frames, Path flags, Path destination, boolean includeFlags,
            boolean includeNotes, boolean recovering, boolean turns) throws IOException {
        Path directory = destination.getParent();
        Files.createDirectories(directory);
        Path sessionFile = frames.resolveSibling("session.json");
        boolean hasSession = Files.isRegularFile(sessionFile, LinkOption.NOFOLLOW_LINKS);
        Path events = frames.resolveSibling("events.jsonl");
        String format = "gamelog-v1-compat";
        long rawBytes = 0L;

        Path temporary = Files.createTempFile(directory, ".game-log-", ".tmp");
        var samples = new HashMap<String, Sample>();
        var roster = new HashMap<Integer, Unit>();
        var seen = new HashMap<Integer, JsonNode>();
        int flagCount = 0;
        try {
            try (var archive = new ZipOutputStream(Files.newOutputStream(temporary))) {
                archive.setLevel(Deflater.BEST_COMPRESSION);

                if (hasSession) {
                    long sessionSize = Files.size(sessionFile);
                    if (sessionSize > MAX_RAW_BYTES) {
                        throw new IOException("Game log exceeds the 5 MB raw size limit.");
                    }
                    JsonNode sessionNode;
                    try {
                        sessionNode = JSON.readTree(Files.readString(sessionFile, StandardCharsets.UTF_8));
                    } catch (IOException invalid) {
                        throw badInput();
                    }
                    require(sessionNode != null && sessionNode.isObject());
                    format = sessionNode.path("format").asText();
                    byte[] sessionBytes = JSON.writeValueAsBytes(sessionNode);
                    rawBytes += sessionBytes.length;
                    if (rawBytes > MAX_RAW_BYTES) {
                        throw new IOException("Game log exceeds the 5 MB raw size limit.");
                    }
                    entry(archive, "session.json");
                    archive.write(sessionBytes);
                    archive.write('\n');
                    archive.closeEntry();
                }

                entry(archive, hasSession ? "frames.jsonl" : "positions.jsonl");
                int previousRound = 0;
                int boardWidth = -1;
                int boardHeight = -1;
                try (var input = Files.newBufferedReader(frames, StandardCharsets.UTF_8)) {
                    JsonNode row;
                    while ((row = next(input, recovering)) != null) {
                        int round = integer(row, "round", previousRound, Integer.MAX_VALUE);
                        String phase = string(row, "phase");
                        require(PHASES.contains(phase));
                        int width = integer(row, "width", 1, Integer.MAX_VALUE);
                        int height = integer(row, "height", 1, Integer.MAX_VALUE);
                        if (samples.isEmpty()) {
                            boardWidth = width;
                            boardHeight = height;
                        }
                        require(width == boardWidth && height == boardHeight);
                        String frame = string(row, "frame");
                        require(!frame.isBlank() && frame.length() <= 128 && !samples.containsKey(frame));
                        var views = row.path("views");
                        require(views.isArray() && !views.isEmpty() && views.size() <= MAX_UNITS);

                        int index = samples.size() + 1;
                        var attachments = new HashMap<Integer, Integer>();
                        var units = new TreeMap<Integer, ObjectNode>();
                        for (JsonNode view : views) {
                            int rawId = integer(view, "id", 0, Integer.MAX_VALUE);
                            boolean ownTeam = bool(view, "you");
                            Unit unit = roster.computeIfAbsent(rawId,
                                ignored -> new Unit(roster.size(), ownTeam));
                            require(roster.size() <= MAX_UNITS && ownTeam == unit.ownTeam());
                            require(attachments.put(rawId, unit.id()) == null);
                            units.put(unit.id(), position(view, unit, width, height));
                        }

                        byte[] lineBytes;
                        if (hasSession) {
                            lineBytes = JSON.writeValueAsBytes(format.equals(GameLogCapture.FORMAT) ? changes((ObjectNode) row, seen) : row);
                        } else {
                            var sample = JSON.createObjectNode().put("sample", index)
                                .put("round", round).put("phase", phase).put("width", width).put("height", height);
                            var rows = sample.putArray("units");
                            units.values().forEach(rows::add);
                            lineBytes = JSON.writeValueAsBytes(sample);
                        }
                        rawBytes += lineBytes.length + 1L;
                        if (rawBytes > MAX_RAW_BYTES) {
                            throw new IOException("Game log exceeds the 5 MB raw size limit.");
                        }
                        archive.write(lineBytes);
                        archive.write('\n');
                        samples.put(frame, new Sample(index, includeFlags ? attachments : Map.of()));
                        previousRound = round;
                    }
                }
                require(!samples.isEmpty());
                archive.closeEntry();

                for (Path rows : turns ? new Path[] {events, frames.resolveSibling("turns.jsonl")} : new Path[] {events}) {
                    if (!hasSession || !Files.isRegularFile(rows, LinkOption.NOFOLLOW_LINKS)) {
                        continue;
                    }
                    entry(archive, rows.getFileName().toString());
                    try (var input = Files.newBufferedReader(rows, StandardCharsets.UTF_8)) {
                        JsonNode row;
                        while ((row = nextRow(input, recovering)) != null) {
                            byte[] line = JSON.writeValueAsBytes(row);
                            rawBytes += line.length + 1L;
                            if (rawBytes > MAX_RAW_BYTES) {
                                throw new IOException("Game log exceeds the 5 MB raw size limit.");
                            }
                            archive.write(line);
                            archive.write('\n');
                        }
                    }
                    archive.closeEntry();
                }

                if (includeFlags) {
                    entry(archive, "flags.jsonl");
                    if (flags != null) {
                        var flagResult = writeFlags(archive, flags, samples, includeNotes, recovering, rawBytes);
                        flagCount = (int) flagResult[0];
                        rawBytes = flagResult[1];
                    }
                    archive.closeEntry();
                }

                entry(archive, "review.txt");
                String review = "Game Log\n"
                    + "Format: " + format + "\n"
                    + "Samples: " + samples.size() + "\n"
                    + "Flags included: " + flagCount + "\n"
                    + "Notes enabled: " + (includeFlags && includeNotes ? "yes" : "no") + "\n\n"
                    + "Contains the map, game options, unit designs, pilot skills, armor, damage, weapons, ammo, "
                    + "every unit's moves and declared attacks, the bots' reasons, the version of the bots, and a random ID.\n"
                    + "Does not contain player names, pilot names or chat, unless typed in included notes.\n"
                    + "Unit names, map names and positions could identify a game.\n";
                archive.write(review.getBytes(StandardCharsets.UTF_8));
                archive.closeEntry();
            }
            long zipSize = Files.size(temporary);
            if (turns && zipSize > GameLogUploader.MAX_UPLOAD_BYTES) {
                throw new IOException("Too large to send with turns.jsonl.");
            }
            if (zipSize > MAX_ZIP_BYTES) {
                throw new IOException("Compressed game log ZIP exceeds the 2 MB size limit (" + zipSize + " bytes).");
            }
            return Files.move(temporary, destination, StandardCopyOption.ATOMIC_MOVE);
        } finally {
            Files.deleteIfExists(temporary);
        }
    }

    /** The frame with only those fields of each unit that are not as in the unit's view before; its id always. */
    private static ObjectNode changes(ObjectNode frame, Map<Integer, JsonNode> seen) {
        var views = JSON.createArrayNode();
        for (JsonNode view : frame.path("views")) {
            JsonNode before = seen.put(view.path("id").asInt(), view);
            var changed = views.addObject().put("id", view.path("id").asInt());
            for (var fields = view.fields(); fields.hasNext(); ) {
                var field = fields.next();
                if (before == null || !field.getValue().equals(before.get(field.getKey()))) {
                    changed.set(field.getKey(), field.getValue());
                }
            }
        }
        ObjectNode result = frame.deepCopy();
        result.set("views", views);
        return result;
    }

    private static ObjectNode position(JsonNode view, Unit unit, int width, int height) throws IOException {
        var result = JSON.createObjectNode().put("id", unit.id()).put("team", unit.ownTeam() ? 0 : 1)
            .put("x", integer(view, "x", 0, width - 1))
            .put("y", integer(view, "y", 0, height - 1))
            .put("facing", integer(view, "facing", 0, 5));
        for (String name : new String[]{"prone", "shutdown"}) {
            if (view.has(name)) {
                result.put(name, bool(view, name));
            }
        }
        for (String name : new String[]{"armor", "internal", "heat"}) {
            if (view.has(name)) {
                result.put(name, integer(view, name, 0, Integer.MAX_VALUE));
            }
        }
        return result;
    }

    private static long[] writeFlags(ZipOutputStream archive, Path flags, Map<String, Sample> samples,
            boolean includeNotes, boolean recovering, long rawBytes) throws IOException {
        Reader source;
        try {
            source = Files.newBufferedReader(flags, StandardCharsets.UTF_8);
        } catch (NoSuchFileException absent) {
            return new long[]{0L, rawBytes};
        }
        long count = 0;
        long total = rawBytes;
        try (source) {
            JsonNode flag;
            while ((flag = next(source, recovering)) != null) {
                String kind = string(flag, "kind");
                Sample sample = samples.get(string(flag, "frame"));
                require(KINDS.contains(kind) && sample != null);
                int rawUnit = integer(flag, "unit", -1, Integer.MAX_VALUE);
                var row = JSON.createObjectNode().put("sample", sample.index()).put("kind", kind);
                if (rawUnit >= 0) {
                    Integer unit = sample.units().get(rawUnit);
                    require(unit != null);
                    row.put("unit", unit.intValue());
                }
                if (includeNotes && flag.has("note")) {
                    String note = string(flag, "note");
                    if (!note.isBlank()) {
                        row.put("note", note);
                    }
                }
                byte[] line = JSON.writeValueAsBytes(row);
                total += line.length + 1L;
                if (total > MAX_RAW_BYTES) {
                    throw new IOException("Game log exceeds the 5 MB raw size limit.");
                }
                archive.write(line);
                archive.write('\n');
                count++;
            }
        }
        return new long[]{count, total};
    }

    private static JsonNode next(Reader input, boolean recovering) throws IOException {
        JsonNode row = nextRow(input, recovering);
        require(row == null || bool(row, "reviewOnly"));
        return row;
    }

    /** A record ends with a newline, so a last line without one may still be being written. */
    private static JsonNode nextRow(Reader input, boolean recovering) throws IOException {
        var line = new StringBuilder();
        int ch;
        while ((ch = input.read()) != -1 && ch != '\n') {
            require(line.length() < MAX_LINE);
            line.append((char) ch);
        }
        if (ch == -1 && (line.isEmpty() || recovering)) {
            return null;
        }
        require(ch == '\n' && !line.isEmpty());
        JsonNode row;
        try {
            row = JSON.readTree(line.toString());
        } catch (IOException invalid) {
            throw badInput();
        }
        require(row != null && row.isObject());
        return row;
    }

    private static int integer(JsonNode node, String field, int minimum, int maximum) throws IOException {
        JsonNode value = node.path(field);
        require(value.isIntegralNumber() && value.canConvertToInt());
        int result = value.intValue();
        require(result >= minimum && result <= maximum);
        return result;
    }

    private static boolean bool(JsonNode node, String field) throws IOException {
        JsonNode value = node.path(field);
        require(value.isBoolean());
        return value.booleanValue();
    }

    private static String string(JsonNode node, String field) throws IOException {
        JsonNode value = node.path(field);
        require(value.isTextual());
        return value.textValue();
    }

    private static void entry(ZipOutputStream archive, String name) throws IOException {
        var entry = new ZipEntry(name);
        entry.setTimeLocal(LocalDateTime.of(1980, 1, 2, 0, 0));
        archive.putNextEntry(entry);
    }

    private static void require(boolean valid) throws IOException {
        if (!valid) {
            throw badInput();
        }
    }

    private static IOException badInput() {
        return new IOException("Invalid, incomplete, or unsupported game log recording");
    }
}
