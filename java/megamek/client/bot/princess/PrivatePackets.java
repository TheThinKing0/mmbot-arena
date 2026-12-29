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
                if (w.getLinkedAmmo() != null) w.setLinked(null);
                if (w.getModesCount() > 0) w.setModeImmediately(w.getMode(0).getName());
            }
            e.loadAllWeapons();
        }
    }

    @SuppressWarnings("unchecked")
    void accept(PrincessFixed seat, Game g, int owner, Packet p, Consumer<Packet> deliver) {
        if (p.command() == PacketCommand.MULTI_PACKET) {
            for (var item : (List<Packet>)p.getObject(0)) accept(seat, g, owner, item, deliver);
            return;
        }
        if (p.command() == PacketCommand.SENDING_GAME_SETTINGS && Boolean.TRUE.equals(p.getObject(1))) {
            restored = true;
            joiningRoster = unclaimedTurns = null;
            deferred.clear();
            last = raw = null;
            BlindFire.release(g, false);
        }
        if (restored && p.command() == PacketCommand.SENDING_ENTITIES
              && p.getObject(3) instanceof List<?> && BlindFire.enabled(g)) {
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
        if (!BlindFire.active(g) || owner < 0 || !BlindFire.supported(g) || restored) {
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
            case SENDING_ENTITIES -> {
                // A refresh is a complete roster. Refresh own units without
                // substituting live enemy ammunition links or spotting flags.
                if (p.getObject(0) instanceof List<?> list) {
                    deferred.add(p);
                    var safe = new Vector<Entity>();
                    for (var item : list) {
                        Entity e = (Entity) item;
                        Entity before = g.getEntity(e.getId());
                        safe.add(e.getOwnerId() != owner && before != null ? before : e);
                    }
                    p = new Packet(p.command(),safe,p.getObject(1),p.getObject(2),p.getObject(3));
                }
            }
            case ENTITY_ATTACK -> {
                if (p.getObject(0) instanceof List<?> list) {
                    var own = new Vector<EntityAction>();
                    for (var item : list) {
                        var action = (EntityAction)item;
                        var e = g.getEntity(action.getEntityId());
                        if (e != null && e.getOwnerId() == owner) own.add(action);
                    }
                    if (own.isEmpty()) return;
                    p = new Packet(p.command(),own,p.getObject(1));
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
