package megamek.client.bot.princess;

import com.fasterxml.jackson.databind.node.ArrayNode;
import com.fasterxml.jackson.databind.node.ObjectNode;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Vector;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Consumer;
import java.util.regex.Pattern;
import megamek.client.Client;
import megamek.common.Player;
import megamek.common.Report;
import megamek.common.Team;
import megamek.common.ToHitData;
import megamek.common.actions.AbstractAttackAction;
import megamek.common.actions.ClubAttackAction;
import megamek.common.actions.EntityAction;
import megamek.common.actions.FlipArmsAction;
import megamek.common.actions.KickAttackAction;
import megamek.common.actions.PunchAttackAction;
import megamek.common.actions.RepairWeaponMalfunctionAction;
import megamek.common.actions.SpotAction;
import megamek.common.actions.TorsoTwistAction;
import megamek.common.actions.WeaponAttackAction;
import megamek.common.board.Board;
import megamek.common.board.Coords;
import megamek.common.enums.AimingMode;
import megamek.common.enums.GamePhase;
import megamek.common.equipment.AmmoMounted;
import megamek.common.equipment.Mounted;
import megamek.common.event.GameEndEvent;
import megamek.common.event.GameListenerAdapter;
import megamek.common.event.GameNewActionEvent;
import megamek.common.event.GamePhaseChangeEvent;
import megamek.common.event.GameSettingsChangeEvent;
import megamek.common.event.GameTurnChangeEvent;
import megamek.common.event.board.GameBoardChangeEvent;
import megamek.common.event.entity.GameEntityChangeEvent;
import megamek.common.event.entity.GameEntityRemoveEvent;
import megamek.common.game.Game;
import megamek.common.equipment.Minefield;
import megamek.common.moves.MovePath;
import megamek.common.moves.MoveStep;
import megamek.common.units.Entity;
import megamek.common.units.UnitLocation;

/**
 * Writes events.jsonl of the Game Log: what this client is told about every unit, as the client handles its messages (on the window thread). No player or
 * pilot names or chat go in; only numeric dice and mine facts survive from the client reports.
 *
 * <p>Format "gamelog-v4". A ZIP holds session.json (map, options that differ from the kit's defaults, roster; "slot", "player" and "id" name a unit),
 * frames.jsonl (every unit's full state whenever it changes in a movement or report phase, and the bots' reasons),
 * events.jsonl, flags.jsonl and review.txt. The kit turns "ejected_pilots_flee" on; "pilotFlee" in each frame says how it was
 * set. Rows of events.jsonl are in the order they happened, and all have type,
 * round, phase and turn. Hexes count from 0; facings run from 0 (north) clockwise.</p>
 * <ul>
 * <li>order: players (player number of each turn of the phase, in order), initiative ([team, last roll])</li>
 * <li>deploy: id, x, y, facing, elevation</li>
 * <li>move: id, path (start, then one [x, y, facing, elevation] per step), x, y, facing, elevation, proneBefore, prone,
 *     hullDown, mp, hexes, moveType, masc, supercharger, done. For units played on this computer also "sent": the steps
 *     as chosen (MegaMek's MoveStepType, such as GET_UP or FLEE), and their planned end. A row whose path has only the
 *     start is a unit that stayed where it was. The path ends where the unit is, x, y and facing, also after a fall.</li>
 * <li>action: kind (weapon, punch, kick, club, push, charge, dfa, spot, torsoTwist, flipArms, searchlight, findClub,
 *     unjam, repairWeaponMalfunction and so on), id. Attacks add targetType, target, the target's x and y, and tn, the
 *     target number this client works out ("impossible" and "automatic" are possible). Weapons add weapon (equipment
 *     number), name, mode, explicit ammunition under privateSeatsV1, and for aimed shots aim (location) and aimMode.</li>
 * <li>state: id, and those of prone, hullDown, shutdown, shutdownChosen, searchlight, destroyed, unconscious that
 *     changed outside a move</li>
 * <li>terrain: hexes that changed, as in session.json: [x, y, level, terrain], at the start of the phase after the change. A standing building,
 *     wall or bridge adds its construction factor and armor of that moment; the terrain has those it began with</li>
 * <li>end: finished, winningTeam, winningPlayer (neither in a draw). finished false: the recording
 *     ended first, because the player had no Mek left. noMeksLeft: the teams without a Mek. No such row: the recording stopped otherwise</li>
 * <li>removed: id, condition (MegaMek's IEntityRemovalConditions)</li>
 * <li>conditions: weather and the other planetary conditions, at the start and whenever one changes (names as in MegaMek's code)</li>
 * <li>minefields: fields, every publicly announced minefield as [x, y, kind, density, setting, player number], at
 *     the start if there are any and whenever that changes</li>
 * <li>mine: what MegaMek's report says of one: what (hit, found, swept, reduced, cleared, laid, evaded, damaged, accident), kind if the
 *     report names it, hex as printed there, id of the unit unless two have the same name. Its phase is the one in which this client was told</li>
 * </ul>
 * <p>New in v4. session.json: "conditions" when play began, "build" (tag: the release, or branch and commit of a candidate kit; core: the Core build) and
 * "bots", for each bot on this computer its player number, build, and for Queen and Council the SHA-256 of the program and the
 * settings that differ from the released ones (null: not known). Each unit of a frame: "crew" ([hits, unconscious] of each
 * member), "inCommand" (index of the one who pilots), that one's "gunnery" and "piloting", "elevation", "done" (has had its turn,
 * also if it stood still) and "breached" (locations). In a ZIP
 * a unit in a frame has only the fields that are not as in its view before. An End Phase row keeps its own round. turns.jsonl: {@link GameLogTurns}; included in local archives independently of upload size. "players": player number and team. Roster: a design with a name that no Mek of
 * MegaMek's has is "Custom Mek 1" and so on ({@link GameLogDesigns}); "design": the technical lines of its unit file. "designArmor" and "designInternal", as designed, in the order of
 * "armorLocs"; the ammunition at the start is in the first row of turns.jsonl.</p>
 * <p>Not in it: undisclosed dice, hits and damage per attack (changes and frames show the damage), the steps of a unit played on another
 * computer (its path is there), and mode changes of equipment other than a firing weapon's,
 * dodging.</p>
 */
