package megamek.client.bot.princess;

import java.io.IOException;
import java.util.*;
import megamek.common.battleArmor.BattleArmor;
import megamek.common.board.Coords;
import megamek.common.compute.Compute;
import megamek.common.enums.MoveStepType;
import megamek.common.game.Game;
import megamek.common.game.GameTurn;
import megamek.common.moves.MovePath;
import megamek.common.options.OptionsConstants;
import megamek.common.turns.SpecificEntityTurn;
import megamek.common.units.*;

/**
 * Large games keep the server's entities and board. Only features of legal
 * paths cross the pipe, never truncated coordinates, IDs or simulator slots.
 * The search budget limits comparisons, not eligibility or the force size.
 */
final class FieldOrders {
    private FieldOrders() {}

    static boolean enabled() { return KitCapabilities.enabled("megamek.bots.noLimits"); }

    // New terrain can appear in play. Keep using the legal menu after the
    // switch so the full planner never resumes with a partial phase history.
    private static final Set<Game> local = Collections.synchronizedSet(Collections.newSetFromMap(new WeakHashMap<>()));
    static void localTerrain(Game g) { local.add(g); }

    static boolean large(Game g) {
        if (!enabled() || g == null) return false;
        var board = g.getBoard();
        if (local.contains(g) || board != null && (long) board.getWidth() * board.getHeight() > 16384) return true;
        var current = g.getEntitiesVector();
        var lost = g.getOutOfGameEntitiesVector();
        return (long) current.size() + lost.size() > LobbyCompatibility.MOST_MEKS
              || current.stream().anyMatch(e -> e.getId() >= 256)
              || lost.stream().anyMatch(e -> e.getId() >= 256);
    }

    static boolean privateMenu(Game g) {
        if (!enabled() || !BlindFire.active(g)) return false;
        var seats = WirePhase.seats(g);
        return g.getOptions().booleanOption(OptionsConstants.RPG_INDIVIDUAL_INITIATIVE)
              || seats.size() != 2 || !seats.getFirst().isEnemyOf(seats.getLast());
    }

    // The first private turn must freeze the same view that later orders will use.
    static boolean firingMenu(Game g) {
        return attackMenu(g) || privateMenu(g) || WindowOrders.reservesOnly(g);
    }

