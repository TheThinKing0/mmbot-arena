package megamek.client.bot.princess;

import java.security.SecureRandom;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.Comparator;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.Vector;

import megamek.client.bot.PhysicalOption;
import megamek.common.Player;
import megamek.common.actions.ChargeAttackAction;
import megamek.common.actions.ClubAttackAction;
import megamek.common.actions.DfaAttackAction;
import megamek.common.actions.DisplacementAttackAction;
import megamek.common.actions.EntityAction;
import megamek.common.actions.KickAttackAction;
import megamek.common.actions.PunchAttackAction;
import megamek.common.actions.PushAttackAction;
import megamek.common.actions.TorsoTwistAction;
import megamek.common.game.Game;
import megamek.common.net.packets.InvalidPacketDataException;
import megamek.common.net.packets.Packet;
import megamek.common.options.OptionsConstants;
import megamek.common.rolls.TargetRoll;
import megamek.common.units.Entity;
import megamek.common.units.Mek;
import megamek.common.units.Targetable;

/** Keeps the order of physical declarations and checks each one against the server's echo. */
final class LeaguePhysical {
    private enum Kind { None, Push, KickLeft, KickRight, PunchLeft, PunchRight, PunchBoth, FoundClub,
        // The hatchet, sword, mace or retractable blade of an arm; a called hit table (Core p. 81) in the name.
        WeaponLeft, WeaponLeftPunch, WeaponLeftKick, WeaponRight, WeaponRightPunch, WeaponRightKick,
        // The same with an active vibroblade.
        WeaponLeftOn, WeaponLeftPunchOn, WeaponLeftKickOn, WeaponRightOn, WeaponRightPunchOn, WeaponRightKickOn,
        // A quad's kick to the rear.
        MuleLeft, MuleRight }

    record Pose(int twist, boolean spent, boolean left, boolean right,
                        boolean spotting, boolean flipped, boolean leftLeg, boolean rightLeg) {
        static Pose read(Entity unit) {
            return new Pose(offset(unit, unit.getSecondaryFacing()), unit.getAlreadyTwisted(),
                  Wire6.limbBarred(unit, Mek.LOC_LEFT_ARM), Wire6.limbBarred(unit, Mek.LOC_RIGHT_ARM),
                  unit.isSpotting(), unit.getArmsFlipped(),
                  Wire6.limbBarred(unit, Mek.LOC_LEFT_LEG), Wire6.limbBarred(unit, Mek.LOC_RIGHT_LEG));
        }

        String line(int id) {
            return fields("PHYSICAL", id, twist, bit(spent), bit(left), bit(right), bit(spotting),
                  bit(flipped), bit(leftLeg), bit(rightLeg));
        }
    }

    private record Row(int actor, int target, Kind kind, int twist, boolean marked, String hex) {
        Row(int actor, int target, Kind kind, int twist, boolean marked) {
            this(actor, target, kind, twist, marked, null);
        }
        String line() {
            return fields("PDECL", actor, hex == null ? Integer.toString(target) : hex, kind, twist, bit(marked));
        }
    }

    private record Frame(String wire, String context, List<Integer> pool) {}

    private record KickProof(int tn, int damage) {}
    private record TreeProof(int tn, int damage) {}

    private final long session = new SecureRandom().nextLong(1, Long.MAX_VALUE);
    private final List<Row> visible = new ArrayList<>();
    private final List<Row> accepted = new ArrayList<>();
    private final Map<Integer, Pose> start = new LinkedHashMap<>();
    /** The two players of a game of two teams, else empty. */
    private List<Integer> players = List.of();
    private int me;
    private List<Integer> schedule = List.of();
    private int observer;
    private int loser;
    private int round = -1;
    private int completed;
    private Row proposed;
    private Frame plannedFrame;
    private KickProof plannedKick;
    private TreeProof plannedTree;
    private String blades = "";
    private int plannedHint;
    private boolean sent;
    private boolean failed;

    private static void require(boolean condition, String reason) {
        if (!condition) throw new IllegalArgumentException(reason);
    }

    private static int bit(boolean value) { return value ? 1 : 0; }

    private static String fields(Object... args) {
        return String.join("\t", Arrays.stream(args).map(Object::toString).toList()) + "\n";
    }

    private static int offset(Entity unit, int absolute) {
        return BigMeks.twist(unit, absolute);
    }

    private static List<Entity> live(Game game) {
        return game.getEntitiesVector().stream()
              .filter(e -> MixedUnits.roster(e) && !e.isDoomed() && !e.isDestroyed() && !e.isOffBoard()
                    && !e.getCrew().isDead() && e.isDeployed() && e.getPosition() != null)
              .sorted(Comparator.comparingInt(Entity::getId)).toList();
    }

    private static List<Integer> schedule(Game game) {
        return game.getTurnsList().stream().map(t -> t.playerId()).toList();
    }

    private int side(Game game, int player) {
        return players.isEmpty() ? game.getPlayer(player).isEnemyOf(game.getPlayer(me)) ? 1 : 0 : players.indexOf(player);
    }

