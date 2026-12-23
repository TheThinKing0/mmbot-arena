package megamek.client.bot.princess;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.security.MessageDigest;
import java.util.HexFormat;
import java.util.List;

import megamek.common.Player;
import megamek.common.actions.*;
import megamek.common.board.Coords;
import megamek.common.game.Game;
import megamek.common.net.enums.PacketCommand;
import megamek.common.net.packets.Packet;
import megamek.common.units.Entity;
import megamek.common.units.Targetable;

/** Journal of the orders sent and received. */
public final class LeagueEvidence {
    private LeagueEvidence() {}

    public static final class Refusal extends Error {
        public Refusal(String message) { super(message); }
        Refusal(String message, Exception cause) { super(message, cause); }
    }

    public record Displacement(int actor, int target, boolean dfa, Coords hex) {}
    private record Movement(String body, Displacement displacement) {}

    public record Order(int round, String phase, int slot, int player, int actor, String body,
                        Displacement displacement) {
        public String row() {
            return round + "\t" + phase + "\t" + slot + "\t0\t" + seat(player) + "\t" + actor + "\t" + digest(body);
        }
    }

    public static String seat(int player) {
        return switch (player) {
            case 1 -> "Player";
            case 2 -> "Queen";
            default -> throw new Refusal("invalid player in league evidence");
        };
    }

    public static boolean declaration(Packet packet) {
        return packet.command() == PacketCommand.ENTITY_MOVE || packet.command() == PacketCommand.ENTITY_ATTACK;
    }

    public static Order capture(Game game, int player, Packet packet) {
        Order order = prepare(game, player, packet);
        return order.phase().equals("MOVE") ? bindMovement(order, LeagueMoveWire.claim(packet)) : order;
    }

    public static Order bindMovement(Order order, LeagueMoveWire.Proof proof) {
        if (!order.phase().equals("MOVE")) throw new Refusal("movement proof supplied for an attack");
        return new Order(order.round(), order.phase(), order.slot(), order.player(), order.actor(),
                "MOVE-PAYLOAD-1\t" + proof.row(), order.displacement());
    }

    public static Order prepare(Game game, int player, Packet packet) {
        try {
            seat(player);
            int actor = packet.getIntValue(0);
            Entity unit = game.getEntity(actor);
            var phase = game.getPhase();
            String kind = packet.command() == PacketCommand.ENTITY_MOVE && phase.isMovement() ? "MOVE"
                    : packet.command() == PacketCommand.ENTITY_ATTACK && phase.isFiring() ? "FIRE"
                    : packet.command() == PacketCommand.ENTITY_ATTACK && phase.isPhysical() ? "PHYS" : "";
            if (kind.isEmpty() || unit == null || unit.getOwnerId() != player || phase.isSimultaneous(game)
                    || game.getTurn() == null || game.getTurn().playerId() != player || game.getTurnIndex() < 0) {
                throw new Refusal("order outside authenticated turn");
            }
            Movement movement = kind.equals("MOVE") ? movement(game, packet, actor) : null;
            return new Order(game.getCurrentRound(), kind, game.getTurnIndex(), player, actor,
                    movement == null ? attacks(game, packet.getEntityActionList(1)) : movement.body(),
                    movement == null ? null : movement.displacement());
        } catch (Exception error) {
            throw new Refusal("malformed league declaration", error);
        }
    }

    private static String position(Coords coords) {
        return coords == null ? "-" : coords.getX() + ":" + coords.getY();
    }

    private static Movement movement(Game game, Packet packet, int actor) throws Exception {
        var path = packet.getMovePath(1);
        if (path == null) throw new Refusal("missing movement path");
        var out = new StringBuilder().append(path.isCareful()).append(',').append(path.isDeclaredRun()).append('\n');
        Displacement displacement = null;
        for (var step : path.getStepVector()) {
            if (step == null || step.getType() == null) throw new Refusal("untyped movement step");
            if (step.getType() == megamek.common.enums.MoveStepType.CHARGE
                    || step.getType() == megamek.common.enums.MoveStepType.DFA) {
                var target = step.getTarget(game);
                if (displacement != null || step != path.getLastStep() || target == null
                        || target.getTargetType() != Targetable.TYPE_ENTITY
                        || step.getPosition() == null || !step.getPosition().equals(target.getPosition())) {
                    throw new Refusal("unsupported movement attack target");
                }
                displacement = new Displacement(actor, target.getId(), step.getType().name().equals("DFA"),
                        target.getPosition());
                out.append("CD,").append(displacement.target()).append(',').append(displacement.dfa())
                        .append(',').append(position(displacement.hex())).append('\n');
            }
            out.append(step.getType().name()).append(',').append(position(step.getPosition()))
                    .append(',').append(step.getFacing()).append(',').append(step.getElevation())
                    .append(',').append(step.getMpUsed()).append(',').append(step.isProne()).append('\n');
        }
        return new Movement(out.toString(), displacement);
    }