public final class GameLogEvents extends GameListenerAdapter {
    // A bot has its own Game instance. Phase packets give the local clients the same match key.
    private static final Map<Game, java.util.UUID> keys = new java.util.WeakHashMap<>();
    private static final Map<Game, GameLogEvents> active = new java.util.IdentityHashMap<>();
    private static final java.util.Set<Game> loading = java.util.Collections.newSetFromMap(new java.util.WeakHashMap<>());
    private boolean extendedRoster;
    private final java.util.Set<Integer> known = new java.util.HashSet<>();
    private final Map<Integer, ObjectNode> sentMoves = new ConcurrentHashMap<>();
    private Runnable onLoad;
    private Game attached;
    private java.util.UUID match;

    // Without Core mines, a targeted reveal updates only the client's board. Keep
    // its identity for this client, never infer discovery from a general board update.
    private record Reveal(int player, Minefield field) {}
    private static final Map<Game, List<Reveal>> discoveries = new java.util.WeakHashMap<>();

    public static synchronized void mineNotice(Game game, Player local, Minefield field, boolean found) {
        if (field == null) {
            discoveries.remove(game);
            return;
        }
        if (local == null) return;
        var list = discoveries.computeIfAbsent(game, ignored -> new ArrayList<>());
        list.removeIf(r -> r.player() == local.getId() && field.equals(r.field()));
        if (found) list.add(new Reveal(local.getId(), field));
    }

    static synchronized Minefield observed(Game game, Player local, Minefield field) {
        for (var known : new ArrayList<>(local.getMinefields())) {
            if (field.equals(known)) return field.coreId() != 0 ? field : known;
        }
        for (var r : discoveries.getOrDefault(game, List.of())) {
            if (r.player() == local.getId() && field.equals(r.field())) return r.field();
        }
        return null;
    }

    public static synchronized void phase(Game game, Object id) {
        loading.remove(game);
        if (id instanceof String value) {
            try { keys.put(game, java.util.UUID.fromString(value)); }
            catch (IllegalArgumentException invalid) { keys.remove(game); }
        }
    }

    static synchronized java.util.UUID key(Game game) {
        return game == null ? null : keys.getOrDefault(game, game.uuid);
    }

    static synchronized boolean loading(Game game) {
        return loading.contains(game);
    }

    public static void beforeLoad(Game game) {
        GameLogEvents events;
        synchronized (GameLogEvents.class) {
            loading.add(game);
            discoveries.remove(game);
            events = active.get(game);
            keys.remove(game);
        }
        if (events != null) {
            try { events.onLoad.run(); } catch (Throwable failure) { events.failRecording(); }
        }
    }

    void attach(Game game, Runnable stop) {
        synchronized (GameLogEvents.class) {
            attached = game;
            match = key(game);
            onLoad = stop;
            active.put(game, this);
            BotDecisionLog.start(match);
        }
        game.getEntitiesVector().forEach(e -> known.add(e.getId()));
        game.getOutOfGameEntitiesVector().forEach(e -> known.add(e.getId()));
        rules = GameLogCapture.options(game);
        game.addGameListener(this);
    }

    void detach(Game game) {
        game.removeGameListener(this);
        attached = null;
        BlindFire.release(game, false);
        synchronized (GameLogEvents.class) {
            active.remove(game, this);
            BotDecisionLog.stop(match);
            match = null;
            sentMoves.clear();
        }
        turns.clear();
        known.clear();
        extendedRoster = false;
        rules = null;
        ordered = "";
        schedule = List.of();
        prompt = null;
        terrain = new String[0];
        begun = null;
        told = null;
        toldRound = toldLines = 0;
        conditions = null;
        minefields = GameLogCapture.JSON.createArrayNode();
        privateFields = GameLogCapture.JSON.createObjectNode();
        BotWire.release(game);
    }

    java.util.function.Function<Game, GameLogCapture.Seats> seats = game -> GameLogCapture.Seats.NONE;
    private final Consumer<ObjectNode> out;
    private String ordered = "";
    private List<Integer> schedule = List.of();
    private ObjectNode rules;
    private ObjectNode prompt;
    private int ordinal;

    private boolean local(Game game, Entity unit) {
        return unit != null && unit.getOwnerId() == seats.apply(game).viewer(game);
    }