    /** The visible orders as the programs are told. An ally's turn without an order is that of a unit of the ally that is done.
     *  Of what one enemy does to another only a push matters here. */
    private List<Row> told(Game game) {
        if (!players.isEmpty()) return visible;
        var known = new HashSet<Integer>();
        for (var row : visible) known.add(row.actor());
        var out = new ArrayList<Row>();
        for (var row : visible) {
            if (row.actor() == Entity.NONE) {
                var unit = live(game).stream().filter(e -> e.getOwnerId() == row.target() && Sides.tookTurn(game, e)
                      && !known.contains(e.getId())).findFirst();
                require(unit.isPresent(), "a physical turn of no known unit");
                int id = unit.get().getId();
                known.add(id);
                out.add(new Row(id, id, Kind.None, start.get(id).twist(), false));
            } else if (Sides.told(row.kind() == Kind.Push, side(game, actor(game, row.actor()).getOwnerId()),
                  side(game, actor(game, row.target()).getOwnerId()))) {
                out.add(row);
            }
        }
        return out;
    }

    private Entity actor(Game game, int id) {
        var unit = game.getEntity(id);
        require(unit != null && start.containsKey(id), "unknown physical actor");
        return unit;
    }

    /** Whether a charge or death from above will not be made (Core pp.78, 80): a unit is gone, or the target of a charge fell. */
    private static boolean outside(Game game, DisplacementAttackAction action) {
        if (!MixedUnits.active(game)) return false;
        var by = game.getEntity(action.getEntityId());
        var target = game.getEntity(action.getTargetId());
        return !MixedUnits.roster(by) || !MixedUnits.roster(target)
              || !MixedUnits.visible(game, by, target) || !MixedUnits.visible(game, target, by);
    }

    static boolean ended(Game game, DisplacementAttackAction action) {
        if (outside(game, action)) return true;
        if (action instanceof PushAttackAction) return false;
        var units = live(game);
        var unit = game.getEntity(action.getEntityId());
        var target = game.getEntity(action.getTargetId());
        return !units.contains(unit) || !units.contains(target) || action instanceof ChargeAttackAction && target.isProne();
    }

    /** Removes the attacks that ended from this client's game, or all of them, as the server has done. Precognition keeps a
     *  game of its own with the same units and its own list; a unit without an attack looks it up again in the game it was last
     *  put into, which may be that one. */
    static void forgetCharges(Game game, boolean all) {
        var games = new HashSet<Game>(List.of(game));
        for (var unit : game.getEntitiesVector()) if (unit.getGame() != null) games.add(unit.getGame());
        for (var kept : games) for (var entry : List.copyOf(kept.getChargesVector())) {
            if (all || entry instanceof DisplacementAttackAction action && !outside(game, action) && ended(game, action)) kept.removeDisplacementAttack(entry);
        }
        for (var unit : game.getEntitiesVector()) {
            var action = unit.getDisplacementAttack();
            if (action != null && (all || !outside(game, action) && ended(game, action))) unit.setDisplacementAttack(null);
        }
    }

    /** Replaces the CHARGE rows with the movement orders in the order they were accepted. Both must agree. */
    static String withMovementOrders(Game game, String wire) {
        var lines = wire.lines().toList();
        require(lines.size() >= 2 && lines.getFirst().startsWith("BOT2\t")
                    && lines.getLast().equals("END") && Collections.frequency(lines, "END") == 1
                    && lines.stream().filter(line -> line.startsWith("BOT2\t")).count() == 1,
              "expected one complete movement queue frame");
        var raw = new LinkedHashMap<Integer, String>();
        var body = new StringBuilder();
        for (String line : lines) {
            if (line.startsWith("CHARGE\t")) {
                String[] row = line.split("\t", -1);
                require(row.length == 5 && raw.put(Integer.parseInt(row[1]), line + "\n") == null,
                      "duplicate or malformed raw displacement");
            } else if (!line.equals("END")) {
                require(!line.startsWith("CDORDER\t"), "duplicate movement queue encoding");
                body.append(line).append('\n');
            }
        }

        var observed = new LinkedHashMap<Integer, String>();
        var queued = new HashSet<Integer>();
        int sequence = 0;
        for (var entry : game.getChargesVector()) {
            // Rams of an aircraft or an AirMek too.
            if (entry instanceof DisplacementAttackAction other && outside(game, other)) continue;
            require(entry instanceof ChargeAttackAction || entry instanceof DfaAttackAction
                        || entry instanceof PushAttackAction, "unsupported displacement queue entry");
            var action = (DisplacementAttackAction) entry;
            if (action instanceof PushAttackAction) {
                require(game.getPhase().isPhysical(), "push outside physical phase");
                continue;
            }
            if (ended(game, action)) continue;
            var unit = game.getEntity(action.getEntityId());
            var target = game.getEntity(action.getTargetId());
            boolean down = unit.isProne() || unit.isShutDown() || unit.getCrew().isUnconscious();
            require(unit instanceof Mek && target instanceof Mek && unit.isEnemyOf(target)
                        && unit.isDone() && !unit.isDestroyed() && !unit.isDoomed()
                        && (!down || game.getPhase().isPhysical() || wire.startsWith("BOT2\tGROUND\t"))
                        && !target.isDestroyed() && !target.isDoomed() && unit.mpUsed > 0
                        && Targetable.TYPE_ENTITY == action.getTargetType()
                        && action.getTargetPos() != null && (action.getTargetPos().equals(target.getPosition())
                            || Wire6.on() && target.getPosition() != null)
                        && unit.getPosition() != null && unit.getPosition().distance(action.getTargetPos()) == 1
                        && sameDisplacement(action, unit.getDisplacementAttack())
                        && queued.add(unit.getId()), "invalid active movement attack");
            boolean dfa = action instanceof DfaAttackAction;
            observed.put(unit.getId(), fields("CHARGE", unit.getId(), target.getId(), bit(dfa), unit.mpUsed));
            body.append(Wire6.chargeOrder(Guests.view(unit), action, fields("CDORDER", ++sequence, unit.getId(), target.getId(), bit(dfa), unit.mpUsed,
                  action.getTargetPos().getX(), action.getTargetPos().getY())));
        }
        for (var unit : game.getEntitiesVector()) {
            var active = unit.getDisplacementAttack();
            if (active != null && outside(game, active)) continue;
            if (active instanceof PushAttackAction) {
                require(game.getPhase().isPhysical(), "push outside physical phase");
                observed.put(unit.getId(), fields("CHARGE", unit.getId(), active.getTargetId(), 0, unit.mpUsed));
            } else {
                require(active == null || observed.containsKey(unit.getId()) || ended(game, active), "unannounced movement attack");
            }
        }
        require(raw.equals(observed), "movement queue and captured roster differ");
        return body.append("END\n").toString();
    }

