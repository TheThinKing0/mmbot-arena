package megamek.client.bot.princess;

import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.node.ObjectNode;
import java.io.IOException;
import java.security.MessageDigest;
import java.util.*;
import megamek.common.game.Game;
import static megamek.client.bot.princess.StepBackStore.Point;

/** One local host and its recording. The only value copied from the private index to a log is a random log ID. */
final class GameLogOrigin {
    private static final Map<Game, GameLogOrigin> HOSTS = Collections.synchronizedMap(new WeakHashMap<>());
    private static final Set<Game> LOADED = Collections.synchronizedSet(
          Collections.newSetFromMap(new WeakHashMap<>()));
    static void markLoaded(Game server) { LOADED.add(server); }

    private final UUID loadedGame;
    private final UUID sourceLog;
    private final String phase;
    private final int round, turn, slots;
    private final boolean backup;
    private UUID recordingMatch;
    private SharePanel recording;
    private record Pending(UUID key, UUID match, int round, String phase, int turn) {}
    private Pending pending;
    boolean preparingBots;
    private StepBackStore folder;

    // Register the actual client object. Never accept a source ID in a network packet.
    static GameLogOrigin watch(Game client, Game server, Point source) {
        var link = new GameLogOrigin(server, source);
        HOSTS.put(client, link);
        return link;
    }

    static GameLogOrigin of(Game client) { return HOSTS.get(client); }
    static void forget(Game client) { HOSTS.remove(client); }

    private GameLogOrigin(Game server, Point source) {
        boolean fromFile = LOADED.remove(server);
        loadedGame = source != null || fromFile ? server.uuid : null;
        sourceLog = source == null ? null : source.logId();
        phase = server.getPhase().name();
        round = server.getCurrentRound();
        turn = server.getTurnIndex();
        slots = server.getTurnsList().size();
        backup = source != null ? source.backup() : fromFile;
    }

    boolean opening(Game game) {
        return loadedGame != null && loadedGame.equals(GameLogEvents.key(game)) && !GameLogEvents.loading(game)
              && round == game.getCurrentRound() && phase.equals(game.getPhase().name())
              && (!game.getPhase().usesTurns() || (game.getTurn() != null && turn == game.getTurnIndex()
                    && slots == game.getTurnsList().size()));
    }

    boolean awaitingTurn(Game game) {
        return loadedGame != null && loadedGame.equals(GameLogEvents.key(game)) && round == game.getCurrentRound()
              && phase.equals(game.getPhase().name()) && game.getPhase().usesTurns() && game.getTurn() == null;
    }

    synchronized void save(StepBackStore store, Game server, Point point, UUID protect) throws IOException {
        UUID id = recording != null && recording.active && recording.sessionWritten && !recording.failed
              && server.uuid.equals(recordingMatch) ? recording.recordingId : null;
        store.save(server, point.withLog(id), protect);
        // On entry the server may save before the client receives its first TURN.
        pending = id == null ? new Pending(point.key(), point.match(), point.round(), point.phase(),
              server.getTurnIndex()) : null;
        folder = store;
    }

    synchronized void recorded(Game game, SharePanel panel, ObjectNode frame) {
        if (!panel.active || !panel.sessionWritten || panel.failed) return;
        recordingMatch = GameLogEvents.key(game);
        recording = panel;
        if (pending != null && pending.match().equals(recordingMatch)
              && pending.round() == frame.path("round").asInt() && pending.phase().equals(frame.path("phase").asText())
              && (pending.turn() == frame.path("turn").asInt() || frame.path("opening").asBoolean())) {
            try { folder.link(pending.key(), panel.recordingId); }
            catch (IOException ignored) { /* A missing receipt is never guessed. */ }
        }
        pending = null;
    }

    /** Never write a mid-volley opening to disk until the phase resolves. */
    boolean defer(Game game) { return backup && BlindFire.privatePhase(game); }

    boolean canOpen(Game game) {
        return opening(game) && !preparingBots;
    }

    // This is a digest of the public position, not the save. Exclude random IDs, labels, bots, evaluations and POV.
    static String digest(ObjectNode session, ObjectNode frame) {
        var publicState = GameLogCapture.JSON.createObjectNode();
        for (String key : List.of("board", "options", "conditions", "players", "roster"))
            publicState.set(key, session.path(key).deepCopy());
        for (JsonNode unit : publicState.path("roster"))
            ((ObjectNode) unit).remove(List.of("you", "botType", "bv"));
        ObjectNode position = frame.deepCopy();
        position.remove(List.of("frame", "decisions", "advice", "privateSeatsV1", "indexV1"));
        for (JsonNode view : position.path("views")) ((ObjectNode) view).remove("you");
        publicState.set("position", position);
        try {
            var mapper = GameLogCapture.JSON;
            var sorted = mapper.writer().with(com.fasterxml.jackson.databind.SerializationFeature.ORDER_MAP_ENTRIES_BY_KEYS);
            byte[] bytes = sorted.writeValueAsBytes(mapper.convertValue(publicState, Map.class));
            return HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(bytes));
        } catch (Exception error) { throw new IllegalStateException(error); }
    }

    void describe(Game game, ObjectNode session, ObjectNode frame) {
        if (!canOpen(game)) return;
        frame.put("opening", true);
        var order = frame.putArray("turnOrder");
        game.getTurnsList().forEach(t -> order.add(t.playerId()));
        var initiative = frame.putArray("initiative");
        for (var team : game.getTeams()) {
            var roll = team.getInitiative();
            if (roll != null && roll.size() > 0) initiative.addArray().add(team.getId()).add(roll.getRoll(roll.size() - 1));
        }
        var known = GameLogCapture.minefields(game);
        if (!known.isEmpty()) frame.set("knownMinefields", known);
        var buildings = frame.putArray("structures");
        var board = game.getBoard();
        for (int y = 0; y < board.getHeight(); y++) for (int x = 0; x < board.getWidth(); x++) {
            var at = new megamek.common.board.Coords(x, y);
            var building = board.getBuildingAt(at);
            if (building != null) buildings.addArray().add(x).add(y).add(building.getCurrentCF(at)).add(building.getArmor(at));
        }
        var source = session.putObject("loadedFrom").put("recorded", sourceLog != null);
        if (sourceLog != null) source.put("logId", sourceLog.toString()).put("round", round)
              .put("phase", phase).put("turn", frame.path("turn").asInt()).put("positionSha256", digest(session, frame));
    }
}