    private void link(ObjectNode made) {
        if (made.has("questionV1")) {
            prompt = made;
            ordinal = 0;
            return;
        }
        if (prompt == null || !made.has("id") || !made.path("round").equals(prompt.path("round"))
              || !made.path("phase").equals(prompt.path("phase"))
              || !prompt.has("simultaneous_firing") && !made.path("turn").equals(prompt.path("turn"))) return;
        for (var id : prompt.path("eligibleV1")) if (id.equals(made.get("id"))) {
            made.put("questionV1", prompt.path("questionV1").asLong()).put("ordinalV1", ++ordinal);
            return;
        }
    }
    private final GameLogTurns turns = new GameLogTurns();
    private String[] terrain = new String[0];
    /** Called at the start of a report phase, with the game. */
    Consumer<Game> reportPhase = game -> {};
    Runnable failed = () -> {};
    private record Begun(GamePhase phase, int round) {}
    private volatile Begun begun;
    private Game told;
    private int toldRound;
    private int toldLines;
    private ObjectNode conditions;
    private ObjectNode privateFields = GameLogCapture.JSON.createObjectNode();
    private ArrayNode minefields = GameLogCapture.JSON.createArrayNode();
    /** Lines of MegaMek's report on mines, by message number. */
    private static final Map<Integer, String[]> MINE_LINES = Map.ofEntries(
        Map.entry(2120, new String[] {"found", ""}), Map.entry(2163, new String[] {"found", ""}),
        Map.entry(2150, new String[] {"hit", ""}), Map.entry(2155, new String[] {"hit", "inferno"}),
        Map.entry(2156, new String[] {"hit", "vibrabomb"}), Map.entry(2560, new String[] {"hit", "emp"}),
        Map.entry(2580, new String[] {"hit", "tripwire"}), Map.entry(2581, new String[] {"hit", "pitfall"}),
        Map.entry(2157, new String[] {"evaded", "vibrabomb"}), Map.entry(2160, new String[] {"damaged", "vibrabomb"}),
        Map.entry(2158, new String[] {"swept", ""}), Map.entry(2251, new String[] {"reduced", ""}),
        Map.entry(2252, new String[] {"cleared", ""}), Map.entry(2255, new String[] {"accident", ""}),
        Map.entry(3500, new String[] {"laid", "conventional"}), Map.entry(3505, new String[] {"laid", "vibrabomb"}),
        Map.entry(3510, new String[] {"laid", "active"}), Map.entry(3515, new String[] {"laid", "inferno"}),
        Map.entry(3516, new String[] {"laid", "emp"}));
    // Only the exact numeric D6 tooltip emitted by Report.add(Roll). No IDs, raw reports, HTML or names.
    private static final Pattern DICE = Pattern.compile(
          "<a href='#tooltip:Roll #\\d+ - range: \\[1,6\\], result: (\\d{1,3})"
          + "(?:, rolls: ([1-6](?:, [1-6]){1,99}))?(?: \\(Keep (\\d{1,2}) highest rolls\\))?'>(\\d{1,3})</a>");
    private static final Pattern HEX = Pattern.compile("hex (\\d{4,})(?!\\d)");

    /** MegaMek counts the round up while clients are still in the End Phase; what is seen then belongs to the round that ends. */
    int round(String phase, int now) {
        Begun last = begun;
        return last != null && last.phase() == GamePhase.END_REPORT && last.phase().name().equals(phase) ? last.round() : now;
    }

    GameLogEvents(Consumer<ObjectNode> out) {
        this.out = out;
    }

    /** Called when a player or bot on this computer sends a move. */
    public static synchronized void moveSent(Game game, int id, MovePath path) {
        if (path == null || active.isEmpty() || loading(game)) return;
        var key = key(game);
        for (var events : active.values()) {
            if (events.match != null && events.match.equals(key)) events.remember(id, path);
        }
    }

    private void remember(int id, MovePath path) {
        try {
            ObjectNode row = GameLogCapture.JSON.createObjectNode();
            ArrayNode steps = row.putArray("steps");
            boolean masc = false;
            boolean supercharger = false;
            for (MoveStep step : path.getStepVector()) {
                steps.add(step.getType().name());
                masc |= step.isUsingMASC();
                supercharger |= step.isUsingSupercharger();
            }
            Coords end = path.getFinalCoords();
            if (end != null) {
                row.put("x", end.getX()).put("y", end.getY());
            }
            row.put("facing", path.getFinalFacing()).put("mp", path.getMpUsed());
            row.put("moveType", path.getLastStepMovementType().name());
            row.put("masc", masc).put("supercharger", supercharger);
            sentMoves.put(id, row);
        } catch (Throwable ignored) {
            // Recording must never disturb play.
        }
    }

    private interface Row {
        ObjectNode make();
    }

    private void failRecording() {
        try { failed.run(); } catch (Throwable ignored) { /* No failure callback may interrupt play. */ }
    }

    private void write(Row row) {
        try {
            if (attached != null) GameLogCapture.checkPublic(attached);
            ObjectNode made = row.make();
            if (made != null) {
                link(made);
                made.put("round", round(made.path("phase").asText(), made.path("round").asInt()));
                BlindFire.after(attached, () -> {
                    try { out.accept(made); } catch (Throwable failure) { failRecording(); }
                });
            }
        } catch (Throwable failure) {
            failRecording();
        }
    }

