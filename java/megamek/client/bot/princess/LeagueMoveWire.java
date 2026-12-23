package megamek.client.bot.princess;

import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.HexFormat;
import java.util.IdentityHashMap;
import java.util.Map;
import java.util.function.Consumer;

import megamek.common.net.enums.PacketCommand;
import megamek.common.net.packets.Packet;

/** Matches movement packets to the journal by hash, without keeping them. */
public final class LeagueMoveWire {
    private static final ThreadLocal<Outbound> outgoing = new ThreadLocal<>();
    private static final Map<Packet, Proof> incoming = new IdentityHashMap<>();
    private static final boolean enabled = Boolean.getBoolean("queen.league.moveWire");

    private LeagueMoveWire() {}

    public record Proof(int marshaller, boolean compressed, int length, String digest) {
        public String row() { return marshaller + "\t" + compressed + "\t" + length + "\t" + digest; }
    }

    public static final class Outbound implements AutoCloseable {
        private final Packet packet;
        private final Consumer<Proof> record;
        private boolean observed;

        private Outbound(Packet packet, Consumer<Proof> record) {
            this.packet = packet;
            this.record = record;
        }

        @Override
        public void close() {
            outgoing.remove();
            if (!observed) throw new LeagueEvidence.Refusal("movement packet did not reach serialization");
        }
    }

    public static Outbound expect(Packet packet, Consumer<Proof> record) {
        if (!enabled || packet.command() != PacketCommand.ENTITY_MOVE || outgoing.get() != null) {
            throw new LeagueEvidence.Refusal("invalid nested or disabled movement transport capture");
        }
        var scope = new Outbound(packet, record);
        outgoing.set(scope);
        return scope;
    }

    /** Called before the packet enters the send queue. */
    public static void sent(Packet packet, int marshaller, boolean compressed, byte[] payload) {
        if (!enabled || packet.command() != PacketCommand.ENTITY_MOVE) return;
        var scope = outgoing.get();
        if (scope == null || scope.packet != packet || scope.observed) {
            throw new LeagueEvidence.Refusal("unbound outgoing movement payload");
        }
        scope.record.accept(proof(marshaller, compressed, payload));
        scope.observed = true;
    }

    /** Called after the packet is decoded and before its event is queued. */
    public static synchronized void received(Packet packet, int marshaller, boolean compressed, byte[] payload) {
        if (!enabled || packet.command() != PacketCommand.ENTITY_MOVE) return;
        if (incoming.size() >= 32 || incoming.containsKey(packet)) {
            throw new LeagueEvidence.Refusal("unbound or excessive incoming movement payloads");
        }
        incoming.put(packet, proof(marshaller, compressed, payload));
    }

    public static synchronized Proof claim(Packet packet) {
        var value = incoming.remove(packet);
        if (value == null) throw new LeagueEvidence.Refusal("missing or already consumed movement payload");
        return value;
    }

    private static Proof proof(int marshaller, boolean compressed, byte[] payload) {
        if (marshaller < 0 || payload == null || payload.length == 0) {
            throw new LeagueEvidence.Refusal("empty or malformed movement payload");
        }
        try {
            var hash = MessageDigest.getInstance("SHA-256").digest(payload);
            return new Proof(marshaller, compressed, payload.length, HexFormat.of().formatHex(hash));
        } catch (NoSuchAlgorithmException error) {
            throw new AssertionError(error);
        }
    }
}
