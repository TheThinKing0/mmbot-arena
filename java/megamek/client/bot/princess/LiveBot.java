package megamek.client.bot.princess;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.Set;
import java.util.StringJoiner;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.FutureTask;

import megamek.common.Hex;
import megamek.client.bot.PhysicalOption;
import megamek.common.enums.MoveStepType;
import megamek.common.game.Game;
import megamek.common.moves.MovePath;
import megamek.common.options.OptionsConstants;
import megamek.common.rules.core.CoreRulesManager;
import megamek.common.units.BipedMek;
import megamek.common.units.Entity;
import megamek.common.units.EntityMovementType;
import megamek.common.units.Mek;
import megamek.common.units.Terrains;

/** Asks the bot program for a movement, firing or physical decision. */
public final class LiveBot {
    private LiveBot() {}
    private static final int[] LOC = { Mek.LOC_HEAD, Mek.LOC_CENTER_TORSO, Mek.LOC_LEFT_TORSO,
        Mek.LOC_RIGHT_TORSO, Mek.LOC_LEFT_ARM, Mek.LOC_RIGHT_ARM, Mek.LOC_LEFT_LEG, Mek.LOC_RIGHT_LEG };
    private static final Set<String> POLICIES = Set.of("queen", "princess", "legacy", "v4");
    private static void require(boolean condition, String reason) {
        if (!condition) throw new IllegalArgumentException(reason);
    }
    private static int bit(boolean value) { return value ? 1 : 0; }
    private static int mode(EntityMovementType movement) {
        return switch (movement) {
            case MOVE_NONE -> 0;
            case MOVE_WALK -> 1;
            case MOVE_RUN -> 2;
            case MOVE_JUMP -> 3;
            default -> throw new IllegalArgumentException("movement " + movement);
        };
    }
    private static int level(Hex h, int type) {
        return h.containsTerrain(type) ? h.terrainLevel(type) : 0;
    }
    static void unit(StringBuilder b, Entity m, Entity actor) {
        require(m instanceof BipedMek && m.getBoardId() == actor.getBoardId() && !m.isAirborne()
                && m.isDeployed() && m.getPosition() != null && !m.isOffBoard(), "unsupported unit " + m.getId());
        String name = m.getShortNameRaw();
        require(!name.isBlank() && name.chars().noneMatch(Character::isISOControl), "unit name");
        StringJoiner armor = new StringJoiner(","), internal = new StringJoiner(",");
        StringJoiner crit = new StringJoiner(","), ammo = new StringJoiner(",");
        boolean damaged = false;
        for (int loc : LOC) {
            armor.add(Integer.toString(Math.max(0, m.getArmor(loc))));
            internal.add(Integer.toString(Math.max(0, m.getInternal(loc))));
            int mask = 0;
            for (int i = 0; i < m.getNumberOfCriticalSlots(loc); i++) {
                var slot = m.getCritical(loc, i);
                if (slot != null && slot.isDamaged()) mask |= 1 << i;
            }
            damaged |= mask != 0;
            crit.add(Integer.toString(mask));
        }
        for (int i = 1; i <= 3; i++) armor.add(Integer.toString(Math.max(0, m.getArmor(LOC[i], true))));
        for (var bin : m.getAmmo()) ammo.add(Integer.toString(bin.getUsableShotsLeft()));
        var pilot = m.getCrew();
        b.append("UNIT\t").append(m.getId()).append('\t').append(bit(actor.isEnemyOf(m))).append('\t')
         .append(name).append('\t').append(m.getPosition().getX()).append('\t').append(m.getPosition().getY())
         .append('\t').append(m.getFacing()).append('\t').append(pilot.getGunnery()).append('\t')
         .append(pilot.getPiloting()).append('\t').append(m.heat).append('\t').append(bit(m.isProne()))
         .append('\t').append(bit(m.isShutDown())).append('\t').append(bit(pilot.isUnconscious())).append('\t')
         .append(pilot.getHits()).append('\t').append(bit(m.isDone())).append('\t').append(mode(m.moved))
         .append('\t').append(m.delta_distance).append('\t').append(m.mpUsed).append('\t').append(armor)
         .append('\t').append(internal).append('\t').append(m.getWalkMP()).append('\t').append(m.getRunMP())
         .append('\t').append(m.getJumpMP()).append('\t').append(bit(damaged)).append('\t')
         .append(ammo.length() == 0 ? "-" : ammo.toString()).append('\t').append(crit).append('\n');
    }

