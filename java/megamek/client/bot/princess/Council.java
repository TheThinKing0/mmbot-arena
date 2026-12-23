package megamek.client.bot.princess;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Comparator;
import java.util.List;
import megamek.common.game.Game;
import megamek.common.options.OptionsConstants;
import megamek.common.units.Entity;

/** The public state at the start of movement. */
public final class Council {
    private Council() {}
    private static final String SEED = "61565";
    private static final int OWNER = 2;
    private static final class Opening {
        final Game host;
        final int round;
        final Path session;
        final String body;
        final List<Integer> turns;
        volatile int first = -1;
        Game client;
        Opening(Game game) throws Exception {
            host = game;
            round = game.getCurrentRound();
            session = session();
            turns = schedule(game);
            body = snapshot(game, true, 0);
        }
    }
    private static volatile Opening opening;
    private static volatile String missing = "no round opening";

    static boolean enabled() {
        return "v4".equals(System.getProperty("queen.live.policy"))
              && !System.getProperty("queen.live.council", "").isBlank();
    }
    private static Path session() throws Exception {
        String path = System.getProperty("queen.session", "");
        if (path.isBlank()) throw new IllegalStateException("no Council session");
        return Path.of(path).toRealPath();
    }
    private static List<Integer> schedule(Game g) {
        var turns = g.getTurnsList().stream().map(t -> t.playerId()).toList();
        if (turns.isEmpty() || turns.stream().anyMatch(id -> id != 1 && id != OWNER))
            throw new IllegalStateException("unsupported Council turn schedule");
        return turns;
    }
    private static String snapshot(Game g, boolean start, int index) {
        if (!g.getPhase().isMovement() || g.getPhase().isSimultaneous(g)
              || !OptionsConstants.RULES_CORE.equals(g.getOptions().stringOption(OptionsConstants.RULES_SYSTEM))
              || g.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND))
            throw new IllegalStateException("requires public Core movement");
        var units = g.getEntitiesVector().stream()
              .filter(u -> !u.isDestroyed() && !u.isDoomed() && !u.getCrew().isDead())
              .sorted(Comparator.comparingInt(Entity::getId)).toList();
        var anchor = units.stream().filter(u -> u.getOwnerId() == OWNER).findFirst().orElseThrow();
        var packet = LiveBot.boardSnapshot(g, anchor, "council");
        // The first unit to act is not known before movement.
        int end = packet.indexOf("\n");
        packet.replace(0, end, "\t" + g.getBoard(anchor).getWidth() + "\t" + g.getBoard(anchor).getHeight());
        for (Entity u : units) {
            if ((u.getOwnerId()!=1 && u.getOwnerId()!=OWNER) || (start && (u.isDone() || u.mpUsed!=0)))
                throw new IllegalStateException("unsupported or late opening");
            LiveBot.unit(packet, u, anchor);
        }
        var turns = schedule(g);
        if (index + 1 < turns.size()) {
            packet.append("SLOTS");
            for (int k=index+1; k<turns.size(); k++) packet.append('\t').append(turns.get(k)==OWNER ? 0 : 1);
            packet.append('\n');
        }
        return packet.append("END\n").toString();
    }
    public static synchronized void capture(Game g) {
        if (!enabled()) return;
        opening = null;
        try {
            if (g.getTurnIndex()>0) throw new IllegalStateException("late capture");
            opening = new Opening(g);
        } catch (Exception e) {
            missing = e.toString();
        }
    }
    public static synchronized void moved(Game g, int id) {
        if (!enabled()) return;
        Opening o = opening;
        if (o == null || o.first >= 0 || o.host != g || o.round != g.getCurrentRound()
              || g.getTurnIndex()!=0 || !g.getPhase().isMovement()) return;
        var unit = g.getEntity(id);
        if (unit!=null && unit.getOwnerId()==o.turns.getFirst()) o.first = id;
    }
    private static String header(Opening o, int actor) {
        return "LIVE1\tcouncil\t" + o.round + "\t" + actor;
    }
    static String ask(Game g, Entity actor) throws Exception {
        Opening o = opening;
        if (o == null) throw new IllegalStateException(missing);
        int index = g.getTurnIndex();
        if (!o.session.equals(session()) || actor.getOwnerId()!=OWNER || o.round!=g.getCurrentRound()
              || index < 0 || !o.turns.equals(schedule(g)) || o.turns.get(index)!=OWNER)
            throw new IllegalStateException("Council opening mismatch");
        synchronized (o) {
            if (o.client==null) o.client=g;
            if (o.client!=g) throw new IllegalStateException("changed Council client");
        }
        String body = snapshot(g,false,index);
        String current = header(o,actor.getId())+body;
        String exe = System.getProperty("queen.live.council");
        String answer;
        if (index==0) {
            if (!body.equals(o.body)) throw new IllegalStateException("opening changed");
            answer = LiveBot.ask(exe,current,SEED);
        } else {
            if (o.first<0) throw new IllegalStateException("first mover not observed");
            Path start = Files.createTempFile(o.session,"council-open-",".tsv");
            try {
                Files.writeString(start,header(o,o.first)+o.body);
                answer = LiveBot.ask(exe,current,SEED,"--start",start.toString());
            } finally {
                Files.deleteIfExists(start);
            }
        }
        if (o!=opening || index!=g.getTurnIndex() || g.getCurrentRound()!=o.round || !o.session.equals(session())
              || !body.equals(snapshot(g,false,index))) throw new IllegalStateException("stale Council reply");
        return answer;
    }
}