    private void writeTurn(Row turn) {
        write(() -> {
            try {
                var row = turn.make();
                if (row != null && attached != null && "turn".equals(row.path("type").asText())) {
                    seats.apply(attached).capture(row);
                    // Old request builders only know the opening roster. Preserve later wire bases with
                    // the questions so those builders cannot encounter an unknown owner or lose a reference.
                    if (extendedRoster) row.put("type", "question").put("wireV1", true);
                }
                return row;
            } catch (IllegalArgumentException | LeagueSeat.Refusal unsupported) {
                return row(attached, "question").put("gapV1", "wire");
            }
        });
    }

    private static ObjectNode row(Game game, String type) {
        return GameLogCapture.JSON.createObjectNode().put("type", type).put("round", game.getCurrentRound())
            .put("phase", game.getPhase().name()).put("turn", game.getTurnIndex());
    }

    @Override
    public void gamePhaseChange(GamePhaseChangeEvent event) {
        try {
            phaseChanged(event);
        } catch (Throwable failure) {
            failRecording();
        }
    }

    private void phaseChanged(GamePhaseChangeEvent event) {
        if (event.getOldPhase() != null && event.getOldPhase().isFiring() && event.getSource() instanceof Game g)
            BlindFire.release(g, BlindFire.resolved(event.getNewPhase()));
        ordered = "";
        schedule = List.of();
        prompt = null;
        begun = event.getSource() instanceof Game game ? new Begun(event.getNewPhase(), game.getCurrentRound()) : null;
        surroundings(event.getSource());
        if (event.getSource() instanceof Game game) {
            settings(game);
            write(() -> terrain(game));
            if (event.getNewPhase() == GamePhase.END_REPORT) {
                writeTurn(() -> turns.end(game, row(game, "turn")));
            }
            if (event.getNewPhase().isReport()) {
                reportPhase.accept(game);
            }
        }
    }

    /** Who won, as MegaMek has it: the winning team, or the player if there are no teams; neither in a draw. */
    @Override
    public void gameEnd(GameEndEvent event) {
        write(() -> {
            if (!(event.getSource() instanceof Game game)) {
                return null;
            }
            ObjectNode row = row(game, "end").put("finished", true);
            if (game.getVictoryTeam() != Player.TEAM_NONE) {
                row.put("winningTeam", game.getVictoryTeam());
            }
            if (game.getVictoryPlayerId() != Player.PLAYER_NONE) {
                row.put("winningPlayer", game.getVictoryPlayerId());
            }
            return row;
        });
    }

    /** The recording ends before MegaMek says who won: which teams have no Mek left. */
    ObjectNode unfinished(Game game) {
        ObjectNode row = row(game, "end").put("finished", false);
        ArrayNode none = row.putArray("noMeksLeft");
        game.getPlayersList().stream().filter(p -> p.getTeam() > Player.TEAM_NONE).map(Player::getTeam).distinct().sorted()
            .filter(team -> game.getEntitiesVector().stream().noneMatch(e -> GameLogCapture.side(e) == team
                  && !(e instanceof megamek.common.units.EjectedCrew) && GameLogCapture.alive(e))).forEach(none::add);
        return none.isEmpty() ? null : row;
    }

    /** What damage has left of a structure, as [construction factor, armor], or null where none stands. */
    private static int[] standing(Board board, Coords at) {
        var building = board.getBuildingAt(at);
        return building == null ? null : new int[] {building.getCurrentCF(at), building.getArmor(at)};
    }

    /** Hexes that are not as they were, as [x, y, level, terrain] and what is left of a structure, or null. The first call only looks. */
    private ObjectNode terrain(Game game) {
        var board = game.getBoard();
        int width = board.getWidth();
        String[] now = new String[width * board.getHeight()];
        ObjectNode row = row(game, "terrain");
        ArrayNode hexes = row.putArray("hexes");
        for (int i = 0; i < now.length; i++) {
            var hex = board.getHex(i % width, i / width);
            int[] left = hex == null ? null : standing(board, new Coords(i % width, i / width));
            now[i] = hex == null ? "" : hex.getLevel() + "/" + GameLogCapture.formatTerrain(hex) + (left == null ? "" : "/" + left[0] + "/" + left[1]);
            if (hex != null && terrain.length == now.length && !now[i].equals(terrain[i])) {
                var changed = hexes.addArray().add(i % width).add(i / width).add(hex.getLevel()).add(GameLogCapture.formatTerrain(hex));
                if (left != null) {
                    changed.add(left[0]).add(left[1]);
                }
            }
        }
        terrain = now;
        return hexes.isEmpty() ? null : row;
    }

    private void settings(Game game) {
        write(() -> {
            var now = GameLogCapture.options(game);
            var before = rules;
            rules = now;
            if (before == null || before.equals(now)) return null;
            return row(game, "conditions").set("optionsV1", now);
        });
    }

    @Override
    public void gameSettingsChange(GameSettingsChangeEvent event) {
        if (attached != null && !loading(attached)) settings(attached);
        surroundings(event.getSource());
    }

    @Override
    public void gameBoardChanged(GameBoardChangeEvent event) {
        surroundings(event.getSource());
    }

