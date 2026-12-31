/*
 * Copyright (C) 2026 The MegaMek Team. All Rights Reserved.
 *
 * This file is part of MegaMek.
 *
 * MegaMek is free software: you can redistribute it and/or modify
 * it under the terms of the GNU General Public License (GPL),
 * version 3 or (at your option) any later version,
 * as published by the Free Software Foundation.
 *
 * MegaMek is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty
 * of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
 * See the GNU General Public License for more details.
 *
 * A copy of the GPL should have been included with this project;
 * if not, see <https://www.gnu.org/licenses/>.
 */
package megamek.client.bot.princess;

import java.util.List;
import java.util.Vector;

import jakarta.annotation.Nullable;

import megamek.common.actions.EntityAction;
import megamek.common.board.Coords;

import megamek.client.bot.AIType;
import megamek.common.InfantryActionDeclaration;
import megamek.common.enums.GamePhase;
import megamek.common.equipment.Minefield;
import megamek.common.rules.core.CoreMines;
import megamek.common.game.Game;
import megamek.common.moves.MovePath;
import megamek.common.units.Entity;
import megamek.common.units.Mek;

/** Princess with corrections. {@link #isPrincessFixed()} turns them on; {@link Princess} plays without them. */
public class PrincessFixed extends Princess {
    /**
     * A unit that is not on the map yet cannot withdraw from it. Princess never lets a crippled unit enter, so with a zone
     * at the map's edge it stayed outside for the whole game, and its side could not lose. Here it enters, and withdraws
     * from the next round on.
     */
    private final ForcedWithdrawalTracker withdrawals = new ForcedWithdrawalTracker(this) {
        @Override
        public boolean isWithdrawing(Entity entity) {
            return (entity.isDeployed() || (entity.getPosition() != null)) && !isStranded(entity)
                  && super.isWithdrawing(entity);
        }
    };

    /** A crippled 'Mech is left alone while it withdraws. One that is stranded cannot, so it stays a target. */
    private final HonorUtil honor = new HonorUtil() {
        @Override
        public boolean isEnemyBroken(int entityId, int playerId, boolean forcedWithdrawal) {
            return super.isEnemyBroken(entityId, playerId, forcedWithdrawal) && !isStranded(getGame().getEntity(entityId));
        }

        @Override
        public boolean wasEnemyBrokenWhenAttacking(int entityId, int playerId) {
            return super.wasEnemyBrokenWhenAttacking(entityId, playerId) && !isStranded(getGame().getEntity(entityId));
        }

        @Override
        public boolean iAmAPirate() {
            return getBehaviorSettings().iAmAPirate();
        }
    };

    /**
     * Whether the unit is a 'Mech that will never move again and gets no movement turn, as under the Core rules after the
     * loss of both legs. Its crew cannot even abandon it, because that is a move. Princess held its fire and was not
     * shot at, so two Princesses played on without end.
     */
    private static boolean isStranded(@Nullable Entity entity) {
        return (entity instanceof Mek) && entity.isDeployed() && entity.getCrew().isActive() && !entity.isShutDown()
              && entity.isPermanentlyImmobilized(false)
              && !Game.rulesManager.getRulesGame().includeInMovement(GamePhase.MOVEMENT, entity);
    }

    public PrincessFixed(final String name, final String host, final int port) {
        super(name, host, port);
    }

    // A replacement or separately selected fixed client is also a private seat.
    @Override
    public void sendChat(String message) {
        if (!KitCapabilities.privateSeat(getGame()) || "/defeat".equals(message) || "/victory".equals(message))
            super.sendChat(message);
    }

    @Override
    public void sendChat(String message, org.apache.logging.log4j.Level level) {
        if (!KitCapabilities.privateSeat(getGame())) super.sendChat(message, level);
    }

    final void announcePrivateSeat() {
        super.sendChat("Princess Fixed plays this whole game for " + getAIType().displayName() + ": Double Blind is on.");
    }

    /** Keep the planner's hex and choose the closest legal strength. A zero
     * result tells it to try the next site. Only this seat's fields count. */
    public int legalMineDensity(Coords at, int preferred, List<Minefield> pending) {
        int prior = java.util.stream.Stream.concat(getLocalPlayer().getMinefields().stream(), pending.stream())
              .filter(f -> f.getPlayerId() == localPlayerNumber && f.getType() == Minefield.TYPE_CONVENTIONAL
                    && at.equals(f.getCoords())).mapToInt(Minefield::getDensity).sum();
        boolean water = getBoard().getHex(at).containsTerrain(megamek.common.units.Terrains.WATER);
        int best = 0;
        for (int d = 10; d <= 30; d += 10) {
            if (CoreMines.placement(prior, d, water) && (best == 0 || Math.abs(preferred - d) < Math.abs(preferred - best)))
                best = d;
        }
        return best;
    }