    public static Displacement displacement(DisplacementAttackAction action) {
        if (!(action instanceof ChargeAttackAction || action instanceof DfaAttackAction)
                || action.getTargetType() != Targetable.TYPE_ENTITY || action.getTargetPos() == null) {
            throw new Refusal("unsupported committed movement attack");
        }
        return new Displacement(action.getEntityId(), action.getTargetId(), action instanceof DfaAttackAction,
                action.getTargetPos());
    }

    public static String attacks(Game game, List<EntityAction> actions) {
        var out = new StringBuilder();
        for (var action : actions) {
            out.append(action.getClass().getSimpleName()).append(',').append(action.getEntityId());
            switch (action) {
                case TorsoTwistAction twist -> out.append(',').append(twist.getFacing());
                case FlipArmsAction flip -> out.append(',').append(flip.getIsFlipped());
                case SpotAction spot -> out.append(',').append(spot.getTargetType()).append(',').append(spot.getTargetId());
                case WeaponAttackAction shot -> out.append(',').append(shot.getTargetType()).append(',').append(shot.getTargetId())
                        .append(',').append(shot.getWeaponId()).append(',').append(shot.getAmmoId())
                        .append(',').append(shot.getAmmoCarrier()).append(',').append(shot.getAmmoMunitionType())
                        .append(',').append(shot.getAimedLocation()).append(',').append(shot.getAimingMode())
                        .append(',').append(shot.getOtherAttackInfo()).append(',').append(shot.isStrafing())
                        .append(',').append(shot.isStrafingFirstShot()).append(',').append(shot.isPointblankShot());
                case PushAttackAction push -> target(out, push).append(',').append(position(push.getTargetPos()));
                case PunchAttackAction punch -> target(out, punch).append(',').append(punch.getArm())
                        .append(',').append(punch.isZweihandering())
                        .append(',').append(punch.isBladeExtended(PunchAttackAction.LEFT))
                        .append(',').append(punch.isBladeExtended(PunchAttackAction.RIGHT));
                case KickAttackAction kick -> target(out, kick).append(',').append(kick.getLeg());
                case ClubAttackAction club -> target(out, club)
                        .append(',').append(LeagueTreeClub.found(club.getClub()) ? LeagueTreeClub.accepted(game, club)
                              : game.getEntity(club.getEntityId()).getEquipmentNum(club.getClub()))
                        .append(',').append(club.isZweihandering());
                case FindClubAction ignored -> {
                    if (!game.getPhase().isFiring()) {
                        throw new Refusal("unsupported attack class " + action.getClass().getName());
                    }
                }
                default -> throw new Refusal("unsupported attack class " + action.getClass().getName());
            }
            out.append('\n');
        }
        return out.toString();
    }

    private static StringBuilder target(StringBuilder out, AbstractAttackAction attack) {
        return out.append(',').append(attack.getTargetType()).append(',').append(attack.getTargetId());
    }

    static String digest(String body) {
        try {
            return HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(body.getBytes(StandardCharsets.UTF_8)));
        } catch (Exception error) {
            throw new AssertionError(error);
        }
    }

    public static String terminal(int player, int team) {
        if (player == Player.PLAYER_NONE && team == Player.TEAM_NONE) return "draw\t-";
        if (player == Player.PLAYER_NONE) return "victory\t" + seat(team);
        if (team != Player.TEAM_NONE && team != player) throw new Refusal("conflicting terminal winner");
        return "victory\t" + seat(player);
    }

    public static String movementState(Game game) {
        return game.getEntitiesVector().stream().sorted(java.util.Comparator.comparingInt(Entity::getId))
                .map(unit -> unit.getId() + ":" + unit.getOwnerId() + ":" + position(unit.getPosition())
                      + ":" + unit.getFacing() + ":" + unit.mpUsed + ":" + unit.delta_distance
                      + ":" + unit.isProne() + ":" + unit.isDone())
                .collect(java.util.stream.Collectors.joining(","));
    }

    public static void create(Path path, String line) {
        try {
            Files.writeString(path, line + "\n", StandardOpenOption.CREATE_NEW);
        } catch (IOException error) {
            throw new Refusal("private league journal write failed", error);
        }
    }

    public static void append(Path path, String line) {
        try {
            Files.writeString(path, line + "\n", StandardOpenOption.CREATE, StandardOpenOption.APPEND);
        } catch (IOException error) {
            throw new Refusal("private league journal write failed", error);
        }
    }
}