    /** Conditions and minefields if they changed, and new lines of the report on mines. */
    private synchronized void surroundings(Object source) {
        try {
            // The client names itself as the source of some board changes.
            Game game = source instanceof Game g ? g : source instanceof Client client ? client.getGame() : null;
            if (game == null) {
                return;
            }
            if (game != told || game.getCurrentRound() < toldRound) {
                told = game;
                toldRound = game.getCurrentRound();
                toldLines = 0;
                conditions = null;
                turns.clear();
                terrain = new String[0];
                minefields = GameLogCapture.JSON.createArrayNode();
                privateFields = GameLogCapture.JSON.createObjectNode();
            }
            ObjectNode weather = GameLogCapture.conditions(game);
            if (!weather.equals(conditions)) {
                conditions = weather;
                write(() -> row(game, "conditions").setAll(weather));
            }
            ArrayNode mines = GameLogCapture.minefields(game);
            ObjectNode observed = seats.apply(game).snapshot(false);
            if (!mines.equals(minefields) || !observed.equals(privateFields)) {
                minefields = mines;
                privateFields = observed;
                var changed = row(game, "minefields");
                changed.set("fields", mines);
                if (!observed.isEmpty()) changed.set("privateSeatsV1", observed);
                write(() -> changed);
            }
            for (; toldRound <= game.getCurrentRound(); toldRound++, toldLines = 0) {
                List<Report> lines = game.getReports(toldRound);
                for (; lines != null && toldLines < lines.size(); toldLines++) {
                    Report line = lines.get(toldLines);
                    if (line != null && line.dataCount() > 0 && !BlindFire.privatePhase(game)) {
                        int at = toldRound;
                        write(() -> rolls(game, line, at));
                    }
                    // A discovery or a placement report can be private. Report.type is transient.
                    // Record public fields via the snapshot above. Keep actual strikes as events.
                    if (MINE_LINES.containsKey(line.messageId) && "hit".equals(MINE_LINES.get(line.messageId)[0])) {
                        int round = toldRound;
                        write(() -> mine(game, line).put("round", round));
                    }
                }
                if (toldRound == game.getCurrentRound()) {
                    break;
                }
            }
        } catch (Throwable failure) {
            failRecording();
        }
    }

    static ObjectNode rolls(Game game, Report report, int round) {
        String text;
        try { text = new Report(report).text(); }
        catch (RuntimeException unavailable) { return null; }
        var match = DICE.matcher(text);
        ObjectNode row = null;
        while (match.find()) {
            if (!match.group(1).equals(match.group(4))) continue;
            int total = Integer.parseInt(match.group(1));
            String[] faces = match.group(2) == null ? new String[]{match.group(1)} : match.group(2).split(", ");
            int keep = match.group(3) == null ? faces.length : Integer.parseInt(match.group(3));
            if (keep < 1 || keep > faces.length || total < keep || total > 6 * keep) continue;
            if (row == null) row = row(game, "roll").put("round", round).put("reportV1", report.messageId);
            var dice = row.withArray("diceV1").addObject().put("total", total).put("keep", keep).putArray("faces");
            for (String face : faces) dice.add(Integer.parseInt(face));
        }
        return row;
    }

    private static ObjectNode mine(Game game, Report line) {
        String[] what = MINE_LINES.get(line.messageId);
        ObjectNode row = row(game, "mine").put("what", what[0]);
        if (!what[1].isEmpty()) {
            row.put("kind", what[1]);
        }
        String text = line.text().replaceAll("<[^>]*>", "");
        var hex = HEX.matcher(text);
        if (hex.find()) {
            row.put("hex", hex.group(1));
        }
        List<Entity> named = new ArrayList<>(game.getEntitiesVector());
        named.addAll(java.util.Collections.list(game.getOutOfGameEntitiesVector().elements()));
        named.removeIf(unit -> !text.contains(unit.getShortName()));
        int longest = named.stream().mapToInt(unit -> unit.getShortName().length()).max().orElse(0);
        named.removeIf(unit -> unit.getShortName().length() < longest);  // "Puma Prime" is part of "Puma Prime #2"
        if (named.size() == 1) {
            row.put("id", named.get(0).getId());
        }
        return row;
    }

    /** The order of turns in this phase, by player number, and the initiative rolls. */
    @Override
    public void gameTurnChange(GameTurnChangeEvent event) {
        if (event.getSource() instanceof Game game) turnAt(game);
    }

    void turnAt(Game game) {
        write(() -> {
            surroundings(game);
            int viewer = BlindFire.privatePhase(game) ? seats.apply(game).viewer(game) : Player.PLAYER_NONE;
            writeTurn(() -> turns.turn(game, row(game, "turn"), viewer));
            if (BlindFire.privatePhase(game)) return null;
            String key = game.getCurrentRound() + "/" + game.getPhase();
            var now = game.getTurnsList().stream().map(t -> t.playerId()).toList();
            if ((key.equals(ordered) && now.equals(schedule)) || now.isEmpty()) return null;
            ordered = key;
            schedule = now;
            ObjectNode row = row(game, "order");
            ArrayNode players = row.putArray("players");
            schedule.forEach(players::add);
            ArrayNode initiative = row.putArray("initiative");
            for (Team team : game.getTeams()) {
                var roll = team.getInitiative();
                if (roll != null && roll.size() > 0) {
                    initiative.addArray().add(team.getId()).add(roll.getRoll(roll.size() - 1));
                    var record = row.withArray("initiativeV1").addObject().put("team", team.getId());
                    var members = record.putArray("players");
                    for (var p : team.players()) members.add(p.getId());
                    var rolls = record.putArray("totals");
                    for (int i = 0; i < roll.size(); i++) rolls.add(roll.getRoll(i));
                }
            }
            return row;
        });
    }