    static Entity arrowSpotter(Game g, Entity shooter, megamek.common.units.Targetable aim,
          megamek.common.equipment.AmmoMounted ammo, Vector<EntityAction> bindings) {
        if (!megamek.common.actions.ArtilleryAttackAction.needsArrowSpotter(g, shooter, aim, ammo)) return null;
        Entity best = null;
        int penalty = Integer.MAX_VALUE;
        for (Entity unit : g.getEntitiesVector()) {
            if (unit.getOwnerId() != shooter.getOwnerId() || bindings.stream().anyMatch(a ->
                  a instanceof megamek.common.actions.SpotAction spot
                  && ((spot.getEntityId() == unit.getId()) != (spot.getTargetId() == aim.getId())))) continue;
            var mods = megamek.common.compute.Compute.namedSpotterModifiers(g, shooter, unit, aim);
            if (mods != null && mods.getValue() < penalty) {
                best = unit;
                penalty = mods.getValue();
            }
        }
        return best;
    }

    private final Object clockLock = new Object();
    private TurnStart clockTurn;
    private long expires;

    // A handed-back turn and BotClient's calculation retries share the same allowance.
    public long requestDeadline() {
        Game game = getGame();
        long now = System.nanoTime();
        long allowance = java.util.concurrent.TimeUnit.SECONDS.toNanos(KitCapabilities.stability() ? 50 : 60);
        if (game == null || game.getTurnIndex() < 0 || !isMyTurn()) return now + allowance;
        synchronized (clockLock) {
            if (clockTurn == null || !clockTurn.sameSlot()) {
                clockTurn = turnStart();
                expires = now + allowance;
            }
            return expires;
        }
    }

    // Each piloting check walks the route. Sample the whole list on large
    // maps and in crowded games, keeping every candidate on ordinary sheets.
    static int pathStride(Game game, int paths) {
        if (!KitCapabilities.stability()) return 1;
        var board = game.getBoard();
        long area = (long) board.getWidth() * board.getHeight();
        int units = game.getEntitiesVector().size();
        if (area <= 1024 && units <= 24) return 1;
        long limit = Math.max(16, 256L * 1024 * 12 / Math.max(1024, area) / Math.max(12, units));
        return (int) Math.max(1, Math.ceilDiv(paths, limit));
    }

    // A simultaneous or concealed deployment can look empty to two seats.
    // Give each a different first sample, preserving terrain rank within it.
    // No other seat's orders are consulted and every site stays available.
    @Override
    protected List<Coords> prioritizeDeploymentCoords(Entity unit, List<Coords> sites) {
        var game = getGame();
        if (!KitCapabilities.stability() || !game.getPhase().isDeployment()) return sites;
        if (!game.getPhase().isSimultaneous(game) && !unit.isHidden()
              && !(this instanceof UnifiedNativeBot bot && bot.concealed())) return sites;
        var seats = game.getPlayersList().stream().filter(p -> !p.isObserver())
              .map(p -> p.getId()).sorted().toList();
        int seat = seats.indexOf(unit.getOwnerId());
        if (seat < 0 || seats.size() < 2) return sites;
        var first = new java.util.ArrayList<Coords>(sites.size());
        var rest = new java.util.ArrayList<Coords>();
        for (var at : sites) {
            if ((at.getX() + at.getY()) % seats.size() == seat) first.add(at);
            else rest.add(at);
        }
        first.addAll(rest);
        return first;
    }

    /** The expensive part of fixed deployment is rating every gun from every site. */
    public final long deploymentScoreUntil() {
        if (!KitCapabilities.stability()) return Long.MAX_VALUE;
        return requestDeadline() - java.util.concurrent.TimeUnit.SECONDS.toNanos(4);
    }

    // Record at the packet boundary: even a pass names its actor, and an abandoned plan is not an order.
    boolean logAtSend() {
        return MixedUnits.active(getGame());
    }

    void logMixedOrder(int id, String summary) {
        BotDecisionLog.order(getGame(), id, AIType.PRINCESS_FIXED.displayName(), "princess-fixed", false, "", summary);
    }