    /**
     * These options change the legal declarations, not just their value. The compact
     * volley assumes indirect modes and a turn for every mobile, conscious Mek.
     * Use the worker's live, individually priced offers for the entire affected
     * phase. Do not switch histories halfway through a declaration sequence.
     */
    static boolean attackMenu(Game g) {
        if (large(g)) return true;
        if (!KitCapabilities.stability()) return false;
        var options = g.getOptions();
        // Tornadoes can forbid whole weapon classes. Have the host check
        // the individual shots and the two possible kicking legs.
        var wind = g.getPlanetaryConditions().getWind();
        if (wind.isTornadoF1ToF3() || wind.isTornadoF4()) return true;
        if (options.booleanOption(OptionsConstants.ADVANCED_GROUND_MOVEMENT_TAC_OPS_STANDING_STILL)) return true;
        // With woods as cover, Compute omits the usual target terrain
        // modifier from kicks as well as shots. Compare the host prices.
        if (options.booleanOption(OptionsConstants.ADVANCED_COMBAT_TAC_OPS_WOODS_COVER)
              && g.getEntitiesVector().stream().anyMatch(e -> !e.isHidden() && MixedUnits.onMap(g,e,e)
                    && g.getBoard(e).getHex(e.getPosition()).containsAnyTerrainOf(Terrains.WOODS, Terrains.JUNGLE)))
            return true;
        // The compact history deals turns only to adjacent, eligible attackers.
        if (g.getPhase().isPhysical()) return options.booleanOption(OptionsConstants.RPG_INDIVIDUAL_INITIATIVE)
              || !options.booleanOption(OptionsConstants.BASE_SKIP_INELIGIBLE_PHYSICAL)
              || options.booleanOption(OptionsConstants.BASE_FRIENDLY_FIRE) || WindowOrders.reservesOnly(g)
              || options.booleanOption(OptionsConstants.ADVANCED_GROUND_MOVEMENT_TAC_OPS_PHYSICAL_ATTACK_PSR)
              || extraPhysicalTurn(g);
        if (!g.getPhase().isFiring()) return false;
        // These sight and cover rules change what can be targeted over terrain.
        if (options.booleanOption(OptionsConstants.ADVANCED_COMBAT_TAC_OPS_LOS1)
              || options.booleanOption(OptionsConstants.ADVANCED_COMBAT_TAC_OPS_PARTIAL_COVER)
              || options.booleanOption(OptionsConstants.ADVANCED_COMBAT_TAC_OPS_DEAD_ZONES)
              || options.booleanOption(OptionsConstants.ADVANCED_GROUND_MOVEMENT_TAC_OPS_CLIMBING)) return true;
        // The compact roster carries a single skill. RPG gunnery uses
        // separate ratings for ballistic, missile and energy weapons.
        if (options.booleanOption(OptionsConstants.RPG_RPG_GUNNERY)
              || !options.booleanOption(OptionsConstants.BASE_INDIRECT_FIRE)
              || options.booleanOption(OptionsConstants.ADVANCED_TAC_OPS_GHOST_TARGET)) return true;
        // Entity.isEligibleForFiring also knows the TSM exception to sprinting.
        return g.getEntitiesVector().stream().anyMatch(e -> e instanceof Mek && !e.isHidden()
              && (e.moved == EntityMovementType.MOVE_SPRINT || e.moved == EntityMovementType.MOVE_VTOL_SPRINT)
              && !e.isEligibleForFiring());
    }

    static boolean squad(Entity e) {
        return SquadOrders.enabled() && e instanceof BattleArmor a && !a.isHidden()
              && a.getImprovedMagneticPulseDisabledTroopers() == 0 && SquadOrders.supportedDesign(a);
    }

    // A structure can give a Mek a turn with no adjacent enemy. The
    // compact history cannot reconstruct that pool from the Mek roster.
    private static boolean extraPhysicalTurn(Game g) {
        if (!g.getBoard().getBuildings().hasMoreElements()) return false;
        for (var e:g.getEntitiesVector()) {
            if (MixedUnits.commanded(e) && MixedUnits.onMap(g,e,e) && !e.isHidden()
                  && e.getDisplacementAttack()==null && e.isEligibleForPhysical() && !MixedUnits.mekOpponent(g,e)) return true;
        }
        return false;
    }

    static boolean entering(Game g, Entity e) {
        return enabled() && g.getPhase().isMovement() && !e.isDeployed() && !e.isDone()
              && !e.isHidden() && MixedUnits.live(e) && (GroundVehicles.commands(e) || squad(e))
              && e.getAllTowedUnits().isEmpty() && Game.rulesManager.getRulesGame().canWalkOnThisRound(e);
    }

    static boolean unknown(Game g) { return local.contains(g); }

    static boolean movementMenu(Game g) {
        return large(g) || grouped(g) || WindowOrders.movement(g);
    }

    // The server expands a lance into individual turns only after its first
    // move. Until then no compact schedule can give every Mek its own slot.
    static boolean grouped(Game g) {
        if (!KitCapabilities.optionsTail() || !enabled() || g == null || !g.getPhase().isMovement()) return false;
        var options = g.getOptions();
        if (!options.booleanOption(OptionsConstants.ADVANCED_GROUND_MOVEMENT_MEK_LANCE_MOVEMENT)
              && !options.booleanOption(OptionsConstants.ADVANCED_GROUND_MOVEMENT_VEHICLE_LANCE_MOVEMENT)) return false;
        // Individual initiative already deals a named turn to each unit.
        // A lance expansion or a fall can then leave surplus slots.
        if (KitCapabilities.stability() && options.booleanOption(OptionsConstants.RPG_INDIVIDUAL_INITIATIVE)) return true;
        var left = new HashMap<Integer,Integer>();
        for (var e : g.getEntitiesVector()) {
            if (!e.isDone() && (e instanceof Mek || e instanceof Tank) && MixedTurns.takes(g, e))
                left.merge(e.getOwnerId(), 1, Integer::sum);
        }
        for (var entry : left.entrySet()) {
            if (entry.getValue() > BlindFire.remaining(g, entry.getKey())) return true;
        }
        return false;
    }

