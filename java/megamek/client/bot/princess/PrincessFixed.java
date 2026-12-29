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

    // Record at the packet boundary: even a pass names its actor, and an abandoned plan is not an order.
    void logMixedOrder(int id, String summary) {
        BotDecisionLog.order(getGame(), id, AIType.PRINCESS_FIXED.displayName(), "princess-fixed", false, "", summary);
    }

    @Override
    public void moveEntity(int id, MovePath path) {
        if (MixedUnits.active(getGame())) logMixedOrder(id, UnifiedNativeBot.moveSummary(path));
        super.moveEntity(id, path);
    }

    @Override
    public void deploy(int id, Coords at, int board, int facing, int elevation, List<Entity> loaded, boolean assaultDrop) {
        if (MixedUnits.active(getGame())) logMixedOrder(id, "dest=" + at + " f=" + facing);
        super.deploy(id, at, board, facing, elevation, loaded, assaultDrop);
    }

    @Override
    public void sendAttackData(int id, Vector<EntityAction> attacks) {
        if (MixedUnits.active(getGame()) && id != Entity.NONE) {
            logMixedOrder(id, UnifiedNativeBot.fireSummary(getGame(), attacks));
        }
        super.sendAttackData(id, attacks);
    }

    @Override
    public void sendPrePhaseData(int id) {
        if (MixedUnits.active(getGame()) && id != Entity.NONE) logMixedOrder(id, "");
        super.sendPrePhaseData(id);
    }

    @Override
    public void sendInfantryActionDeclaration(InfantryActionDeclaration declaration) {
        if (MixedUnits.active(getGame())) {
            declaration.committedUnitIds().forEach(id -> logMixedOrder(id, ""));
        }
        super.sendInfantryActionDeclaration(declaration);
    }

    private final MixedReactions reactions = new MixedReactions();

    public boolean answerMixedReaction() {
        var game = getGame();
        if (!MixedUnits.active(game)) return false;
        var turn = BlindFire.turn(game, localPlayerNumber);
        if (!MixedTurns.special(turn)) return false;
        if (!turn.isValid(localPlayerNumber, game) || !reactions.claim(game, turn)) return true;
        if (turn instanceof megamek.common.turns.UnloadStrandedTurn unload) {
            int[] chosen = java.util.Arrays.stream(getStrandedEntities())
                  .filter(id -> unload.isValid(localPlayerNumber, game.getEntity(id), game)).toArray();
            for (int id : chosen) BotDecisionLog.order(game, id, getAIType().displayName(), "princess-fixed", false, "", "");
            sendUnloadStranded(chosen);
        } else if (turn instanceof megamek.common.turns.SpecificEntityTurn named) {
            var actor = game.getEntity(named.getEntityNum());
            if (actor == null || actor.getOwnerId() != localPlayerNumber) return true;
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

    // Only an empty order handed back by the server warrants a refresh. Ordinary turn-list
    // broadcasts and calculation retries must never grant another attempt for the same turn.
    private final PrivatePackets privatePackets = new PrivatePackets();

    @Override
    protected void handlePacket(megamek.common.net.packets.Packet packet) {
        if (privatePackets == null || getGame() == null
              || (!BlindFire.enabled(getGame())
                  && packet.command() != megamek.common.net.enums.PacketCommand.SENDING_GAME_SETTINGS)) {
            super.handlePacket(packet);
        }
        else privatePackets.accept(this, getGame(), localPlayerNumber, packet, super::handlePacket);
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
        // An older server may not understand the request. Never resend on a timer.
        java.util.concurrent.CompletableFuture.delayedExecutor(10, java.util.concurrent.TimeUnit.SECONDS).execute(() -> {
            synchronized (refreshLock) {
                if (refresh == request && !request.received && request.current(getGame()) && isMyTurn()) request.stop();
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

    @Override
    @Nullable
    MovePath calculateDeploymentPathForMovementPhase(Entity entity) {
        if ((entity != null) && !entity.isDeployed() && withdrawals.isWithdrawing(entity)) {
            entity.setPosition(null);  // left over from a place the server refused
        }
        return super.calculateDeploymentPathForMovementPhase(entity);
    }
}