    @Override
    public void moveEntity(int id, MovePath path) {
        if (logAtSend()) logMixedOrder(id, UnifiedNativeBot.moveSummary(path));
        super.moveEntity(id, path);
    }

    @Override
    public void deploy(int id, Coords at, int board, int facing, int elevation, List<Entity> loaded, boolean assaultDrop) {
        if (logAtSend()) logMixedOrder(id, "dest=" + at + " f=" + facing);
        super.deploy(id, at, board, facing, elevation, loaded, assaultDrop);
    }

    @Override
    public void sendAttackData(int id, Vector<EntityAction> attacks) {
        if (logAtSend() && id != Entity.NONE) {
            logMixedOrder(id, UnifiedNativeBot.fireSummary(getGame(), attacks));
        }
        super.sendAttackData(id, attacks);
    }

    @Override
    public void sendPrePhaseData(int id) {
        if (logAtSend() && id != Entity.NONE) logMixedOrder(id, "");
        super.sendPrePhaseData(id);
    }

    @Override
    public void sendInfantryActionDeclaration(InfantryActionDeclaration declaration) {
        if (logAtSend()) {
            declaration.committedUnitIds().forEach(id -> logMixedOrder(id, ""));
        }
        super.sendInfantryActionDeclaration(declaration);
    }

    private final MixedReactions reactions = new MixedReactions();

    boolean unloadStranded(Entity unit) {
        BotDecisionLog.order(getGame(), unit.getId(), getAIType().displayName(), "princess-fixed",
              false, "", "unload stranded unit");
        return true;
    }

    public boolean answerMixedReaction() {
        var game = getGame();
        if (!MixedUnits.active(game)) return false;
        var turn = BlindFire.turn(game, localPlayerNumber);
        if (!MixedTurns.special(turn)) return false;
        if (!turn.isValid(localPlayerNumber, game)) return true;
        if (turn instanceof megamek.common.turns.UnloadStrandedTurn unload) {
            if (!reactions.claim(game, turn)) return true;
            int[] chosen = java.util.Arrays.stream(getStrandedEntities())
                  .filter(id -> unload.isValid(localPlayerNumber, game.getEntity(id), game))
                  .filter(id -> unloadStranded(game.getEntity(id))).toArray();
            sendUnloadStranded(chosen);
        } else if (turn instanceof megamek.common.turns.SpecificEntityTurn named) {
            var actor = game.getEntity(named.getEntityNum());
            // A replacement entity packet may be behind the named reaction.
            // Do not consume its duplicate guard until an answer is possible.
            if (actor == null || actor.getOwnerId() != localPlayerNumber) {
                requestFreshTurn();
                return true;
            }
            if (!reactions.claim(game, turn)) return true;
            Vector<EntityAction> actions;
            try {
                actions = MixedReactions.actions(game, actor, named);
            } catch (RuntimeException unavailable) {
                // An empty declaration is a legal reaction on each of these turns.
                actions = new Vector<>();
            }
            BotDecisionLog.order(game, actor.getId(), getAIType().displayName(), "princess-fixed", false, "",
                  UnifiedNativeBot.fireSummary(getGame(), actions));
            super.sendAttackData(actor.getId(), actions);
        }
        flushConn();
        return true;
    }

    private volatile int mustLeave = Entity.NONE;

    // The bot can override handlePacket. Interpose before that first
    // callback, including the server's mid-phase replay on reconnect.
    {
        connectionListener = new PrivatePackets().listener(this, connectionListener);
    }

    @Override
    void announceSpotting(megamek.common.actions.EntityAction spot, Entity actor) {
        if (!BlindFire.privatePhase(getGame())) super.announceSpotting(spot, actor);
    }

    @Override
    public void changePhase(GamePhase next) {
        var previous = getGame().getPhase();
        super.changePhase(next);
        if (previous.isFiring()) BlindFire.release(getGame(), BlindFire.resolved(next));
    }

    private final class Refresh {
        final long token = ++nextRefresh;
        final int index, round;
        final GamePhase phase;
        final Object reports;
        boolean received, finished;

        Refresh(Game game) {
            index = calculationIndex();
            round = game.getCurrentRound();
            phase = game.getPhase();
            reports = game.getAllReports();
        }

        boolean current(Game game) {
            return index == calculationIndex() && round == game.getCurrentRound()
                  && phase == game.getPhase() && reports == game.getAllReports();
        }

        void stop() {
            if (finished) return;
            finished = true;
            megamek.logging.MMLogger.create(PrincessFixed.class).warn(
                  "Empty order refused after state refresh, stopping retries for {} turn {}", phase, index);
        }
    }