    static boolean moving(Game g, Entity e) {
        return entering(g, e) || MixedUnits.commanded(e) && (movementMenu(g) || WindowOrders.specialPath(g,e))
              || large(g) && GroundVehicles.commands(e) && !(e instanceof VTOL);
    }

    // In a standard unconstrained deal every legal actor is interchangeable.
    // Otherwise find the maximum number of future slots that can be filled
    // with and without this unit. No 64-bit row and no recursive augment.
    static boolean available(Game g, Entity e, int from, GameTurn now) {
        int owner = e.getOwnerId();
        if (e.isDone() || !MixedTurns.takes(g, e) || !now.isValid(owner, e, g)) return false;
        var future = new ArrayList<GameTurn>();
        var turns = g.getTurnsList();
        boolean constrained = false, first = true;
        for (int i = from; i < turns.size(); i++) {
            var turn = turns.get(i);
            if (turn.playerId() != owner || MixedTurns.special(turn)) continue;
            if (first) { first = false; continue; }
            constrained |= turn instanceof SpecificEntityTurn || turn instanceof EntityClassTurn;
            future.add(turn);
        }
        if (!constrained || now instanceof SpecificEntityTurn) return true;
        var units = g.getEntitiesVector().stream().filter(u -> u.getOwnerId() == owner && !u.isDone()
              && MixedTurns.takes(g, u)).toList();
        int without = matches(g, future, units, e, null);
        if (without == future.size()) return true;
        if (!KitCapabilities.stability()) return without == matches(g, future, units, null, null);
        // Count the current slot too. A future named turn for the only
        // eligible actor will be skipped by the server once that actor plays.
        future.add(now);
        return 1 + without == matches(g, future, units, null, now);
    }

    private static int matches(Game g, List<GameTurn> slots, List<Entity> units, Entity excluded, GameTurn now) {
        int[] seat = new int[units.size()], unit = new int[slots.size()];
        Arrays.fill(seat, -1);
        Arrays.fill(unit, -1);
        int count = 0;
        for (int i = 0; i < slots.size(); i++) {
            var queue = new ArrayDeque<Integer>();
            queue.add(i);
            int[] via = new int[units.size()];
            Arrays.fill(via, -1);
            search: while (!queue.isEmpty()) {
                int slot = queue.remove();
                for (int k = 0; k < units.size(); k++) {
                    var candidate = units.get(k);
                    if (via[k] >= 0 || candidate == excluded) continue;
                    var turn = slots.get(slot);
                    if (turn == now ? !turn.isValid(candidate.getOwnerId(), candidate, g)
                          : !MixedTurns.fits(turn, candidate)) continue;
                    via[k] = slot;
                    if (seat[k] >= 0) { queue.add(seat[k]); continue; }
                    for (int at = k; at >= 0;) {
                        int s = via[at], prior = unit[s];
                        seat[at] = s;
                        unit[s] = at;
                        at = prior;
                    }
                    count++;
                    break search;
                }
            }
        }
        return count;
    }

    static boolean eligible(UnifiedNativeBot bot, Entity e) {
        var g = bot.getGame();
        var turn = bot.getMyTurn();
        return turn != null && !MixedTurns.special(turn) && e.getOwnerId() == bot.getLocalPlayer().getId()
              && !e.isDone() && !e.isHidden() && MixedUnits.live(e) && !bot.isRefusedThisPhase(e)
              && turn.isValid(e.getOwnerId(), e, g) && MixedTurns.available(g, e);
    }

