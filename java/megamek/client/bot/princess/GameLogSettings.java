package megamek.client.bot.princess;

import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.ObjectMapper;
import com.fasterxml.jackson.databind.node.ObjectNode;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.UUID;
import java.util.regex.Pattern;

/** The player's Game Log choices and random ID, in {@code settings.json} in the Game Log folder. */
public final class GameLogSettings {
    private static final ObjectMapper JSON = new ObjectMapper();
    private static final Pattern UUID_PATTERN = Pattern.compile(
            "^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$");

    private final boolean prompted;
    private final boolean saveLogs;
    private final boolean autoUpload;
    private final String anonPlayerId;

    public GameLogSettings(boolean prompted, boolean saveLogs, boolean autoUpload, String anonPlayerId) {
        this.prompted = prompted;
        this.autoUpload = autoUpload;
        this.saveLogs = autoUpload || saveLogs;
        this.anonPlayerId = validOrNewUuid(anonPlayerId);
    }

    public boolean prompted() {
        return prompted;
    }

    public boolean saveLogs() {
        return saveLogs;
    }

    public boolean autoUpload() {
        return autoUpload;
    }

    public String anonPlayerId() {
        return anonPlayerId;
    }

    public static Path defaultPath() {
        return GameLogCapture.localOutput().resolve("settings.json");
    }

    public static GameLogSettings defaults() {
        return new GameLogSettings(false, false, false, UUID.randomUUID().toString());
    }

    public static GameLogSettings load() {
        try {
            return load(defaultPath());
        } catch (RuntimeException unavailable) {
            return defaults();
        }
    }

    public static GameLogSettings load(Path path) {
        if (path == null || !Files.isRegularFile(path)) {
            return defaults();
        }
        try {
            JsonNode node = JSON.readTree(Files.readString(path, StandardCharsets.UTF_8));
            if (node == null || !node.isObject()) {
                return defaults();
            }
            boolean prompted = node.path("prompted").asBoolean(false);
            boolean autoUpload = node.path("autoUpload").asBoolean(false);
            boolean saveLogs = autoUpload || node.path("saveLogs").asBoolean(false);
            String rawId = node.path("anonPlayerId").asText("");
            return new GameLogSettings(prompted, saveLogs, autoUpload, rawId);
        } catch (IOException | RuntimeException unreadable) {
            return defaults();
        }
    }

    public static GameLogSettings save(boolean prompted, boolean saveLogs, boolean autoUpload, String anonPlayerId)
            throws IOException {
        return save(defaultPath(), prompted, saveLogs, autoUpload, anonPlayerId);
    }

    public static GameLogSettings save(
            Path path,
            boolean prompted,
            boolean saveLogs,
            boolean autoUpload,
            String anonPlayerId) throws IOException {
        GameLogSettings updated = new GameLogSettings(prompted, saveLogs, autoUpload, anonPlayerId);
        Path parent = path.toAbsolutePath().getParent();
        if (parent != null) {
            Files.createDirectories(parent);
        }
        ObjectNode node = JSON.createObjectNode()
                .put("prompted", updated.prompted)
                .put("saveLogs", updated.saveLogs)
                .put("autoUpload", updated.autoUpload)
                .put("anonPlayerId", updated.anonPlayerId);
        byte[] bytes = (node.toPrettyString() + "\n").getBytes(StandardCharsets.UTF_8);
        Path tmp = Files.createTempFile(parent, ".settings-", ".tmp");
        try {
            Files.write(tmp, bytes);
            try {
                Files.move(tmp, path, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
            } catch (IOException fallback) {
                Files.move(tmp, path, StandardCopyOption.REPLACE_EXISTING);
            }
        } finally {
            Files.deleteIfExists(tmp);
        }
        return updated;
    }

    public static GameLogSettings regenerateId() throws IOException {
        return regenerateId(defaultPath());
    }

    /** The IDs this computer used before, for asking to have old logs removed. Never sent. */
    static final String OLD_IDS = "old-ids.txt";

    public static GameLogSettings regenerateId(Path path) throws IOException {
        GameLogSettings current = load(path);
        Files.createDirectories(path.toAbsolutePath().getParent());
        Files.writeString(path.resolveSibling(OLD_IDS), current.anonPlayerId() + "  replaced " + java.time.LocalDate.now() + "\n",
                StandardCharsets.UTF_8, java.nio.file.StandardOpenOption.CREATE, java.nio.file.StandardOpenOption.APPEND);
        return save(path, current.prompted(), current.saveLogs(), current.autoUpload(), UUID.randomUUID().toString());
    }

    static String validOrNewUuid(String candidate) {
        if (candidate != null) {
            String trimmed = candidate.trim().toLowerCase(java.util.Locale.ROOT);
            if (UUID_PATTERN.matcher(trimmed).matches()) {
                return trimmed;
            }
        }
        return UUID.randomUUID().toString();
    }
}