    private final Object refreshLock = new Object();
    private Refresh refresh;
    private long nextRefresh;

    boolean expectsRefresh(Object token) {
        synchronized (refreshLock) {
            return refresh != null && !refresh.received && !refresh.finished && refresh.current(getGame())
                  && Long.valueOf(refresh.token).equals(token);
        }
    }

    public void turnState(Object required, boolean reply) { turnState(required, reply, null); }

    public void turnState(Object required, boolean reply, Object token) {
        mustLeave = required instanceof Integer id ? id : Entity.NONE;
        synchronized (refreshLock) {
            if (reply && refresh != null && (Long.valueOf(refresh.token).equals(token)
                  || token == null && !BlindFire.active(getGame())) && refresh.current(getGame()) && !refresh.received && !refresh.finished) {
                refresh.received = true;
                restartAfterRefresh();
            }
        }
    }

    @Override
    protected void requestFreshTurn() {
        Refresh request;
        synchronized (refreshLock) {
            if (refresh != null && refresh.current(getGame())) {
                if (refresh.received) refresh.stop();
                return;
            }
            request = refresh = new Refresh(getGame());
        }
        // A slow server can still answer this request. Never retire or resend it on a timer.
        java.util.concurrent.CompletableFuture.delayedExecutor(10, java.util.concurrent.TimeUnit.SECONDS).execute(() -> {
            synchronized (refreshLock) {
                if (refresh == request && !request.received && request.current(getGame()) && isMyTurn()) {
                    megamek.logging.MMLogger.create(PrincessFixed.class).warn(
                          "Still waiting for a turn refresh after 10 seconds for {} turn {}", request.phase, request.index);
                }
            }
        });
        send(new megamek.common.net.packets.Packet(megamek.common.net.enums.PacketCommand.SENDING_TURNS, true, request.token));
        flushConn();
    }

    @Override
    protected boolean recoverTurn(int index, int previous, boolean simultaneous) {
        if (!emptyReturned(index, previous)) return false;
        requestFreshTurn();
        return true;
    }

    boolean forcedExit(Entity actor, MovePath path) {
        return actor.getId() == mustLeave && actor.getBoardId() == path.getFinalBoardId()
              && java.util.Objects.equals(actor.getPosition(), path.getFinalCoords());
    }

    @Override
    protected MovePath finalMove(MovePath path) {
        Entity actor = path.getEntity();
        if (forcedExit(actor, path)) {
            MovePath exit = BotWire.leaveFallHex(getGame(), actor);
            if (exit != null) {
                if (MixedUnits.active(getGame()) && this instanceof UnifiedNativeBot bot)
                    bot.mixedFailure("its route could not be played");
                return exit;
            }
        }
        return path;
    }

    @Override
    public boolean isPrincessFixed() {
        return true;
    }

    @Override
    public AIType getAIType() {
        return AIType.PRINCESS_FIXED;
    }

    @Override
    public ForcedWithdrawalTracker getForcedWithdrawalTracker() {
        return (withdrawals != null) ? withdrawals : super.getForcedWithdrawalTracker();  // null while Princess is built
    }

    @Override
    public IHonorUtil getHonorUtil() {
        return (honor != null) ? honor : super.getHonorUtil();  // null while Princess is built
    }

    // A walk-on is priced at the DEPLOY step. In extreme temperatures
    // the building shelters infantry inside, not on the roof.
    static void walkOn(Princess owner, MovePath path) {
        var e = path.getEntity();
        var game = path.getGame();
        if (owner instanceof PrincessFixed && KitCapabilities.stability()
              && e instanceof megamek.common.units.Infantry && !path.isJumping()
              && path.getFinalClimbMode() && e.doomedInExtremeTemp()
              && game.getPlanetaryConditions().isExtremeTemperature()
              && game.getBoard(e).getHex(e.getPosition()).containsTerrain(megamek.common.units.Terrains.BUILDING)) {
            path.addStep(megamek.common.enums.MoveStepType.CLIMB_MODE_OFF);
        }
        path.addStep(megamek.common.enums.MoveStepType.DEPLOY);
    }

    @Override
    @Nullable
    MovePath calculateDeploymentPathForMovementPhase(Entity entity) {
        if ((entity != null) && !entity.isDeployed() && withdrawals.isWithdrawing(entity)) {
            entity.setPosition(null);  // left over from a place the server refused
        }
        return super.calculateDeploymentPathForMovementPhase(entity);
    }
}