    static Entity entryActor(UnifiedNativeBot bot) {
        var g = bot.getGame();
        return g.getEntitiesVector().stream().filter(e -> entering(g, e) && eligible(bot, e))
              .min(Comparator.comparingInt(Entity::getWalkMP)).orElse(null);
    }

    static Entity actor(UnifiedNativeBot bot) {
        var g = bot.getGame();
        // Save the most flexible moves for later. Damage and remaining mobility
        // both affect this estimate, including when all the units are alike.
        return g.getEntitiesVector().stream().filter(e -> eligible(bot, e)
              && (MixedUnits.commanded(e) || GroundVehicles.commands(e) || squad(e))
              && (e.isDeployed() && e.getPosition() != null || BotWire.waiting(g, e) || entering(g, e)))
              .min(Comparator.comparingDouble(e -> e.getWalkMP() + 0.5 * e.getJumpMP()
                    + Math.max(0, e.getTotalArmor()) / (double) Math.max(1, e.getTotalOArmor()))).orElse(null);
    }

    static List<Entity> ballot(Game g, List<Entity> pool) {
        if (!large(g)) return pool;
        int count = Math.max(1, 120 / Math.max(1, g.getEntitiesVector().size()));
        if (pool.size() <= count) return pool;
        // Screen every eligible actor against the position visible to this
        // seat. Never rank a simultaneous shot from a live enemy update.
        Game view = BlindFire.active(g) ? BlindFire.mixedView(g, pool.getFirst()) : g;
        var foes = view.getEntitiesVector().stream().filter(e -> e.isEnemyOf(pool.getFirst())
              && MixedUnits.live(e) && MixedUnits.visible(view, e, pool.getFirst())).toList();
        var score = new HashMap<Integer, Double>();
        for (var candidate : pool) {
            var actor = view.getEntity(candidate.getId());
            if (actor == null || actor.getPosition() == null) throw new IllegalArgumentException("missing field actor");
            double best = 0;
            var guns = battery(actor, true);
            for (var enemy : foes) {
                int d = actor.getPosition().distance(enemy.getPosition());
                int angle = turn(actor.getFacing(), actor.getPosition(), enemy.getPosition());
                double gain = g.getPhase().isPhysical() ? (d <= 1 ? actor.getWeight() : 0) : fire(guns, d);
                best = Math.max(best, (gain + 1.0 / (1 + d)) / (1 + angle * 0.25));
            }
            score.put(candidate.getId(), best);
        }
        return pool.stream().sorted(Comparator.comparingDouble((Entity e) -> score.get(e.getId())).reversed())
              .limit(count).toList();
    }

    private record Choice(Coords pos, int facing, int level, MovePath path) {}
    private record Gun(int power, int range) {}
    private record Force(Coords at, List<Gun> guns) {}
    private static List<Gun> battery(Entity e, boolean own) {
        var out = new ArrayList<Gun>();
        for (var w : e.getWeaponList()) {
            if (w.isMissing() || w.isDestroyed() || w.isBreached() || w.isJammed() || w.isFired()) continue;
            if (own && w.getLinkedAmmo() != null && w.getLinkedAmmo().getUsableShotsLeft() <= 0) continue;
            int range = own ? FlightOrders.range(w) : w.getType().getRanges(w,null)[3];
            int power = GroundVehicles.power(w,own);
            if (range > 0 && power > 0) out.add(new Gun(power, range));
        }
        return out;
    }

    private static int fire(List<Gun> guns, int d) {
        int v = 0;
        for (var gun : guns) if (d <= gun.range) v += gun.power * (d * 3 <= gun.range ? 5 : d * 3 <= gun.range * 2 ? 4 : 3);
        return v;
    }

