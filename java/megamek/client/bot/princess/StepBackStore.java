package megamek.client.bot.princess;

import com.fasterxml.jackson.databind.ObjectMapper;
import java.io.*;
import java.nio.channels.FileChannel;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.time.*;
import java.util.*;
import java.util.zip.GZIPOutputStream;
import megamek.client.bot.AIType;
import megamek.common.game.Game;
import megamek.common.units.Entity;
import megamek.common.units.Targetable;
import megamek.common.util.SerializationHelper;

/** Private, host-only saves. Never pass this folder or these records to an exporter. */
final class StepBackStore {
    record Seat(String name, AIType type, boolean manual, String settings) {}
    // Artillery hexes are intentionally transient on Entity so clients never see secret targets.
    // Preserve them only in the host's private index, separate from MegaMek's serialized Game.
    record Spot(int spotter, int target, List<Integer> attackers) {}

    static List<Spot> spots(Game game) {
        List<Spot> result = new ArrayList<>();
        for (Entity unit : game.getEntitiesVector()) {
            var target = unit.getSpotTarget(game);
            if (target == null || target.getTargetType() != Targetable.TYPE_HEX_ARTILLERY) continue;
            var attackers = game.getEntitiesVector().stream().filter(e -> e.getNamedSpotter(target) == unit.getId())
                  .map(Entity::getId).toList();
            result.add(new Spot(unit.getId(), target.getId(), attackers));
        }
        return result;
    }

    static void restoreSpots(Game game, List<Spot> spots) {
        if (spots == null) return;
        for (Spot s : spots) {
            var target = game.getTarget(Targetable.TYPE_HEX_ARTILLERY, s.target);
            var spotter = game.getEntity(s.spotter);
            if (target == null || spotter == null) continue;
            spotter.setSpotTarget(Targetable.TYPE_HEX_ARTILLERY, s.target);
            for (int id : s.attackers) {
                var attacker = game.getEntity(id);
                if (attacker != null) attacker.setNamedSpotter(target, s.spotter);
            }
        }
    }

    @com.fasterxml.jackson.annotation.JsonIgnoreProperties("position")
    record Point(UUID key, UUID match, String title, String host, List<Seat> bots, int round,
                 String phase, long time, boolean backup, UUID parent, List<Spot> spots, UUID logId) {
        Point(UUID key, UUID match, String title, String host, List<Seat> bots, int round, String phase,
              long time, boolean backup, UUID parent, List<Spot> spots) {
            this(key, match, title, host, bots, round, phase, time, backup, parent, spots, null);
        }

        Point withLog(UUID id) {
            return new Point(key, match, title, host, bots, round, phase, time, backup, parent, spots, id);
        }
    }
    private static final ObjectMapper JSON = new ObjectMapper();
    private static final String EXT = ".sav.gz";
    static final int COUNT = 200;
    static final long BYTES = 256L << 20;
    static final long AGE = Duration.ofDays(30).toMillis();
    private final Path root;
    private final int count;
    private final long bytes;

    StepBackStore(Path root, int count, long bytes) {
        this.root = root;
        this.count = count;
        this.bytes = bytes;
    }

    static StepBackStore local() throws IOException {
        boolean windows = File.separatorChar == '\\';
        String base = windows ? System.getenv("LOCALAPPDATA") : System.getProperty("user.home");
        if (base == null || base.isBlank()) throw new IOException("No local folder");
        Path home = Path.of(base);
        if (!home.isAbsolute() || home.toString().startsWith("\\\\")) throw new IOException("Nonlocal home");
        Path baseDir = home.toRealPath();
        if (baseDir.toString().startsWith("\\\\")) throw new IOException("Redirected home");
        Path kit = baseDir.resolve("MMBot Arena");
        Path dir = kit.resolve("Step Back");
        for (Path p : List.of(kit, dir)) {
            if (Files.exists(p, LinkOption.NOFOLLOW_LINKS) &&
                  (!Files.isDirectory(p, LinkOption.NOFOLLOW_LINKS) || !p.toRealPath().equals(p))) {
                throw new IOException("Redirected saves");
            }
        }
        return new StepBackStore(dir, COUNT, BYTES);
    }

    boolean enabled() {
        return Files.isRegularFile(root.resolve("enabled"), LinkOption.NOFOLLOW_LINKS);
    }

    void enable(boolean on) throws IOException {
        if (on) {
            Files.createDirectories(root);
            if (!enabled()) Files.createFile(root.resolve("enabled"));
        } else {
            Files.deleteIfExists(root.resolve("enabled"));
        }
    }

    Path file(UUID key) { return root.resolve(key + EXT); }
    private Path index(UUID key) { return root.resolve(key + ".json"); }

    Point read(UUID key) throws IOException {
        Path meta = index(key);
        if (!Files.isRegularFile(file(key), LinkOption.NOFOLLOW_LINKS)
              || !Files.isRegularFile(meta, LinkOption.NOFOLLOW_LINKS) || Files.size(meta) > (4L << 20)) {
            throw new IOException("Missing save");
        }
        Point point = JSON.readValue(meta.toFile(), Point.class);
        if (!key.equals(point.key) || point.match == null || point.host == null || point.title == null
              || point.phase == null || point.bots == null) throw new IOException("Invalid save index");
        return point;
    }

    private interface Task<T> { T run() throws IOException; }