    private static boolean sameDisplacement(DisplacementAttackAction a, DisplacementAttackAction b) {
        return b != null && a.getClass() == b.getClass() && a.getEntityId() == b.getEntityId()
              && a.getTargetType() == b.getTargetType() && a.getTargetId() == b.getTargetId()
              && a.getTargetPos().equals(b.getTargetPos());
    }

    private void begin(Princess bot) {
        var game = bot.getGame();
        require(!failed && round != game.getCurrentRound(), "restarted or failed physical phase");
        require(!game.getPhase().isSimultaneous(game) && !game.getActions().hasMoreElements()
              && !game.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND),
              "physical phase is not sequential open team initiative");
        require(game.getChargesVector().stream().noneMatch(PushAttackAction.class::isInstance),
              "physical start has prior pushes");
        forgetCharges(game, false);
        me = bot.getLocalPlayer().getId();
        schedule = schedule(game);
        if (Sides.two(game)) {
            var sides = WirePhase.seats(game).stream()
                  .sorted(Comparator.comparingInt(Player::getTeam)).toList();
            require(sides.size() == 2 && sides.get(0).getTeam() > Player.TEAM_NONE
                  && sides.get(0).getTeam() < sides.get(1).getTeam(), "ambiguous physical team mapping");
            players = sides.stream().map(Player::getId).toList();
            observer = players.indexOf(bot.getLocalPlayer().getId());
            require(observer >= 0, "physical observer is outside the game");
            var low = game.getTeamForPlayer(sides.getFirst()).getInitiative();
            var high = game.getTeamForPlayer(sides.getLast()).getInitiative();
            require(low != null && high != null && low.size() > 0 && high.size() > 0
                  && low.compareTo(high) != 0, "unavailable physical initiative");
            loser = low.compareTo(high) < 0 ? 0 : 1;
        } else {
            players = List.of();
            observer = 0;
            loser = schedule.isEmpty() ? 0 : side(game, schedule.getFirst());
        }
        require(!schedule.isEmpty() && (players.isEmpty() || players.containsAll(schedule)), "unmapped physical turn vector");
        start.clear();
        for (var unit : live(game)) {
            var pose = Pose.read(unit);
            require((players.isEmpty() || players.contains(unit.getOwnerId())) && !unit.isHidden() && BigMeks.validTwist(unit, pose.twist()),
                  "unsupported phase-start pose");
            start.put(unit.getId(), pose);
        }
        visible.clear();
        accepted.clear();
        proposed = null;
        sent = false;
        completed = 0;
        round = game.getCurrentRound();
    }

    private void current(Game game) {
        require(!failed && game.getPhase().isPhysical() && game.getCurrentRound() == round
              && schedule.equals(schedule(game)), "stale physical phase");

    }

    private Row decode(Game game, List<? extends EntityAction> batch) {
        if (batch.isEmpty()) return null;
        int id = batch.getFirst().getEntityId();
        var unit = actor(game, id);
        require(batch.stream().allMatch(a -> a.getEntityId() == id), "mixed physical actors");
        int twist = start.get(id).twist();
        int from = 0;
        if (batch.getFirst() instanceof TorsoTwistAction pose) {
            twist = offset(unit, pose.getFacing());
            require(pose.getFacing() >= 0 && pose.getFacing() < 6 && twist != 0 && BigMeks.validTwist(unit, twist)
                        && twist != start.get(id).twist() && !start.get(id).spent(), "invalid physical torso twist");
            from = 1;
        }
        boolean marked = from != 0;
        if (from == batch.size()) return new Row(id, id, Kind.None, twist, true);
        var action = batch.get(from);
        if (Wire6.on() && action instanceof megamek.common.actions.AbstractAttackAction hit
              && hit.getTargetType() == Targetable.TYPE_BUILDING) {
            var target = hit.getTarget(game);
            require(target != null && unit.getPosition().distance(target.getPosition()) == 1, "stale building");
            var at = target.getPosition();
            String hex = at.getX() + "," + at.getY();
            String name = Wire6.structureKind(hit);
            if (batch.size() != from + 1) {
                require(batch.size() == from + 2 && batch.get(from + 1) instanceof PunchAttackAction, "building group");
                var next = (PunchAttackAction) batch.get(from + 1);
                require(next.getTargetType() == hit.getTargetType() && next.getTargetId() == hit.getTargetId()
                      && Set.of("PunchLeft", "PunchRight").equals(Set.of(name, Wire6.structureKind(next))), "building arms");
                name = "PunchBoth";
            }
            return new Row(id, id, Kind.valueOf(name), twist, marked, hex);
        }
        if (action instanceof PushAttackAction push) {
            require(!marked && batch.size() == 1, "unsupported push grouping");
            var target = target(game, unit, push.getTargetType(), push.getTargetId());
            require(target.getPosition().equals(push.getTargetPos()), "stale push hex");
            return new Row(id, target.getId(), Kind.Push, twist, false);
        }
        if (action instanceof KickAttackAction kick) {
            require(batch.size() == from + 1, "unsupported kick grouping");
            var target = target(game, unit, kick.getTargetType(), kick.getTargetId());
            var kind = switch (kick.getLeg()) {
                case KickAttackAction.LEFT -> Kind.KickLeft;
                case KickAttackAction.RIGHT -> Kind.KickRight;
                case KickAttackAction.LEFT_MULE -> Kind.MuleLeft;
                case KickAttackAction.RIGHT_MULE -> Kind.MuleRight;
                default -> throw new IllegalArgumentException("unsupported kick leg");
            };
            return new Row(id, target.getId(), kind, twist, marked);
        }
        if (action instanceof ClubAttackAction club && LeagueTreeClub.found(club.getClub())) {
            require(batch.size() == from + 1, "unsupported club grouping");
            LeagueTreeClub.accepted(game, club);
            return new Row(id, club.getTargetId(), Kind.FoundClub, twist, marked);
        }
        // A saw clearing woods consumes the physical turn. It makes no attack
        // on a unit. Read the terrain again after MegaMek resolves the work.
        if (action instanceof megamek.common.actions.WoodsClearingAttackAction) {
            require(batch.size() == from + 1, "unsupported woods clearing grouping");
            return new Row(id, id, Kind.None, twist, marked);
        }
        if (action instanceof ClubAttackAction swing) {
            require(batch.size() == from + 1, "unsupported physical weapon grouping");
            return new Row(id, swing.getTargetId(), Kind.valueOf(LeagueTreeClub.weaponKind(game, swing)), twist, marked);
        }
        if (!(action instanceof PunchAttackAction first)) {
            throw new IllegalArgumentException("unsupported accepted physical action");
        }
        var target = target(game, unit, first.getTargetType(), first.getTargetId());
        int arms = 0;
        for (int index = from; index < batch.size(); index++) {
            require(batch.get(index) instanceof PunchAttackAction, "mixed punch grouping");
            var punch = (PunchAttackAction) batch.get(index);
            require(punch.getTargetType() == Targetable.TYPE_ENTITY && punch.getTargetId() == target.getId()
                        && !punch.isZweihandering(),
                  "unsupported punch modifiers or target");
            int arm = switch (punch.getArm()) {
                case PunchAttackAction.LEFT -> 1;
                case PunchAttackAction.RIGHT -> 2;
                case PunchAttackAction.BOTH -> 3;
                default -> throw new IllegalArgumentException("unsupported punch arm");
            };
            require((arms & arm) == 0, "duplicate physical arm");
            arms |= arm;
        }
        return new Row(id, target.getId(), arms == 3 ? Kind.PunchBoth : arms == 1 ? Kind.PunchLeft : Kind.PunchRight,
              twist, marked);
    }

    private Entity target(Game game, Entity unit, int type, int id) {
        var target = actor(game, id);
        require(type == Targetable.TYPE_ENTITY && unit.isEnemyOf(target) && target.getPosition() != null
                    && unit.getPosition() != null && unit.getPosition().distance(target.getPosition()) == 1,
              "unsupported physical target");
        return target;
    }

    private boolean echo(Game game, Packet packet) throws InvalidPacketDataException {
        current(game);
        require(!packet.getBooleanValue(1) && completed == game.getTurnIndex() && completed < schedule.size(),
              "unexpected physical packet channel or timing");
        int owner = schedule.get(completed);
        var row = decode(game, packet.getEntityActionList(0));
        require(row == null || actor(game, row.actor()).getOwnerId() == owner, "physical echo for wrong side");
        boolean own = owner == me;
        if (own) {
            require(sent && proposed != null, "untracked local physical order");
            boolean hold = proposed.kind() == Kind.None && !proposed.marked();
            require(hold ? row == null : proposed.equals(row), "physical order refused or altered");
            // Only a matching echo makes our order visible and frees the seat for its next proposal.
            visible.add(proposed);
            proposed = null;
            plannedFrame = null;
            plannedKick = null;
            plannedTree = null;
            sent = false;
        } else if (row != null && (row.kind() != Kind.None || row.marked()
                || (players.isEmpty() && side(game, owner) == 0))) {
            visible.add(row);
        } else if (players.isEmpty() && side(game, owner) == 0) {
            visible.add(new Row(Entity.NONE, owner, Kind.None, 0, false));
        }
        if (row != null) accepted.add(row);
        completed++;
        return own;
    }

    synchronized void attackReceived(Princess bot, Packet packet) throws InvalidPacketDataException {
        if (!bot.getGame().getPhase().isPhysical()) return;
        try {
            boolean own = echo(bot.getGame(), packet);
            checkHistory(bot.getGame());
            if (own) LeagueSeat.requireAccepted(bot, "PHYS", true, "matched accepted echo");
        } catch (RuntimeException | InvalidPacketDataException e) {
            fail(bot, e);
        }
    }

    synchronized void beforeTurn(Princess bot, int index) {
        var game = bot.getGame();
        if (!game.getPhase().isPhysical()) return;
        try {
            if (index == 0 && round != game.getCurrentRound()) begin(bot);
            current(game);
            require(index == completed && index <= schedule.size(), "missing accepted physical activation");
        } catch (RuntimeException e) {
            fail(bot, e);
        }
    }

    synchronized int preparedActor() {
        require(proposed != null && !sent, "no prepared physical actor");
        return proposed.actor();
    }

    synchronized void beforeSubmit(Princess bot, int id, List<? extends EntityAction> actions) {
        var game = bot.getGame();
        if (!game.getPhase().isPhysical()) return;
        try {
            current(game);
            require(proposed != null && !sent && proposed.actor() == id && completed == game.getTurnIndex(),
                  "unplanned physical submission");
            require(plannedFrame.equals(frame(bot, actor(game, plannedHint), LeagueSeat.policy(bot))),
                  "physical order became stale before dispatch");
            if (plannedKick != null) {
                require(verifiedKick(game, proposed.actor(), proposed.target(), plannedKick) == proposed.kind(),
                      "kick equivalence changed before dispatch");
            }
            if (plannedTree != null) order(game, proposed, plannedTree);
            var row = decode(game, actions);
            boolean hold = proposed.kind() == Kind.None && !proposed.marked();
            require(hold ? row == null : proposed.equals(row), "outgoing physical order changed");
            // The outgoing actions match the proposal, which stays pending until the server replies.
            sent = true;
        } catch (RuntimeException e) {
            fail(bot, e);
        }
    }

    private void fail(Princess bot, Exception error) {
        failed = true;
        LeagueSeat.requireAccepted(bot, "PHYS", false, error.toString());
        throw new LeagueSeat.Refusal("physical adapter failure", error);
    }

    private Map<Integer, Row> checkHistory(Game game) {
        var actions = Collections.list(game.getActions());
        List<Row> independentlyRead = new ArrayList<>();
        for (int begin = 0; begin < actions.size();) {
            int end = begin + 1;
            while (end < actions.size() && actions.get(end).getEntityId() == actions.get(begin).getEntityId()) end++;
            independentlyRead.add(decode(game, actions.subList(begin, end)));
            begin = end;
        }
        require(independentlyRead.equals(accepted), "packet history differs from the client action list");
        var byActor = new LinkedHashMap<Integer, Row>();
        for (var row : independentlyRead) {
            require(byActor.put(row.actor(), row) == null, "repeated physical actor");
        }
        return byActor;
    }

    // A non-Mek order cannot be represented by PDECL. Bind the current public
    // poses, pending displacements and actual eligible Mek seat as a single projected
    // decision. The same PHYS search, proof checks and action translation are used.
    private Frame mixedFrame(Princess bot, Entity hint, String policy) {
        var game = bot.getGame();
        var turn = game.getTurn();
        var pool = new ArrayList<Integer>();
        var poses = new StringBuilder();
        start.clear();
        for (var unit : live(game)) {
            if (unit.isEnemyOf(hint) && !MixedUnits.visible(game, unit, hint)) continue;
            var pose = Pose.read(Guests.view(unit));
            start.put(unit.getId(), pose);
            poses.append(pose.line(unit.getId()));
            if (MixedUnits.commanded(unit) && unit.getOwnerId() == hint.getOwnerId() && !unit.isDone()
                  && turn.isValid(unit.getOwnerId(), unit, game) && !bot.isRefusedThisPhase(unit)
                  && MixedTurns.available(game, unit) && MixedUnits.mekOpponent(game, unit)) pool.add(unit.getId());
        }
        require(pool.contains(hint.getId()), "no eligible mixed physical actor");
        var wire = new StringBuilder();
        BotWire.snapshot(game, hint, "PHYS", policy).toString().lines()
              .filter(line -> !line.startsWith("FOCUS\t")).forEach(line -> wire.append(line).append('\n'));
        int round = game.getCurrentRound();
        wire.append(fields("PHASE", session, round, 0, 0)).append(fields("USED", 0, 0)).append(poses).append("POOL");
        for (int id : pool) wire.append('\t').append(id);
        wire.append('\n').append(Sides.phase(game, hint, pool, List.of(hint.getOwnerId()))).append("END\n");
        return new Frame(withMovementOrders(game, wire.toString()), session + "," + round + ",0,0,0,0", List.copyOf(pool));
    }

    private Frame frame(Princess bot, Entity hint, String policy) {
        if (MixedUnits.physicalMenu(bot.getGame())) return mixedFrame(bot, hint, policy);
        var game = bot.getGame();
        current(game);
        int index = game.getTurnIndex();
        require(hint != null && index == completed && index >= 0 && index < schedule.size()
                    && schedule.get(index) == me, "absent local physical turn");
        var byActor = checkHistory(game);
        var units = live(game);
        require(start.keySet().equals(new HashSet<>(units.stream().map(Entity::getId).toList())),
              "physical roster changed");
        var ownUsed = new HashSet<Integer>();
        for (var row : visible) {
            if (row.actor() != Entity.NONE && actor(game, row.actor()).getOwnerId() == me) {
                require(ownUsed.add(row.actor()), "repeated local physical activation");
            }
        }
        var phase = new StringBuilder();
        var pool = new ArrayList<Integer>();
        for (var unit : units) {
            int id = unit.getId();
            var inherited = start.get(id);
            var observed = Pose.read(unit);
            var event = byActor.get(id);
            int twist = event != null && event.marked() ? event.twist() : inherited.twist();
            require(observed.equals(new Pose(twist, inherited.spent(), inherited.left(), inherited.right(),
                        inherited.spotting(), inherited.flipped(), inherited.leftLeg(), inherited.rightLeg())),
                  "physical posture drift");
            if (unit.getDisplacementAttack() instanceof PushAttackAction push) {
                require(event != null && event.kind() == Kind.Push && event.target() == push.getTargetId(),
                      "unannounced push state");
            }
            phase.append(inherited.line(id));
            if (unit.getOwnerId() == me) {
                require(!ownUsed.contains(id) || unit.isDone(), "local completion contradicts accepted order");
                if (!unit.isDone() && game.getTurn().isValid(unit.getOwnerId(), unit, game)
                      && unit.isEligibleForPhysical() && MixedTurns.available(game, unit)) pool.add(id);
            }
        }
        require(!pool.isEmpty() && pool.contains(hint.getId()), "wrong local physical pool");
        int[] used = new int[2];
        for (int slot = 0; slot < index; slot++) used[side(game, schedule.get(slot))]++;
        require(ownUsed.size() == Collections.frequency(schedule.subList(0, index), me), "local physical history incomplete");
        var base = BotWire.snapshot(game, hint, "PHYS", policy);
        var wire = new StringBuilder();
        base.toString().lines().filter(line -> !line.startsWith("FOCUS\t"))
              .forEach(line -> wire.append(line).append('\n'));
        wire.append(fields("PHASE", session, round, observer, loser)).append(fields("USED", used[0], used[1]))
            .append(phase).append("POOL");
        for (int id : pool) wire.append('\t').append(id);
        wire.append('\n').append(Sides.phase(game, hint, pool, schedule));
        for (var row : told(game)) wire.append(row.line());
        wire.append("END\n");
        String context = String.join(",", Long.toString(session), Integer.toString(round),
              Integer.toString(observer), Integer.toString(loser), Integer.toString(used[0]), Integer.toString(used[1]));
        return new Frame(withMovementOrders(game, wire.toString()), context, List.copyOf(pool));
    }

    private static boolean legal(int number) {
        return number <= 12 && number != TargetRoll.CHECK_FALSE;
    }

    static void checkPunch(Game game, Entity unit, Entity target, int arm, int loc) {
        require(!Wire6.limbBarred(unit, loc) && legal(PunchAttackAction.toHit(game, unit.getId(), target, arm, false)
                    .getValue()), "requested punch arm unavailable");
    }

    private Kind verifiedKick(Game game, int kicker, int defender, KickProof proof) {
        var unit = actor(game, kicker);
        var target = target(game, unit, Targetable.TYPE_ENTITY, defender);
        var left = KickAttackAction.toHit(game, kicker, target, KickAttackAction.LEFT);
        var right = KickAttackAction.toHit(game, kicker, target, KickAttackAction.RIGHT);
        require(!unit.entityIsQuad() && (!unit.isTripodMek() || BigMeks.enabled())
                    && !Wire6.limbBarred(unit, Mek.LOC_LEFT_LEG) && !Wire6.limbBarred(unit, Mek.LOC_RIGHT_LEG)
                    && legal(left.getValue()) && proof.tn() == left.getValue() && proof.tn() == right.getValue()
                    && left.getHitTable() == right.getHitTable() && left.getSideTable() == right.getSideTable()
                    && left.getCover() == right.getCover() && proof.damage() > 0
                    && proof.damage() == KickAttackAction.getDamageFor(unit, KickAttackAction.LEFT, false)
                    && proof.damage() == KickAttackAction.getDamageFor(unit, KickAttackAction.RIGHT, false),
              "native unsided kick has no certified equivalent legs");
        // A kick does not record which leg it used, so keep the leg that is sent and expect the same echo.
        return Kind.KickLeft;
    }

    private PhysicalOption order(Game game, Row row, TreeProof club) {
        var unit = actor(game, row.actor());
        if (row.kind() == Kind.None && !row.marked()) return new PhysicalOption(unit);
        var actions = new Vector<EntityAction>();
        int original = unit.getSecondaryFacing();
        int wanted = Math.floorMod(unit.getFacing() + row.twist(), 6);
        require(BigMeks.validTwist(unit, row.twist()) && row.marked() == (wanted != original), "physical twist marker mismatch");
        if (row.marked()) {
            require(row.twist() != 0 && BigMeks.validTwist(unit, row.twist()) && unit.canChangeSecondaryFacing() && unit.isValidSecondaryFacing(wanted)
                  && Game.rulesManager.getRulesPhysical().canTorsoTwistInPhysicalPhase(), "unavailable physical twist");
            actions.add(new TorsoTwistAction(row.actor(), wanted));
        }
        if (row.kind() == Kind.None) {
            require(row.target() == row.actor(), "posture without a self target");
        } else {
            var target = row.hex() == null ? target(game, unit, Targetable.TYPE_ENTITY, row.target()) : null;
            try {
                if (row.marked()) {
                    unit.setSecondaryFacing(wanted, false);
                    require(unit.getSecondaryFacing() == wanted, "physical twist preview failed");
                }
                if (row.hex() != null) {
                    actions.add(Wire6.structureBlow(game, unit, row.hex(), row.kind().name()));
                } else switch (row.kind()) {
                    case Push -> {
                        var push = new PushAttackAction(row.actor(), row.target(), target.getPosition());
                        require(!row.marked() && !Wire6.limbBarred(unit, Mek.LOC_LEFT_ARM)
                              && !Wire6.limbBarred(unit, Mek.LOC_RIGHT_ARM) && legal(push.toHit(game).getValue()),
                              "requested push unavailable");
                        actions.add(push);
                    }
                    case KickLeft, KickRight -> {
                        boolean left = row.kind() == Kind.KickLeft;
                        int leg = left ? KickAttackAction.LEFT : KickAttackAction.RIGHT;
                        require(!Wire6.limbBarred(unit, Wire6.kickFrom(unit, left))
                              && legal(KickAttackAction.toHit(game, row.actor(), target, leg).getValue()),
                              "requested kick leg unavailable");
                        actions.add(new KickAttackAction(row.actor(), row.target(), leg));
                    }
                    case MuleLeft, MuleRight -> actions.add(Wire6.muleKick(game, unit, target, row.kind() == Kind.MuleLeft));
                    case FoundClub -> actions.add(LeagueTreeClub.order(game, row.actor(), row.target(), club.tn(), club.damage()));
                    case WeaponLeft, WeaponLeftPunch, WeaponLeftKick, WeaponRight, WeaponRightPunch, WeaponRightKick,
                         WeaponLeftOn, WeaponLeftPunchOn, WeaponLeftKickOn, WeaponRightOn, WeaponRightPunchOn, WeaponRightKickOn ->
                          actions.add(LeagueTreeClub.swing(game, row.actor(), row.target(), row.kind().name()));
                    case PunchLeft, PunchRight, PunchBoth -> {
                        if (row.kind() != Kind.PunchRight) {
                            checkPunch(game, unit, target, PunchAttackAction.LEFT, Mek.LOC_LEFT_ARM);
                        }
                        if (row.kind() != Kind.PunchLeft) {
                            checkPunch(game, unit, target, PunchAttackAction.RIGHT, Mek.LOC_RIGHT_ARM);
                        }
                        int arm = switch (row.kind()) {
                            case PunchLeft -> PunchAttackAction.LEFT;
                            case PunchRight -> PunchAttackAction.RIGHT;
                            default -> PunchAttackAction.BOTH;
                        };
                        actions.add(Wire6.punch(row.actor(), row.target(), arm, blades));
                    }
                    default -> throw new IllegalArgumentException("unsupported physical order");
                }
            } finally {
                if (row.marked()) unit.setSecondaryFacing(original, false);
            }
        }
        return new PhysicalOption(unit) {
            @Override public Vector<EntityAction> getVector() { return new Vector<>(actions); }
        };
    }

    /** The first line that differs. */
    private static String changed(Frame a, Frame b) {
        String[] x = a.wire().split("\n"), y = b.wire().split("\n");
        int k = 0;
        while (k < Math.min(x.length, y.length) && x[k].equals(y[k])) k++;
        return (k < x.length ? x[k] : "end") + " | " + (k < y.length ? y[k] : "end");
    }

    PhysicalOption choose(Princess bot, Entity hint, String policy) {
        try {
            Frame before;
            String reply;
            for (int refresh = 0; ; refresh++) {
                Frame binding;
                synchronized (this) {
                    require(proposed == null, "local physical order already pending");
                    before = frame(bot, hint, policy);
                    binding = frame(bot, hint, policy);
                }
                String when = "before binding";
                if (before.equals(binding)) {
                    reply = LiveBot.ask(LeagueSeat.executable(), before.wire() + binding.wire(), "--phase", binding.context());
                    synchronized (this) {
                        binding = frame(bot, hint, policy);
                    }
                    if (before.equals(binding)) break;
                    when = "before submission";
                }
                require(refresh < 3, "physical frame changed " + when);
                megamek.logging.MMLogger.create(LeaguePhysical.class).info("physical frame read again, changed {}: {}", when, changed(before, binding));
            }
            synchronized (this) {
                require(before.equals(frame(bot, hint, policy)), "physical frame changed before submission");
                var six = Wire6.answer(reply);
                blades = six.blades();
                String[] fields = six.fields();
                require(fields.length >= 2 && !fields[0].equals("UNSUPPORTED"), "native PHYS refused: " + reply);
                int id = Integer.parseInt(fields[1]);
                require(before.pool().contains(id), "native physical actor is outside the local pool");
                var game = bot.getGame();
                Row row;
                KickProof proof = null;
                TreeProof tree = null;
                if (fields.length == 2 && fields[0].equals("PASS")) {
                    row = new Row(id, id, Kind.None, start.get(id).twist(), false);
                } else if (Wire6.on() && fields.length == 6 && fields[0].equals("PHYS") && fields[2].contains(",")) {
                    require(Set.of("0", "1").contains(fields[5]), "building twist");
                    row = new Row(id, id, Kind.valueOf(fields[3]), Integer.parseInt(fields[4]), fields[5].equals("1"), fields[2]);
                    require(row.kind() != Kind.None && row.kind() != Kind.Push, "invalid building attack");
                } else if (fields.length == 8 && fields[0].equals("PHYS") && fields[3].equals("KickEither")) {
                    int target = Integer.parseInt(fields[2]);
                    int twist = Integer.parseInt(fields[4]);
                    require(fields[5].equals("0") && twist == start.get(id).twist(), "unexpected kick posture");
                    proof = new KickProof(Integer.parseInt(fields[6]), Integer.parseInt(fields[7]));
                    row = new Row(id, target, verifiedKick(game, id, target, proof), twist, false);
                } else if (fields.length == 8 && fields[0].equals("PHYS") && fields[3].equals("FoundClub")) {
                    int target = Integer.parseInt(fields[2]);
                    int twist = Integer.parseInt(fields[4]);
                    boolean turn = fields[5].equals("1");
                    require((turn || fields[5].equals("0")) && turn == (twist != start.get(id).twist()), "malformed club posture");
                    tree = new TreeProof(Integer.parseInt(fields[6]), Integer.parseInt(fields[7]));
                    require(tree.tn() >= 0 && tree.damage() > 0, "invalid native club proof");
                    row = new Row(id, target, Kind.FoundClub, twist, turn);
                } else {
                    require(fields.length == 6 && fields[0].equals("PHYS")
                                && Set.of("0", "1").contains(fields[5]), "malformed physical reply");
                    require(!fields[3].equals("Kick"), "native kick has no accepted leg");
                    require(!fields[3].equals("FoundClub"), "native club has no proof");
                    row = new Row(id, Integer.parseInt(fields[2]), Kind.valueOf(fields[3]),
                          Integer.parseInt(fields[4]), fields[5].equals("1"));
                    require(row.kind() != Kind.None || row.marked(), "use PASS for an empty activation");
                }
                var option = order(game, row, tree);
                require(before.equals(frame(bot, hint, policy)), "physical validation changed client state");
                proposed = row;
                plannedFrame = before;
                plannedKick = proof;
                plannedTree = tree;
                plannedHint = hint.getId();
                return option;
            }
        } catch (Exception error) {
            if (error instanceof InterruptedException) Thread.currentThread().interrupt();
            synchronized (this) {
                fail(bot, error);
            }
            throw new LeagueSeat.Refusal("physical decision failed", error);
        }
    }
}