    @Override
    public void gameEntityNew(megamek.common.event.entity.GameEntityNewEvent event) {
        Game game = attached;
        if (game == null || loading(game) || BlindFire.privatePhase(game)) return;
        write(() -> {
            ObjectNode added = null;
            var local = seats.apply(game).viewer(game);
            var player = game.getPlayer(local);
            Map<Integer, String> labels = null;
            for (var e : event.GetEntities()) {
                if (e instanceof megamek.common.units.EjectedCrew || !known.add(e.getId())) continue;
                extendedRoster = true;
                if (labels == null) labels = GameLogDesigns.labels(game);
                if (added == null) added = row(game, "state").put("id", e.getId());
                var entry = added.withArray("rosterV1").addObject();
                GameLogCapture.describeUnit(entry, game, e, known.size() - 1,
                      player == null ? -1 : GameLogCapture.sideOf(player), Map.of(), local, labels, null);
                entry.put("team", e.getOwner() == null ? Player.TEAM_NONE : e.getOwner().getTeam());
            }
            return added;
        });
    }

    @Override
    public void gameEntityChange(GameEntityChangeEvent event) {
        write(() -> {
            Entity now = event.getEntity(), before = event.getOldEntity();
            if (now == null || before == null || now == before || now.getGame() == null) return null;
            Game game = now.getGame();
            if (BlindFire.privatePhase(game) && !local(game, now)) return null;
            var result = change(now, before, event.getMovePath());
            var delta = changes(before, now);
            if (!delta.isEmpty()) {
                if (result == null) result = row(game, "state").put("id", now.getId());
                result.set("changeV1", delta);
            }
            return result;
        });
    }

    /** Only changes in two successive client entities. No report strings or attribution to a particular hit. */
    private static ObjectNode changes(Entity before, Entity now) {
        var delta = GameLogCapture.JSON.createObjectNode();
        for (int i = 0; i < Math.min(before.locations(), now.locations()); i++) {
            if (before.getArmor(i) != now.getArmor(i) || before.getInternal(i) != now.getInternal(i)
                  || before.getArmor(i, true) != now.getArmor(i, true)
                  || before.getLocationStatus(i) != now.getLocationStatus(i))
                delta.withArray("locations").addArray().add(i).add(before.getArmor(i)).add(now.getArmor(i))
                    .add(before.getInternal(i)).add(now.getInternal(i)).add(before.getArmor(i, true))
                    .add(now.getArmor(i, true)).add(before.getLocationStatus(i)).add(now.getLocationStatus(i));
            int slots = Math.min(before.getNumberOfCriticalSlots(i), now.getNumberOfCriticalSlots(i));
            for (int k = 0; k < slots; k++) {
                var a = before.getCritical(i, k);
                var b = now.getCritical(i, k);
                if (a != null && b != null && (a.isDamaged() != b.isDamaged() || a.isDestroyed() != b.isDestroyed()))
                    delta.withArray("slots").addArray().add(i).add(k).add(a.isDamaged()).add(b.isDamaged())
                        .add(a.isDestroyed()).add(b.isDestroyed());
            }
        }
        if (before.getHeat() != now.getHeat()) delta.putArray("heat").add(before.getHeat()).add(now.getHeat());
        if (before.getTransportId() != now.getTransportId())
            delta.putArray("carrier").add(before.getTransportId()).add(now.getTransportId());
        if (before.getOwnerId() != now.getOwnerId()) delta.putArray("owner").add(before.getOwnerId()).add(now.getOwnerId());
        if (before.getCrew() != null && now.getCrew() != null) {
            var a = before.getCrew();
            var b = now.getCrew();
            for (int i = 0; i < Math.min(a.getSlotCount(), b.getSlotCount()); i++)
                if (a.getHits(i) != b.getHits(i) || a.isUnconscious(i) != b.isUnconscious(i))
                    delta.withArray("crew").addArray().add(i).add(a.getHits(i)).add(b.getHits(i))
                        .add(a.isUnconscious(i)).add(b.isUnconscious(i));
        }
        for (int i = 0; i < Math.min(before.getEquipment().size(), now.getEquipment().size()); i++) {
            var a = before.getEquipment(i);
            var b = now.getEquipment(i);
            if (a == null || b == null) continue;
            if (a.isJammed() != b.isJammed() || a.isDestroyed() != b.isDestroyed()
                  || a.getUsableShotsLeft() != b.getUsableShotsLeft() || !a.curMode().equals(b.curMode()))
                delta.withArray("gear").addArray().add(i).add(a.isJammed()).add(b.isJammed())
                    .add(a.isDestroyed()).add(b.isDestroyed()).add(a.getUsableShotsLeft()).add(b.getUsableShotsLeft())
                    .add(a.curMode().getName()).add(b.curMode().getName());
        }
        if (!java.util.Objects.equals(before.getPosition(), now.getPosition()) || before.getFacing() != now.getFacing()
              || before.getElevation() != now.getElevation()) {
            place(delta.putObject("from"), before);
            place(delta.putObject("to"), now);
        }
        return delta;
    }

    /** A unit left the game. "condition" is MegaMek's IEntityRemovalConditions number. */
    @Override
    public void gameEntityRemove(GameEntityRemoveEvent event) {
        write(() -> event.getSource() instanceof Game game && event.getEntity() != null
            ? row(game, "removed").put("id", event.getEntity().getId()).put("condition", event.getEntity().getRemovalCondition())
            : null);
    }