    private static int turn(int facing, Coords at, Coords target) {
        int diff = Math.abs(at.direction(target) - facing);
        return Math.min(diff, 6 - diff);
    }

    private static Choice choose(UnifiedNativeBot bot, Entity actor, List<Choice> choices) throws Exception {
        if (choices.isEmpty()) throw new IOException("no legal field path");
        var game = bot.getGame();
        var board = game.getBoard(actor);
        var center = new Coords(board.getWidth() / 2, board.getHeight() / 2);
        var foes = game.getEntitiesVector().stream().filter(e -> e.isEnemyOf(actor)
              && MixedUnits.live(e) && MixedUnits.visible(game, e, actor))
              .map(e -> new Force(e.getPosition(), battery(e, false))).toList();
        var guns = battery(actor, true);
        var request = new StringBuilder("FIELD1\t").append(bot.nativeRole()).append('\n');
        for (var c : choices) {
            int attack = 0, incoming = 0;
            int distance = foes.isEmpty() ? c.pos.distance(center) : Integer.MAX_VALUE;
            int angle = turn(c.facing, c.pos, center);
            for (var foe : foes) {
                int d = c.pos.distance(foe.at);
                int diff = turn(c.facing, c.pos, foe.at);
                if (d < distance) { distance = d; angle = diff; }
                if (diff <= 1) attack = Math.max(attack, fire(guns, d));
                incoming += fire(foe.guns, d) * (diff == 3 ? 2 : 1);
            }
            var h = board.getHex(c.pos);
            int cover = Math.max(0, h.terrainLevel(Terrains.WOODS)) + Math.max(0, h.terrainLevel(Terrains.SMOKE));
            int risk = h.containsAnyTerrainOf(Terrains.FIRE, Terrains.MAGMA, Terrains.SWAMP, Terrains.ICE) ? 2 : 0;
            var path = c.path;
            request.append(attack).append('\t').append(incoming).append('\t').append(cover).append('\t')
                  .append(path == null ? 0 : path.getHexesMoved()).append('\t')
                  .append(path == null ? 0 : path.getMpUsed()).append('\t').append(risk).append('\t')
                  .append(distance).append('\t').append(angle).append('\t')
                  .append(path != null && path.getFinalProne() ? 1 : 0).append('\n');
        }
        var turn = bot.getMyTurn();
        var reply = bot.askNative(bot.verifiedExecutable().toString(), request.append("END\n").toString()).split("\t", -1);
        if (reply.length != 2 || !reply[0].equals("FIELD1") || bot.getGame() != game || turn != bot.getMyTurn()
              || game.getEntity(actor.getId()) != actor || !eligible(bot, actor)) throw new IOException("stale field menu");
        return choices.get(Integer.parseInt(reply[1]));
    }

    private static int budget(Game g) {
        return Math.clamp(12288 / Math.max(1, g.getEntitiesVector().size()), 24, 384);
    }

    // Even sampling in the legal zone uses constant space in the area of the map.
    private static List<Choice> sites(Game g, Entity actor) {
        var b = g.getBoard(actor);
        int board = actor.getBoardId(), limit = budget(g);
        long seen = 0;
        var found = new ArrayList<Choice>();
        var sample = new Random(actor.getId());
        // A walk-on also gets a live DEPLOY step check. An entire edge
        // can be built up, so don't discard its ground-floor approaches.
        boolean walkOn = KitCapabilities.stability() && g.getPhase().isMovement() && actor instanceof Mek;
        for (int y = 0; y < b.getHeight(); y++) for (int x = 0; x < b.getWidth(); x++) {
            var at = new Coords(x, y);
            if (!b.isLegalDeployment(at, actor)) continue;
            var h = b.getHex(at);
            if (h == null || !walkOn && h.containsAnyTerrainOf(Terrains.BUILDING, Terrains.BRIDGE)) continue;
            int level = actor instanceof VTOL ? Math.max(1, h.ceiling() - h.getLevel() + 1)
                  : actor.elevationOccupied(h) - h.getLevel();
            if (actor.isLocationProhibited(at, board, level) || actor.isLocationDeadly(at, board)
                  || g.getPlanetaryConditions().whyDeploymentDoomed(actor, g, b, at, level, false) != null
                  || Compute.stackingViolation(g, actor, level, at, board, null, actor.climbMode(), false) != null) continue;
            for (int face = 0; face < 6; face++) {
                long slot = ++seen <= limit ? seen - 1 : sample.nextLong(seen);
                if (slot == found.size()) found.add(new Choice(at, face, level, null));
                else if (slot < limit) found.set((int) slot, new Choice(at, face, level, null));
            }
        }
        return found;
    }

