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

import jakarta.annotation.Nullable;

import megamek.client.bot.AIType;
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

    private volatile int mustLeave = Entity.NONE;

    // Only an empty order handed back by the server warrants a refresh. Ordinary turn-list
    // broadcasts and calculation retries must never grant another attempt for the same turn.
    private static final class Refresh {
        final int index, round;
        final GamePhase phase;
        final Object reports;
        boolean received, finished;

        Refresh(Game game) {
            index = game.getTurnIndex();
            round = game.getCurrentRound();
            phase = game.getPhase();
            reports = game.getAllReports();
        }

        boolean current(Game game) {
            return index == game.getTurnIndex() && round == game.getCurrentRound()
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

    public void turnState(Object required, boolean reply) {
        mustLeave = required instanceof Integer id ? id : Entity.NONE;
        synchronized (refreshLock) {
            if (reply && refresh != null && refresh.current(getGame()) && !refresh.received && !refresh.finished) {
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
        send(new megamek.common.net.packets.Packet(megamek.common.net.enums.PacketCommand.SENDING_TURNS, true));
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
            if (exit != null) return exit;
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