    // Several open branches can reach a phase at the same time.
    private <T> T locked(Task<T> task) throws IOException {
        synchronized (StepBackStore.class) {
            try (var channel = FileChannel.open(root.resolve("store.lock"), StandardOpenOption.CREATE,
                  StandardOpenOption.WRITE, LinkOption.NOFOLLOW_LINKS); var lock = channel.lock()) {
                return task.run();
            }
        }
    }

    List<Point> list() throws IOException {
        if (!Files.isDirectory(root, LinkOption.NOFOLLOW_LINKS)) return List.of();
        return locked(() -> prune(null, null));
    }

    void link(UUID key, UUID logId) throws IOException {
        locked(() -> {
            if (!enabled() || read(key).logId != null) return null;
            Path meta = index(key);
            var node = (com.fasterxml.jackson.databind.node.ObjectNode) JSON.readTree(meta.toFile());
            node.put("logId", logId.toString());
            Path tmp = root.resolve(key + ".part");
            try {
                Files.write(tmp, JSON.writeValueAsBytes(node), StandardOpenOption.CREATE_NEW);
                Files.move(tmp, meta, StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
            } finally { Files.deleteIfExists(tmp); }
            prune(null, null);
            return null;
        });
    }

    void save(Game game, Point point, UUID protect) throws IOException {
        if (KitCapabilities.privateSeat(game)) throw new IOException("Saving is off");
        locked(() -> {
            if (!enabled()) throw new IOException("Saving is off");
            Path target = file(point.key);
            Path temp = root.resolve(point.key + ".part");
            Path meta = index(point.key);
            boolean complete = false;
            try {
                // Same XStream and UTF-8 gzip stream as GameManagerSaveHelper. No chat or save packet.
                try (var writer = new OutputStreamWriter(new GZIPOutputStream(
                      Files.newOutputStream(temp, StandardOpenOption.CREATE_NEW)), StandardCharsets.UTF_8)) {
                    SerializationHelper.getSaveGameXStream().toXML(game, writer);
                }
                var metadata = JSON.<com.fasterxml.jackson.databind.node.ObjectNode>valueToTree(point);
                // The private replay tool can check a separately supplied public recording against this opening.
                // No path, ID or data is added to that recording.
                if (!point.backup && game.getPlayersList().size() == 2
                      && !game.getOptions().booleanOption(megamek.common.options.OptionsConstants.ADVANCED_DOUBLE_BLIND)
                      && (game.getPhase().isMovement() || game.getPhase().isFiring())
                      && game.getEntitiesVector().stream().allMatch(e -> e instanceof megamek.common.units.Mek
                            && e.getPosition() != null && e.isDeployed())) {
                    var position = metadata.putArray("position");
                    for (var e : game.getEntitiesVector()) {
                        position.addArray().add(e.getId()).add(e.getPosition().getX()).add(e.getPosition().getY())
                              .add(e.getFacing()).add(e.getCrew().getGunnery()).add(e.getCrew().getPiloting())
                              .add(e.getHeat()).add(e.isProne() ? 1 : 0).add(e.isShutDown() ? 1 : 0)
                              .add(e.getCrew().isUnconscious() ? 1 : 0).add(e.getCrew().getHits());
                    }
                }
                byte[] data = JSON.writeValueAsBytes(metadata);
                if (data.length > (4 << 20) || Files.size(temp) + data.length > bytes) throw new IOException("Save too large");
                Files.move(temp, target);
                Files.write(meta, data, StandardOpenOption.CREATE_NEW);
                prune(point.key, protect);
                complete = true;
            } finally {
                Files.deleteIfExists(temp);
                if (!complete) {
                    Files.deleteIfExists(meta);
                    Files.deleteIfExists(target);
                }
            }
            return null;
        });
    }

    private List<Point> prune(UUID newest, UUID protect) throws IOException {
        List<Point> all = new ArrayList<>();
        long size = 0;
        long before = System.currentTimeMillis() - AGE;
        try (var files = Files.list(root)) {
            for (Path path : files.toList()) {
                String name = path.getFileName().toString();
                if (!name.matches("[0-9a-f-]{36}\\.(json|sav\\.gz|part)") ||
                      !Files.isRegularFile(path, LinkOption.NOFOLLOW_LINKS)) continue;
                UUID key;
                try { key = UUID.fromString(name.substring(0, 36)); }
                catch (IllegalArgumentException unrelated) { continue; }
                if (!name.startsWith(key.toString())) continue;
                if (name.endsWith(".part") || !Files.exists(index(key)) || !Files.exists(file(key))) {
                    Files.deleteIfExists(path);
                } else if (name.endsWith(".json")) {
                    Point p;
                    try { p = read(key); }
                    catch (IOException corrupt) {
                        // Leave a damaged pair for inspection until it expires.
                        if (Files.getLastModifiedTime(path).toMillis() < before) {
                            Files.deleteIfExists(path);
                            Files.deleteIfExists(file(key));
                        } else size += Files.size(path) + Files.size(file(key));
                        continue;
                    }
                    all.add(p);
                    size += Files.size(path) + Files.size(file(key));
                }
            }
        }
        all.sort(Comparator.comparingLong(Point::time));
        for (var it = all.iterator(); it.hasNext();) {
            Point p = it.next();
            if (p.key.equals(newest) || p.key.equals(protect)) continue;
            if (p.time >= before && all.size() <= count && size <= bytes) break;
            size -= Files.size(index(p.key)) + Files.size(file(p.key));
            Files.delete(index(p.key));
            Files.delete(file(p.key));
            it.remove();
        }
        if (newest != null && (size > bytes || all.size() > count)) throw new IOException("No space for backup");
        Collections.reverse(all);
        return all;
    }
}