    private ObjectNode change(Entity now, Entity before, Vector<UnitLocation> path) {
        Game game = now.getGame();
        if (!before.isDeployed() && now.isDeployed() && now.getPosition() != null) {
            return place(row(game, "deploy").put("id", now.getId()), now);
        }
        boolean walked = path != null && !path.isEmpty();
        // The last two: a Mek that tried to stand up and fell back has not moved and may go on.
        if (game.getPhase().isMovement() && (walked || (now.isDone() && !before.isDone()) || now.mpUsed > before.mpUsed || sentMoves.containsKey(now.getId()))) {
            ObjectNode row = row(game, "move").put("id", now.getId());
            ArrayNode hexes = row.putArray("path");
            if (before.getPosition() != null) {
                hexes.addArray().add(before.getPosition().getX()).add(before.getPosition().getY())
                    .add(before.getFacing()).add(before.getElevation());
            }
            if (walked) {
                for (UnitLocation at : path) {
                    if (at.coords() != null) {
                        hexes.addArray().add(at.coords().getX()).add(at.coords().getY()).add(at.facing()).add(at.elevation());
                    }
                }
            }
            place(row, now);
            int[][] steps = new int[hexes.size()][];
            for (int i = 0; i < steps.length; i++) {
                steps[i] = new int[] {hexes.get(i).get(0).asInt(), hexes.get(i).get(1).asInt(), hexes.get(i).get(2).asInt()};
            }
            turns.moved(now.getId(), steps, now.getPosition());
            // MegaMek's path misses the step in which a unit falls, and the facing it falls to.
            int[] end = steps.length == 0 ? null : steps[steps.length - 1];
            if (end != null && now.getPosition() != null && (end[0] != now.getPosition().getX() || end[1] != now.getPosition().getY() || end[2] != now.getFacing())) {
                hexes.addArray().add(now.getPosition().getX()).add(now.getPosition().getY()).add(now.getFacing()).add(now.getElevation());
            }
            row.put("proneBefore", before.isProne()).put("prone", now.isProne()).put("hullDown", now.isHullDown())
                .put("mp", now.mpUsed).put("hexes", now.delta_distance)
                .put("moveType", now.moved == null ? "MOVE_NONE" : now.moved.name())
                .put("masc", now.isMASCUsed()).put("supercharger", now.isSuperchargerUsed()).put("done", now.isDone());
            ObjectNode sent = sentMoves.remove(now.getId());
            if (sent != null) {
                row.set("sent", sent);
            }
            return row;
        }
        ObjectNode row = row(game, "state").put("id", now.getId());
        int size = row.size();
        changed(row, "prone", before.isProne(), now.isProne());
        changed(row, "hullDown", before.isHullDown(), now.isHullDown());
        changed(row, "shutdown", before.isShutDown(), now.isShutDown());
        changed(row, "shutdownChosen", before.isManualShutdown(), now.isManualShutdown());
        changed(row, "searchlight", before.isUsingSearchlight(), now.isUsingSearchlight());
        changed(row, "destroyed", before.isDestroyed() || before.isDoomed(), now.isDestroyed() || now.isDoomed());
        if (now.getCrew() != null && before.getCrew() != null) {
            changed(row, "unconscious", before.getCrew().isUnconscious(), now.getCrew().isUnconscious());
        }
        return row.size() == size ? null : row;
    }

    private static ObjectNode place(ObjectNode row, Entity unit) {
        if (unit.getPosition() != null) {
            row.put("x", unit.getPosition().getX()).put("y", unit.getPosition().getY());
        }
        return row.put("facing", unit.getFacing()).put("elevation", unit.getElevation());
    }

    private static void changed(ObjectNode row, String name, boolean before, boolean now) {
        if (before != now) {
            row.put(name, now);
        }
    }

    @Override
    public void gameNewAction(GameNewActionEvent event) {
        write(() -> event.getSource() instanceof Game game ? action(game, event.getAction()) : null);
    }

    static boolean artillery(Game game, EntityAction action) {
        if (action instanceof megamek.common.actions.ArtilleryAttackAction) return true;
        if (action instanceof SpotAction spot) return spot.getTargetType() != megamek.common.units.Targetable.TYPE_ENTITY;
        if (!(action instanceof WeaponAttackAction shot)) return false;
        var unit = game.getEntity(shot.getEntityId());
        return shot.getTargetType() == megamek.common.units.Targetable.TYPE_HEX_ARTILLERY
              || unit != null && Wire6.cannon(unit.getEquipment(shot.getWeaponId()));
    }

    static boolean hasArtillery(Game game) {
        return java.util.Collections.list(game.getActions()).stream().anyMatch(a -> artillery(game, a));
    }