    static boolean deploymentMenu(Game game) {
        if (large(game)) return true;
        if (!KitCapabilities.stability() || !enabled()) return false;
        var board = game.getBoard();
        // Limit the multiplication of whole-roster playouts by unplaced units.
        return game.getEntitiesVector().size() >= 8 || (long) board.getWidth() * board.getHeight() > 1024;
    }

    static NativeDeployment.Placement deploy(UnifiedNativeBot bot) throws Exception {
        var game = bot.getGame();
        var pool = DeployWire.pool(game, bot.getLocalPlayer().getId());
        if (pool.isEmpty()) return null;
        var actor = pool.getFirst();
        var choices = sites(game, actor);
        if (choices.isEmpty() && KitCapabilities.stability()) return null;
        var site = choose(bot, actor, choices);
        return new NativeDeployment.Placement(actor.getId(), site.pos, actor.getBoardId(), site.facing, site.level);
    }

    private static MovePath entryPath(Game game, Entity actor, Choice start) {
        actor.setPosition(start.pos);
        actor.setFacing(start.facing);
        actor.setSecondaryFacing(start.facing, false);
        actor.setElevation(start.level);
        var path = new MovePath(game, actor).addStep(MoveStepType.DEPLOY);
        // A jump-only Mek cannot pay for the ordinary first step.
        if (KitCapabilities.stability() && !path.isMoveLegal() && actor.getJumpMP() > 0)
            return new MovePath(game, actor).addStep(MoveStepType.START_JUMP).addStep(MoveStepType.DEPLOY);
        return path;
    }

    static MovePath move(UnifiedNativeBot bot, Entity actor) throws Exception {
        var game = bot.getGame();
        if (!eligible(bot, actor)) throw new IOException("invalid field actor");
        if (!grouped(game) && WindowOrders.enabled(game) && MixedUnits.commanded(actor)) {
            var path = WindowOrders.move(bot, actor);
            if (path != null) return path;
            if (!eligible(bot, actor) || game != bot.getGame() || game.getEntity(actor.getId()) != actor)
                throw new IOException("stale field fallback");
        }
        return liveMove(bot,actor);
    }

    static MovePath liveMove(UnifiedNativeBot bot, Entity actor) throws Exception {
        var game=bot.getGame();
        if (game.getEntity(actor.getId())!=actor || !eligible(bot,actor)) throw new IOException("stale field actor");
        var before = actor.getPosition();
        int facing = actor.getFacing(), secondary = actor.getSecondaryFacing(), elevation = actor.getElevation();
        boolean entry = !actor.isDeployed(), accepted = false;
        try {
            MovePath root;
            if (entry) {
                var starts = sites(game, actor);
                if (KitCapabilities.stability() && before == null) {
                    // The legal zone alone does not guarantee a way on. The
                    // server accepts an off-board hold if the edge is blocked.
                    starts.removeIf(site -> !entryPath(game, actor, site).isMoveLegal());
                    actor.setPosition(null);
                    actor.setFacing(facing);
                    actor.setSecondaryFacing(secondary, false);
                    actor.setElevation(elevation);
                    if (starts.isEmpty()) return new MovePath(game, actor);
                }
                root = entryPath(game, actor, choose(bot, actor, starts));
            } else root = new MovePath(game, actor);
            var menu = new ArrayList<Choice>();
            paths(game, actor, root, menu, bot.forcedExit(actor,root));
            var path = choose(bot, actor, menu).path;
            if (!path.isMoveLegal() || entry && !path.contains(MoveStepType.DEPLOY)) throw new IOException("expired field path");
            accepted = true;
            return path;
        } finally {
            if (entry && !accepted) {
                actor.setPosition(before);
                actor.setFacing(facing);
                actor.setSecondaryFacing(secondary, false);
                actor.setElevation(elevation);
            }
        }
    }

