package megamek.client.bot.princess;

import java.util.ArrayList;
import java.util.List;
import java.util.Vector;
import java.util.function.Consumer;
import megamek.common.actions.EntityAction;
import megamek.common.enums.GamePhase;
import megamek.common.game.Game;
import megamek.common.game.GameTurn;
import megamek.common.net.enums.PacketCommand;
import megamek.common.net.events.ConnectedEvent;
import megamek.common.net.events.DisconnectedEvent;
import megamek.common.net.events.PacketReceivedEvent;
import megamek.common.net.listeners.ConnectionListener;
import megamek.common.net.packets.Packet;
import megamek.common.units.Entity;

/** Filter before Princess sends the same packet to the client and to Precognition.
 * Keep the authority's indices outside both games. TURN follows SENDING_TURNS. */
final class PrivatePackets {
    private List<GameTurn> raw;
    private List<GameTurn> last;
    private final List<Packet> deferred = new ArrayList<>();
    private boolean restored;
    private Packet joiningRoster;
    private Packet unclaimedTurns;

    // AbstractClient installs its listener at connect time. Keep the same
    // event queue and read game/seat on it, after earlier phase and seat packets.
    ConnectionListener listener(PrincessFixed seat, ConnectionListener client) {
        return new ConnectionListener() {
            @Override public void connected(ConnectedEvent event) { client.connected(event); }
            @Override public void disconnected(DisconnectedEvent event) { client.disconnected(event); }
            @Override public void packetReceived(PacketReceivedEvent event) {
                javax.swing.SwingUtilities.invokeLater(() -> {
                    var g = seat.getGame();
                    if (g != null && event.getPacket() != null)
                        accept(seat, g, seat.getLocalPlayerNumber(), event.getPacket(), seat::handlePacket);
                });
            }
        };
    }

    // Only call on a newly decoded packet or a detached rules copy.
    // Integral rounds identify the design, not a player's ammunition choice.
    private static void redact(Entity e, int owner) {
        if (owner >= 0 && e.getOwnerId() == owner) return;
        for (var w : e.getWeaponList()) {
            var ammo = w.getLinkedAmmo();
            if (ammo != null && ammo.getLocation() != Entity.LOC_NONE) w.setLinked(null);
        }
    }

    static void redact(Game view, int owner) {
        for (var player : view.getPlayersList()) if (player.getId() != owner) player.removeMinefields();
        for (var e : view.getEntitiesVector()) redact(e, owner);
    }

    private static void roster(Object value, int owner) {
        if (value instanceof Iterable<?> list)
            for (var item : list) if (item instanceof Entity e) redact(e, owner);
    }

    // A cold join has no opening snapshot. Never promote the live state to
    // one. Give the fixed fallback only public movement and equipment, using
    // neutral mount settings for declarations that cannot be reconstructed.
    private static void neutralize(Packet packet, int owner) {
        if (!(packet.getObject(0) instanceof List<?> roster)) return;
        for (var item : roster) {
            Entity e = (Entity)item;
            if (e.getOwnerId() == owner) continue;
            e.setDone(false);
            e.setSpotting(false);
            e.setSpotTargetId(Entity.NONE);
            for (var other : roster) e.setNamedSpotter((Entity)other, Entity.NONE);
            e.setAlreadyTwisted(false);
            e.setArmsFlipped(false,false);
            e.setSecondaryFacing(e.getFacing(),false);
            e.setAlreadyTwisted(false);
            for (var w : e.getWeaponList()) {
                if (w.isMekTurretMounted()) w.setFacing(0);
                if (w.getModesCount() > 0) w.setModeImmediately(w.getMode(0).getName());
            }
            redact(e, owner);
        }
    }

    // Native planning requires an open board. The packet privacy boundary also
    // applies when Princess Fixed is playing with only the server's partial view.
    private static boolean privateFiring(Game g) {
        return KitCapabilities.privateSeat(g) && g.getOptions().booleanOption(
              megamek.common.options.OptionsConstants.INIT_SIMULTANEOUS_FIRING);
    }