    private ObjectNode action(Game game, EntityAction action) {
        if (action == null) {
            return null;
        }
        String kind = action.getClass().getSimpleName().replaceAll("(Attack)?Action$", "");
        ObjectNode row = row(game, "action")
            .put("kind", kind.substring(0, 1).toLowerCase(Locale.ROOT) + kind.substring(1)).put("id", action.getEntityId());
        Entity unit = game.getEntity(action.getEntityId());
        boolean privateAim = artillery(game, action);
        if (BlindFire.privatePhase(game) && !local(game, unit)) {
            // sendCurrentInfo may replay another seat's unresolved actions. No targets, guns, bins or poses.
            // The established public artillery announcement and spot marker have no solution.
            if (privateAim && (action instanceof megamek.common.actions.ArtilleryAttackAction || action instanceof SpotAction))
                return row;
            return null;
        }
        if (!privateAim && action instanceof AbstractAttackAction attack) {
            target(row, attack.getTargetType(), attack.getTargetId(), attack.getTarget(game));
        } else if (!privateAim && action instanceof SpotAction spot) {
            target(row, spot.getTargetType(), spot.getTargetId(), spot.getTarget(game));
        }
        if (action instanceof WeaponAttackAction shot && unit != null) {
            weapon(row, unit, shot);
            if (row.has("ammo")) {
                var seat = seats.apply(game).owner(row, unit);
                var ammo = row.remove("ammo");
                var name = row.remove("ammoName");
                if (seat != null) {
                    seat.set("ammo", ammo);
                    seat.set("ammoName", name);
                }
            }
            if (Wire6.artilleryEnabled()) {
                var mount = unit.getEquipment(shot.getWeaponId());
                if (Wire6.cannon(mount) || shot instanceof megamek.common.actions.ArtilleryAttackAction
                      && mount != null && mount.getType() instanceof megamek.common.weapons.artillery.ArrowIV) {
                    row.put("artilleryVersion", 1);
                    var aim = shot.getTarget(game);
                    if (aim != null) {
                        row.put("spotter", BotWire.namedSpotter(unit, aim));
                        if (!Wire6.cannon(mount) && unit.getPosition() != null && aim.getPosition() != null) {
                            row.put("due", game.getCurrentRound() + (unit.getPosition().distance(aim.getPosition()) >= 18 ? 1 : 0));
                        }
                    }
                }
            }
        } else if (Wire6.artilleryEnabled() && action.getClass().getName().endsWith("ArtilleryAttackAction$Notice")) {
            // The opposing log receives only the announcement, never the launch solution.
            row.put("artilleryVersion", 1).put("due", game.getCurrentRound() + 1)
                  .put("weapon", (int) Wire6.flight(action, "mount"))
                  .put("payload", (String) Wire6.flight(action, "payload"));
        } else if (action instanceof PunchAttackAction punch) {
            row.put("limb", side(punch.getArm()));
        } else if (action instanceof KickAttackAction kick) {
            row.put("limb", side(kick.getLeg()));
        } else if (action instanceof ClubAttackAction club && club.getClub() != null) {
            row.put("name", club.getClub().getType().getShortName()).put("twoHanded", club.isZweihandering());
        } else if (action instanceof TorsoTwistAction twist) {
            row.put("facing", twist.getFacing());
        } else if (action instanceof FlipArmsAction flip) {
            row.put("flipped", flip.getIsFlipped());
        } else if (action instanceof RepairWeaponMalfunctionAction repair) {
            row.put("weapon", repair.getWeaponId());
        }
        if (!privateAim && !BlindFire.privatePhase(game)) targetNumber(row, game, action);
        return row;
    }

    private static void target(ObjectNode row, int type, int id, megamek.common.units.Targetable target) {
        row.put("targetType", type).put("target", id);
        if (type == megamek.common.units.Targetable.TYPE_HEX_IGNITE) {
            row.put("targetKind", "igniteHex");
        }
        if (target != null && target.getPosition() != null) {
            row.put("x", target.getPosition().getX()).put("y", target.getPosition().getY());
        }
    }

    private static void weapon(ObjectNode row, Entity unit, WeaponAttackAction shot) {
        row.put("weapon", shot.getWeaponId());
        Mounted<?> weapon = unit.getEquipment(shot.getWeaponId());
        if (weapon != null) {
            row.put("name", weapon.getType().getShortName());
            if (weapon.getModesCount() > 0 && !weapon.curMode().getName().isBlank()) {
                row.put("mode", weapon.curMode().getName());
            }
            Mounted<?> ammo = shot.getAmmoId() >= 0 ? unit.getEquipment(shot.getAmmoId()) : null;
            if (ammo instanceof AmmoMounted
                  && !(Wire6.artilleryEnabled() && Wire6.cannon(weapon) && shot.getAmmoId() < 0)) {
                row.put("ammo", unit.getEquipmentNum(ammo)).put("ammoName", ammo.getType().getShortName());
            }
        }
        if (shot.getAimingMode() != null && shot.getAimingMode() != AimingMode.NONE) {
            row.put("aim", shot.getAimedLocation()).put("aimMode", shot.getAimingMode().name());
        }
    }

    private static String side(int limb) {
        return switch (limb) {
            case 0 -> "both";
            case 1 -> "left";
            case 2 -> "right";
            case 3 -> "leftRear";
            case 4 -> "rightRear";
            default -> Integer.toString(limb);
        };
    }

    /** The target number as this client works it out when the attack is declared. */
    private static void targetNumber(ObjectNode row, Game game, EntityAction action) {
        try {
            if (action.getClass().getMethod("toHit", Game.class).invoke(action, game) instanceof ToHitData hit) {
                int value = hit.getValue();
                if (value == ToHitData.IMPOSSIBLE || value == ToHitData.AUTOMATIC_FAIL) {
                    row.put("tn", "impossible");
                } else if (value == ToHitData.AUTOMATIC_SUCCESS) {
                    row.put("tn", "automatic");
                } else {
                    row.put("tn", value);
                }
            }
        } catch (ReflectiveOperationException | RuntimeException unknown) {
            // Not an attack, or not worked out here.
        }
    }
}
