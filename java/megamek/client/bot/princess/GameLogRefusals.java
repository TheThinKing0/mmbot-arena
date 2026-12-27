package megamek.client.bot.princess;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;
import megamek.common.event.GameListenerAdapter;
import megamek.common.event.GamePhaseChangeEvent;
import megamek.common.game.Game;
import megamek.common.units.Entity;

/**
 * The matches a player chose not to record. The server gives every unit a random id that stays with it for the match,
 * also in saved games, so a match is known again after a lost connection or a restart by any unit it still has.
 */
final class GameLogRefusals {
    private static final String FILE = "not-recorded.txt";
    private static final int KEEP = 5000;
    private static Set<String> refused;
    private static final Set<String> unsaved = new LinkedHashSet<>();
    /** Matches seen from the lobby on, with no part saved or sent yet. */
    private static final Set<String> WHOLE = new java.util.HashSet<>();

    private GameLogRefusals() {}

    private static List<String> units(Game game) {
        var ids = new ArrayList<String>();
        for (Entity unit : game.getEntitiesVector()) ids.add(unit.getC3UUIDAsString());
        for (Entity unit : game.getOutOfGameEntitiesVector()) ids.add(unit.getC3UUIDAsString());
        ids.removeIf(id -> id == null);
        return ids;
    }

    private static Path file() {
        return GameLogCapture.localOutput().resolve(FILE);
    }

    /** Check again before starting a recording or changing the list. */
    static synchronized boolean refresh() {
        try {
            Path path = file();
            refused = Files.notExists(path, java.nio.file.LinkOption.NOFOLLOW_LINKS)
                    ? new LinkedHashSet<>() : new LinkedHashSet<>(Files.readAllLines(path));
            refused.addAll(unsaved);
            return true;
        } catch (IOException | RuntimeException unreadable) {
            refused = null;
            return false;
        }
    }

    private static void save() throws IOException {
        var ids = new ArrayList<>(refused);
        Files.createDirectories(file().getParent());
        Files.write(file(), ids.subList(Math.max(0, ids.size() - KEEP), ids.size()), StandardCharsets.UTF_8);
        unsaved.clear();
    }

    /** Holds in this session even if the file cannot be written. */
    static synchronized void add(Game game) throws IOException {
        unsaved.addAll(units(game));
        if (!refresh()) throw new IOException(FILE);
        save();
    }

    static synchronized boolean covers(Game game) {
        return (refused == null && !refresh()) || units(game).stream().anyMatch(refused::contains);
    }

    /** /load replaces the report list before the phase packet, even for an EXCHANGE save with no reports. */
    static void watch(Game game) {
        game.addGameListener(new GameListenerAdapter() {
            private Object lobbyReports = game.getAllReports();
            @Override
            public void gamePhaseChange(GamePhaseChangeEvent event) {
                if (event.getNewPhase().isLounge()) lobbyReports = game.getAllReports();
                if (event.getOldPhase() != null && event.getOldPhase().isLounge()
                        && event.getNewPhase().isExchange() && game.getCurrentRound() == -1
                        && game.getAllReports() == lobbyReports) begins(game);
            }
        });
    }

    /** A recording of this match has ended by itself, so a part of it is saved. */
    static synchronized void partSaved(Game game) {
        WHOLE.remove(game.getUUIDString());
    }

    /** Whether an earlier part of this match may have been saved or sent. */
    static synchronized boolean earlierPart(Game game) {
        return !WHOLE.contains(game.getUUIDString());
    }

    private static synchronized void begins(Game game) {
        WHOLE.add(game.getUUIDString());
        if (refresh() && refused.removeAll(units(game))) {
            unsaved.removeAll(units(game));
            try {
                save();
            } catch (IOException | RuntimeException unwritable) {
                // Automatic recording will check the list on disk again.
            }
        }
    }
}