    @SuppressWarnings("unchecked")
    void accept(PrincessFixed seat, Game g, int owner, Packet p, Consumer<Packet> deliver) {
        if (p.command() == PacketCommand.MULTI_PACKET) {
            for (var item : (List<Packet>)p.getObject(0))
                accept(seat, g, seat == null ? owner : seat.getLocalPlayerNumber(), item, deliver);
            return;
        }
        switch (p.command()) {
            case PLAYER_ADD, PLAYER_UPDATE -> {
                if (p.getObject(1) instanceof megamek.common.Player player && player.getId() != owner)
                    player.removeMinefields();
            }
            case ENTITY_UPDATE -> {
                if (p.getObject(1) instanceof Entity e) redact(e, owner);
            }
            case ENTITY_ADD, ENTITY_MULTI_UPDATE -> roster(p.getObject(0), owner);
            case SENDING_ENTITIES -> {
                roster(p.getObject(0), owner);
                roster(p.getObject(1), owner);
            }
            default -> {}
        }
        // Even a reconnect with no opening snapshot may receive a replay
        // before the first turn. Filter before either client consumes it.
        if (p.command() == PacketCommand.ENTITY_ATTACK && (BlindFire.privatePhase(g)
              || restored && (BlindFire.enabled(g) || privateFiring(g)))) {
            if (owner < 0 || !(p.getObject(0) instanceof List<?> actions)) return;
            var own = new Vector<EntityAction>();
            for (var item : actions) if (item instanceof EntityAction action) {
                var e = g.getEntity(action.getEntityId());
                if (e != null && e.getOwnerId() == owner) own.add(action);
            }
            if (own.isEmpty()) return;
            p = new Packet(p.command(),own,p.getObject(1));
        }
        if (p.command() == PacketCommand.SENDING_GAME_SETTINGS && Boolean.TRUE.equals(p.getObject(1))) {
            restored = true;
            joiningRoster = unclaimedTurns = null;
            deferred.clear();
            last = raw = null;
            BlindFire.release(g, false);
            // A load can replace a firing phase with another in the same round and Game.
            BlindFire.reset(g);
        }
        if (restored && p.command() == PacketCommand.SENDING_ENTITIES
              && p.getObject(3) instanceof List<?> && (BlindFire.enabled(g) || privateFiring(g))) {
            joiningRoster = p;
            return;
        }
        if (p.command() == PacketCommand.PHASE_CHANGE) {
            if (joiningRoster != null) {
                if (p.getObject(0) == GamePhase.FIRING) neutralize(joiningRoster,owner);
                deliver.accept(joiningRoster);
                joiningRoster = null;
            }
            if (!restored && g.getPhase().isFiring()) {
                // Public post-resolution updates must reach both games before the next calculation.
                for (var packet : deferred) deliver.accept(packet);
                // A firing list is paired with TURN. If PHASE_CHANGE comes
                // first, the server was preparing the NEXT phase (notably
                // PHYSICAL after all holds). Restore that list before dispatch.
                if (unclaimedTurns != null && p.getObject(0) instanceof GamePhase next && next.usesTurns()
                      && !next.isFiring()) deliver.accept(unclaimedTurns);
            }
            deferred.clear();
            unclaimedTurns = null;
            last = raw = null;
            restored = false;
        }
        if (owner < 0 || restored || !(BlindFire.active(g) || privateFiring(g) && g.getPhase().isFiring())) {
            deliver.accept(p);
            return;
        }
        switch (p.command()) {
            case ENTITY_UPDATE -> {
                if (p.getObject(1) instanceof Entity e && e.getOwnerId() != owner) {
                    deferred.add(p);
                    return;
                }
            }
            case ENTITY_MULTI_UPDATE -> {
                if (!(p.getObject(0) instanceof List<?> list)) return;
                var others = new Vector<Entity>();
                var own = new Vector<Entity>();
                for (var item : list) if (item instanceof Entity e)
                    (e.getOwnerId() == owner ? own : others).add(e);
                if (!others.isEmpty()) deferred.add(new Packet(p.command(), others));
                if (own.isEmpty()) return;
                p = new Packet(p.command(), own);
            }
            case SENDING_ENTITIES -> {
                // A refresh is a complete roster. Refresh own units without
                // substituting live enemy ammunition links or spotting flags.
                if (p.getObject(0) instanceof List<?> list) {
                    deferred.add(p);
                    var safe = new Vector<Entity>();
                    for (var item : list) {
                        Entity e = (Entity) item;
                        Entity before = g.getEntity(e.getId());
                        if (e.getOwnerId() == owner) safe.add(e);
                        else if (before != null) safe.add(before);
                        else if (!FieldOrders.enabled()) safe.add(e);
                    }
                    p = new Packet(p.command(),safe,p.getObject(1),p.getObject(2),p.getObject(3));
                }
            }
            case SENDING_TURNS -> {
                unclaimedTurns = p;
                raw = List.copyOf((List<GameTurn>) p.getObject(0));
                return;
            }
            case TURN -> {
                unclaimedTurns = null;
                if (raw == null) raw = List.copyOf(g.getTurnsList());
                if (Boolean.TRUE.equals(p.getObject(3)) && !seat.expectsRefresh(p.getObject(4))) return;
                int index = (Integer)p.getObject(0);
                if (index < 0 || index > raw.size()) return;
                List<GameTurn> mine = raw.subList(index,raw.size()).stream().filter(t -> t.playerId() == owner).toList();
                boolean local = Integer.valueOf(owner).equals(p.getObject(1));
                if (!local && last != null && mine.size() == last.size() && !Boolean.TRUE.equals(p.getObject(3))) return;
                last = mine;
                deliver.accept(new Packet(PacketCommand.SENDING_TURNS,new Vector<>(mine)));
                if (mine.isEmpty()) return;
                p = new Packet(PacketCommand.TURN,0,local ? owner : -1,p.getObject(2),p.getObject(3),p.getObject(4));
            }
            default -> {}
        }
        deliver.accept(p);
    }
}