    static String snapshot(Game g, Entity actor, String policy) {
        require(POLICIES.contains(policy), "unknown policy");
        require(OptionsConstants.RULES_CORE.equals(g.getOptions().stringOption(OptionsConstants.RULES_SYSTEM))
                && Game.rulesManager != null && Game.rulesManager.getClass() == CoreRulesManager.class
                && !g.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND), "requires open Core");
        require(g.getPhase().isMovement() && g.getTurn() != null && g.getTurn().isValid(actor.getOwnerId(), actor, g)
                && actor.isDeployed() && !actor.isDone() && actor.getPosition() != null
                && actor.mpUsed == 0 && !actor.isImmobile(), "deployment, interruption or inactive actor");
        StringBuilder b = boardSnapshot(g, actor, policy);
        for (Entity m : g.getEntitiesVector()) {
            if (m.isDestroyed() || m.isDoomed() || m.getCrew().isDead()) continue;
            unit(b, m, actor);
        }
        // Sides only: which units act later is not known yet.
        var turns = g.getTurnsList();
        if ("v4".equals(policy) && g.getTurnIndex() + 1 < turns.size()) {
            b.append("SLOTS");
            for (int j = g.getTurnIndex() + 1; j < turns.size(); j++) {
                b.append('\t').append(bit(turns.get(j).playerId() != actor.getOwnerId()));
            }
            b.append('\n');
        }
        return b.append("END\n").toString();
    }

    static StringBuilder boardSnapshot(Game g, Entity actor, String policy) {
        var board = g.getBoard(actor);
        StringBuilder b = new StringBuilder(16384);
        b.append("LIVE1\t").append(policy).append('\t').append(g.getCurrentRound()).append('\t')
         .append(actor.getId()).append('\t').append(board.getWidth()).append('\t').append(board.getHeight()).append('\n');
        for (int y = 0; y < board.getHeight(); y++) for (int x = 0; x < board.getWidth(); x++) {
            var h = board.getHex(x, y);
            for (int k : h.getTerrainTypes()) {
                switch (k) {
                    case Terrains.WOODS, Terrains.WATER, Terrains.ROUGH, Terrains.PAVEMENT, Terrains.ROAD,
                         Terrains.FLUFF, Terrains.GROUND_FLUFF, Terrains.ROAD_FLUFF, Terrains.WATER_FLUFF,
                         Terrains.INCLINE_TOP, Terrains.INCLINE_BOTTOM, Terrains.INCLINE_HIGH_TOP,
                         Terrains.INCLINE_HIGH_BOTTOM, Terrains.FOLIAGE_ELEV, Terrains.DEPLOYMENT_ZONE -> {}
                    default -> throw new IllegalArgumentException("unsupported terrain " + k + " at " + x + "," + y);
                }
            }
            int woods = level(h, Terrains.WOODS);
            require(woods <= 2 && level(h, Terrains.ROUGH) <= 1, "extreme terrain");
            b.append("HEX\t").append(x).append('\t').append(y).append('\t').append(h.getLevel()).append('\t')
             .append(woods).append('\t').append(level(h, Terrains.WATER)).append('\t')
             .append(bit(h.containsTerrain(Terrains.ROUGH))).append('\t')
             .append(bit(h.containsTerrain(Terrains.ROAD) || h.containsTerrain(Terrains.PAVEMENT))).append('\n');
        }
        return b;
    }

    static MovePath path(Game g, Entity actor, String response) {
        var fields = response.split("\t", -1);
        if (fields[0].equals("UNSUPPORTED")) throw new IllegalArgumentException(response);
        require(fields.length == 8 && fields[0].equals("MOVE")
                && fields[1].equals(Integer.toString(actor.getId())), "invalid response or wrong actor");
        String body = fields[2];
        require(body.length() <= 256 && body.matches("H|[FBLR]+|S[FBLR]*|J[FLR]*"), "unrecognized route");
        var result = new MovePath(g, actor);
        if (!body.equals("H")) for (char action : body.toCharArray()) {
            var type = switch (action) {
                case 'F' -> MoveStepType.FORWARDS;
                case 'B' -> MoveStepType.BACKWARDS;
                case 'L' -> MoveStepType.TURN_LEFT;
                case 'R' -> MoveStepType.TURN_RIGHT;
                case 'J' -> MoveStepType.START_JUMP;
                case 'S' -> MoveStepType.GET_UP;
                default -> throw new IllegalArgumentException("bad step");
            };
            result.addStep(type);
            var step = result.getLastStep();
            require(step != null && step.getType() == type
                    && step.getMovementType(false) != EntityMovementType.MOVE_ILLEGAL
                    && !step.isUsingMASC() && !step.isUsingSupercharger(), "illegal or boosted step");
        }
        require(result.isMoveLegal() && result.length() == (body.equals("H") ? 0 : body.length()), "illegal route");
        var dest = result.getFinalCoords();
        require(dest.getX() == Integer.parseInt(fields[3]) && dest.getY() == Integer.parseInt(fields[4])
                && result.getFinalFacing() == Integer.parseInt(fields[5])
                && result.getMpUsed() == Integer.parseInt(fields[6])
                && mode(result.getLastStepMovementType()) == Integer.parseInt(fields[7]), "endpoint, facing, MP or mode mismatch");
        return result;
    }

    static String ask(String exe, String state) throws Exception {
        return ask(exe, state, new String[0]);
    }

    static String ask(String exe, String state, String... extra) throws Exception {
        try (var observation = LeagueTiming.exchange(state)) {
            return askUnmeasured(exe, state, extra);
        }
    }

    private static String askUnmeasured(String exe, String state, String... extra) throws Exception {
        return LeagueSeat.current().askNative(exe, state, extra);
    }

    static Entity activate(Princess bot, java.util.List<Entity> own, java.util.function.Predicate<Entity> refused) {
        String policy = BotWire.policyFor(bot);
        if (BotWire.handles(policy)) return BotWire.activate(bot, own, refused);
        if (System.getProperty("queen.live.fire", "").isEmpty() || !Set.of("v4","queen").contains(policy)
                || !bot.getName().equals(System.getProperty("queen.live.player"))) return null;
        Game g = bot.getGame();
        String reason = "ok";
        Entity choice = null;
        try {
            var turn = g.getTurn();
            require(turn!=null && !g.getPhase().isSimultaneous(g), "nonstandard turn");
            var pool = own.stream().filter(e -> !e.isDone() && !refused.test(e) && !e.isOffBoard()
                && e.isDeployed() && !e.isUnloadedThisTurn() && e.getOwnerId()==bot.getLocalPlayer().getId()
                && turn.isValid(e.getOwnerId(), e, g)).sorted(java.util.Comparator.comparingInt(Entity::getId)).toList();
            require(!pool.isEmpty() && pool.stream().noneMatch(Entity::isImmobile), "unsupported pool");
            var anchor = pool.getFirst();
            String before = snapshot(g,anchor,policy);
            String ids = pool.stream().map(e -> Integer.toString(e.getId()))
                .collect(java.util.stream.Collectors.joining("\t"));
            String request = before.substring(0,before.length()-4)+"POOL\t"+ids+"\nEND\n";
            String answer = ask(System.getProperty("queen.live.exe"),request);
            require(g.getTurn()==turn && snapshot(g,anchor,policy).equals(before),"stale pool");
            choice=pool.stream().filter(e -> answer.equals("ACT\t"+e.getId()) && !refused.test(e)
                && !e.isDone() && turn.isValid(e.getOwnerId(),e,g)).findFirst().orElseThrow();
        } catch(Exception | LinkageError e) {
            if (e instanceof InterruptedException) Thread.currentThread().interrupt();
            reason=e.toString();
        }
        log("{\"round\":"+g.getCurrentRound()+",\"actor\":"+(choice==null?-1:choice.getId())
            +",\"reason\":"+json(reason)+"}", "queen.live.activationlog");
        return choice;
    }

    private static String json(String text) {
        StringBuilder s = new StringBuilder("\"");
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            if (c == '"' || c == '\\') s.append('\\');
            if (c < 32) s.append(String.format("\\u%04x", (int)c)); else s.append(c);
        }
        return s.append('"').toString();
    }

    private static synchronized void log(String line) {
        log(line, "queen.live.log");
    }

    private static synchronized void log(String line, String property) {
        if (Boolean.getBoolean("megamek.bots.diagnostics")) System.out.println(line);
        String name = System.getProperty(property, "");
        if (name.isBlank()) return;
        try {
            var file = Path.of(name).toAbsolutePath();
            Files.createDirectories(file.getParent());
            Files.writeString(file, line + "\n", StandardCharsets.UTF_8,
                    StandardOpenOption.CREATE, StandardOpenOption.APPEND);
        } catch (IOException | RuntimeException e) {
            System.err.println("LiveBot log failure " + e);
        }
    }

    /** The unit that fires this turn and its checked plan. A null plan leaves the unit to Princess Fixed; null means that
     * no program plays this seat. */
    public static BotWire.Turn fireTurn(Princess bot, Entity hint) {
        if (BotWire.handles(BotWire.policyFor(bot))) return BotWire.fireTurn(bot, hint);
        var plan = fire(bot, hint);
        return plan == null ? null : new BotWire.Turn(hint, plan);
    }

    /** The checked volley, or an empty vector for a deliberate pass. */
    public static FirePlan.Checked fire(Princess bot, Entity actor) {
        if (BotWire.handles(BotWire.policyFor(bot))) return BotWire.fire(bot, actor);
        String exe = System.getProperty("queen.live.fire", "");
        if (exe.isBlank() || !bot.getName().equals(System.getProperty("queen.live.player"))) return null;
        String policy = System.getProperty("queen.live.policy", "");
        if (!Set.of("queen", "v4").contains(policy)) return null;
        Game game = bot.getGame();
        FirePlan.Checked plan = null;
        String reason = "ok", reply = "";
        try {
            require(actor.getOwnerId() == bot.getLocalPlayer().getId() && !actor.isHidden(), "wrong or hidden actor");
            var turn=game.getTurn();
            int index=game.getTurnIndex();
            String snapshot = FirePlan.snapshot(game, actor, policy);
            reply = ask(exe, snapshot);
            if (reply.startsWith("UNSUPPORTED\t")) throw new IllegalArgumentException(reply.substring(12));
            require(turn==game.getTurn() && index==game.getTurnIndex(),"stale firing slot");
            var candidate = reply.startsWith("SPLIT\t")
                    ? SplitPlan.validate(game, actor, policy, snapshot, reply)
                    : FirePlan.validate(game, actor, policy, snapshot, reply);
            if (reply.startsWith("SPLIT\t")) {
                for (var action:candidate.actions()) {
                    var shot=(megamek.common.actions.WeaponAttackAction)action;
                    var target=game.getEntity(shot.getTargetId());
                    require(target!=null && megamek.common.compute.ComputeArc.isInArc(actor.getPosition(),
                        actor.getSecondaryFacing(),target,actor.getForwardArc()),"unsupported split arc");
                }
            }
            require(turn==game.getTurn() && index==game.getTurnIndex(),"changed firing slot");
            plan = candidate;
        } catch (Exception | LinkageError e) {
            if (e instanceof InterruptedException) Thread.currentThread().interrupt();
            reason = e.toString();
        }
        log("{\"version\":1,\"round\":"+game.getCurrentRound()+",\"actor\":"+actor.getId()
            +",\"policy\":"+json(policy)+",\"decision\":"+json(plan==null?"fallback":"accepted")
            +",\"reason\":"+json(reason)+",\"reply\":"+json(reply)+",\"heatBefore\":"+actor.heat
            +",\"weaponHeat\":"+(plan==null?"null":plan.weaponHeat())
            +",\"tn\":"+(plan==null?"null":plan.targetNumbers())+"}", "queen.live.firelog");
        return plan;
    }

    static PhysicalOption physical(Princess bot, Entity actor) {
        if (BotWire.handles(BotWire.policyFor(bot))) return BotWire.physical(bot, actor);
        String exe = System.getProperty("queen.live.physical", "");
        String policy = System.getProperty("queen.live.policy", "");
        if (actor==null || exe.isBlank() || !bot.getName().equals(System.getProperty("queen.live.player"))
                || !Set.of("queen","v4").contains(policy)) return null;
        Game game = bot.getGame();
        String reason = "ok", reply = "";
        PhysicalOption plan = null;
        try {
            require(actor.getOwnerId()==bot.getLocalPlayer().getId() && !actor.isHidden(),"wrong or hidden actor");
            var turn=game.getTurn();
            int index=game.getTurnIndex();
            String snapshot = PhysicalPlan.snapshot(game,actor,policy);
            reply = ask(exe,snapshot);
            if (reply.startsWith("UNSUPPORTED\t")) throw new IllegalArgumentException(reply.substring(12));
            var candidate = PhysicalPlan.validate(game,actor,policy,snapshot,reply);
            require(turn==game.getTurn() && index==game.getTurnIndex(),"changed physical slot");
            plan=candidate;
        } catch (Exception | LinkageError e) {
            if (e instanceof InterruptedException) Thread.currentThread().interrupt();
            reason=e.toString();
        }
        log("{\"round\":"+game.getCurrentRound()+",\"actor\":"+actor.getId()
            +",\"decision\":"+json(plan==null?"fallback":"accepted")
            +",\"reason\":"+json(reason)+",\"reply\":"+json(reply)+"}", "queen.live.physlog");
        return plan;
    }

    /** Null leaves the movement turn to Princess Fixed. */
    public static MovePath choose(Princess bot, Entity actor) {
        if (BotWire.handles(BotWire.policyFor(bot))) return BotWire.choose(bot, actor);
        String name = System.getProperty("queen.live.player", "");
        if (name.isBlank() || !name.equals(bot.getName())) return null;
        String policy = System.getProperty("queen.live.policy", "queen");
        Game game = bot.getGame();
        long start = System.nanoTime();
        int round = game.getCurrentRound();
        String body = "", reason = "ok";
        String used = "java", councilReason = "disabled";
        MovePath answer = null;
        try {
            require(actor.getOwnerId() == bot.getLocalPlayer().getId(), "wrong player");
            String before = snapshot(game, actor, policy);
            var turn = game.getTurn();
            if ("v4".equals(policy) && Council.enabled()) {
                try {
                    String reply = Council.ask(game,actor);
                    require(game.getTurn()==turn && game.getEntity(actor.getId())==actor
                            && snapshot(game,actor,policy).equals(before),"stale Council request");
                    answer = path(game,actor,reply);
                    body = reply.split("\t",-1)[2];
                    used = "council";
                    councilReason = "ok";
                } catch (Exception | LinkageError e) {
                    councilReason = e.toString();
                    if (e instanceof InterruptedException) throw e;
                    require(game.getTurn()==turn && game.getEntity(actor.getId())==actor
                            && snapshot(game,actor,policy).equals(before),"stale fallback");
                }
            }
            if (answer==null) {
                String reply = ask(System.getProperty("queen.live.exe", ""), before);
                String[] parts = reply.split("\t", -1);
                if (parts.length == 8 && parts[0].equals("MOVE")) body = parts[2];
                require(game.getEntity(actor.getId()) == actor && snapshot(game, actor, policy).equals(before), "stale request");
                answer = path(game, actor, reply);
                used = policy;
            }
        } catch (Exception | LinkageError e) {
            if (e instanceof InterruptedException) Thread.currentThread().interrupt();
            reason = e.toString();
        }
        boolean ok = answer != null;
        log("{\"version\":1,\"bot\":" + json(name) + ",\"policy\":" + json(policy)
                + ",\"used\":" + json(used) + ",\"council_reason\":" + json(councilReason)
                + ",\"round\":" + round + ",\"actor\":" + actor.getId()
                + ",\"decision\":\"" + (ok ? "accepted" : "fallback") + "\",\"route\":" + json(body)
                + ",\"x\":" + (ok ? answer.getFinalCoords().getX() : -1)
                + ",\"y\":" + (ok ? answer.getFinalCoords().getY() : -1)
                + ",\"facing\":" + (ok ? answer.getFinalFacing() : -1)
                + ",\"mp\":" + (ok ? answer.getMpUsed() : -1)
                + ",\"mode\":\"" + (ok ? mode(answer.getLastStepMovementType()) : -1) + "\""
                + ",\"p8\":" + game.getOptions().booleanOption(OptionsConstants.ADVANCED_GROUND_MOVEMENT_EJECTED_PILOTS_FLEE)
                + ",\"reason\":" + json(reason) + ",\"ms\":" + (System.nanoTime()-start)/1_000_000 + "}");
        return answer;
    }
}