    private record End(Coords at, int facing, int level, boolean prone, boolean reverse) {}
    // As in MoveStep.canLeaveHexAfterFall. Standing or turning in a
    // stacked hex is not a legal endpoint, but it can begin a legal exit.
    // Test the complete prefix before expanding the ordinary menu.
    private static void exits(Game g, Entity e, ArrayDeque<MovePath> queue) {
        for (int turn : new int[]{0,-1,1,-2,2,-3}) {
            for (var step : List.of(MoveStepType.FORWARDS, MoveStepType.BACKWARDS,
                  MoveStepType.LATERAL_LEFT, MoveStepType.LATERAL_RIGHT)) {
                var p = new MovePath(g, e);
                if (e.isProne()) p.addStep(MoveStepType.GET_UP);
                for (int i=0; i<Math.abs(turn); i++)
                    p.addStep(turn<0 ? MoveStepType.TURN_LEFT : MoveStepType.TURN_RIGHT);
                p.addStep(step);
                if (p.isMoveLegal() && g.getBoard(e).contains(p.getFinalCoords())
                      && !e.getPosition().equals(p.getFinalCoords())) queue.add(p);
            }
        }
    }

    private static void paths(Game g, Entity e, MovePath root, List<Choice> out, boolean mustLeave) {
        var queue = new ArrayDeque<MovePath>();
        var seen = new HashSet<End>();
        var board = g.getBoard(e);
        int limit = budget(g);
        if (mustLeave && e instanceof Mek) exits(g,e,queue);
        boolean leaving = !queue.isEmpty();
        if (!leaving) queue.add(root);
        while (!queue.isEmpty() && out.size() < limit) {
            var p = queue.remove();
            var pos = p.getFinalCoords();
            int facing = p.getFinalFacing();
            if (pos == null || !board.contains(pos) || leaving && pos.equals(e.getPosition())
                  || !p.isMoveLegal() || !seen.add(new End(pos, facing,
                  p.getFinalElevation(), p.getFinalProne(), p.contains(MoveStepType.BACKWARDS)))) continue;
            out.add(new Choice(pos, facing, p.getFinalElevation(), p));
            if (e.isImmobile() || e.isShutDown() || e.getCrew().isUnconscious()
                  || p.getMpUsed() >= (p.isJumping() ? e.getJumpMP() : e.getRunMP())) continue;
            if (p.getFinalProne()) {
                if (e instanceof Mek && p.length() == 0) queue.add(p.clone().addStep(MoveStepType.GET_UP));
                continue;
            }
            for (var step : List.of(MoveStepType.FORWARDS, MoveStepType.TURN_LEFT, MoveStepType.TURN_RIGHT, MoveStepType.BACKWARDS)) {
                if (p.isJumping() && step == MoveStepType.BACKWARDS) continue;
                if (step == MoveStepType.FORWARDS && !board.contains(pos.translated(facing))
                      || step == MoveStepType.BACKWARDS && !board.contains(pos.translated((facing + 3) % 6))) continue;
                var q = p.clone().addStep(step);
                if (q.length() == p.length() + 1 && q.isMoveLegal()) queue.add(q);
            }
        }
    }
}
