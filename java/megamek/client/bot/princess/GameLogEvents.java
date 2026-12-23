package megamek.client.bot.princess;

import com.fasterxml.jackson.databind.node.ArrayNode;
import com.fasterxml.jackson.databind.node.ObjectNode;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Vector;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Consumer;
import megamek.common.Player;
import megamek.common.Team;
import megamek.common.ToHitData;
import megamek.common.actions.AbstractAttackAction;
import megamek.common.actions.ClubAttackAction;
import megamek.common.actions.EntityAction;
import megamek.common.actions.FlipArmsAction;
import megamek.common.actions.KickAttackAction;
import megamek.common.actions.PunchAttackAction;
import megamek.common.actions.RepairWeaponMalfunctionAction;
import megamek.common.actions.SpotAction;
import megamek.common.actions.TorsoTwistAction;
import megamek.common.actions.WeaponAttackAction;
import megamek.common.board.Coords;
import megamek.common.enums.AimingMode;
import megamek.common.equipment.AmmoMounted;
import megamek.common.equipment.Mounted;
import megamek.common.event.GameListenerAdapter;
import megamek.common.event.GameNewActionEvent;
import megamek.common.event.GamePhaseChangeEvent;
import megamek.common.event.GameTurnChangeEvent;
import megamek.common.event.entity.GameEntityChangeEvent;
import megamek.common.event.entity.GameEntityRemoveEvent;
import megamek.common.game.Game;
import megamek.common.moves.MovePath;
import megamek.common.moves.MoveStep;
import megamek.common.units.Entity;
import megamek.common.units.UnitLocation;

/**
 * Writes events.jsonl of the Game Log: what this client is told about every unit, from the network thread. No player or
 * pilot names, chat or report text is read.
 *
 * <p>Format "gamelog-v3". A ZIP holds session.json (map, options that differ from the kit's defaults, roster; "slot", "player" and "id" name a unit),
 * frames.jsonl (every unit's full state whenever it changes in a movement or report phase, and the bots' reasons),
 * events.jsonl, flags.jsonl and review.txt. The kit turns "ejected_pilots_flee" on; "pilotFlee" in each frame says how it was
 * set. Rows of events.jsonl are in the order they happened, and all have type,
 * round, phase and turn. Hexes count from 0; facings run from 0 (north) clockwise.</p>
 * <ul>
 * <li>order: players (player number of each turn of the phase, in order), initiative ([team, last roll])</li>
 * <li>deploy: id, x, y, facing, elevation</li>
 * <li>move: id, path (start, then one [x, y, facing, elevation] per step), x, y, facing, elevation, proneBefore, prone,
 *     hullDown, mp, hexes, moveType, masc, supercharger, done. For units played on this computer also "sent": the steps
 *     as chosen (MegaMek's MoveStepType, such as GET_UP or FLEE), and their planned end. A row whose path has only the
 *     start is a unit that stayed where it was.</li>
 * <li>action: kind (weapon, punch, kick, club, push, charge, dfa, spot, torsoTwist, flipArms, searchlight, findClub,
 *     unjam, repairWeaponMalfunction and so on), id. Attacks add targetType, target, the target's x and y, and tn, the
 *     target number this client works out ("impossible" and "automatic" are possible). Weapons add weapon (equipment
 *     number), name, mode, ammo, ammoName, and for aimed shots aim (location) and aimMode.</li>
 * <li>state: id, and those of prone, hullDown, shutdown, shutdownChosen, searchlight, destroyed, unconscious that
 *     changed outside a move</li>
 * <li>removed: id, condition (MegaMek's IEntityRemovalConditions)</li>
 * </ul>
 * <p>Not in it: dice, hits and damage per attack (frames.jsonl shows the damage), the steps of a unit played on another
 * computer (its path is there), and mode changes of equipment other than a firing weapon's,
 * dodging.</p>
 */
public final class GameLogEvents extends GameListenerAdapter {
    private static volatile boolean recording;
    private static final Map<Integer, ObjectNode> SENT = new ConcurrentHashMap<>();

    private final Consumer<ObjectNode> out;
    private String ordered = "";

    GameLogEvents(Consumer<ObjectNode> out) {
        this.out = out;
    }

    static void recording(boolean on) {
        recording = on;
        SENT.clear();
    }

    /** Called when a player or bot on this computer sends a move. */
    public static void moveSent(int id, MovePath path) {
        if (!recording || path == null) {
            return;
        }
        try {
            ObjectNode row = GameLogCapture.JSON.createObjectNode();
            ArrayNode steps = row.putArray("steps");
            boolean masc = false;
            boolean supercharger = false;
            for (MoveStep step : path.getStepVector()) {
                steps.add(step.getType().name());
                masc |= step.isUsingMASC();
                supercharger |= step.isUsingSupercharger();
            }
            Coords end = path.getFinalCoords();
            if (end != null) {
                row.put("x", end.getX()).put("y", end.getY());
            }
            row.put("facing", path.getFinalFacing()).put("mp", path.getMpUsed());
            row.put("moveType", path.getLastStepMovementType().name());
            row.put("masc", masc).put("supercharger", supercharger);
            SENT.put(id, row);
        } catch (RuntimeException ignored) {
            // Recording must never disturb play.
        }
    }

    private interface Row {
        ObjectNode make();
    }

    private void write(Row row) {
        try {
            ObjectNode made = row.make();
            if (made != null) {
                out.accept(made);
            }
        } catch (RuntimeException ignored) {
            // Recording must never disturb play.
        }
    }

    private static ObjectNode row(Game game, String type) {
        return GameLogCapture.JSON.createObjectNode().put("type", type).put("round", game.getCurrentRound())
            .put("phase", game.getPhase().name()).put("turn", game.getTurnIndex());
    }

    @Override
    public void gamePhaseChange(GamePhaseChangeEvent event) {
        ordered = "";
    }

    /** The order of turns in this phase, by player number, and the initiative rolls. */
    @Override
    public void gameTurnChange(GameTurnChangeEvent event) {
        write(() -> {
            if (!(event.getSource() instanceof Game game)) {
                return null;
            }
            String key = game.getCurrentRound() + "/" + game.getPhase();
            if (key.equals(ordered) || game.getTurnsList().isEmpty()) {
                return null;
            }
            ordered = key;
            ObjectNode row = row(game, "order");
            ArrayNode players = row.putArray("players");
            game.getTurnsList().forEach(turn -> players.add(turn.playerId()));
            ArrayNode initiative = row.putArray("initiative");
            for (Team team : game.getTeams()) {
                var roll = team.getInitiative();
                if (roll != null && roll.size() > 0) {
                    initiative.addArray().add(team.getId()).add(roll.getRoll(roll.size() - 1));
                }
            }
            return row;
        });
    }

    @Override
    public void gameEntityChange(GameEntityChangeEvent event) {
        write(() -> change(event.getEntity(), event.getOldEntity(), event.getMovePath()));
    }

    /** A unit left the game. "condition" is MegaMek's IEntityRemovalConditions number. */
    @Override
    public void gameEntityRemove(GameEntityRemoveEvent event) {
        write(() -> event.getSource() instanceof Game game && event.getEntity() != null
            ? row(game, "removed").put("id", event.getEntity().getId()).put("condition", event.getEntity().getRemovalCondition())
            : null);
    }

    private static ObjectNode change(Entity now, Entity before, Vector<UnitLocation> path) {
        if (now == null || before == null || now == before || now.getGame() == null) {
            return null;
        }
        Game game = now.getGame();
        if (!before.isDeployed() && now.isDeployed() && now.getPosition() != null) {
            return place(row(game, "deploy").put("id", now.getId()), now);
        }
        boolean walked = path != null && !path.isEmpty();
        if (game.getPhase().isMovement() && (walked || (now.isDone() && !before.isDone()))) {
            ObjectNode row = row(game, "move").put("id", now.getId());
            ArrayNode hexes = row.putArray("path");
            if (before.getPosition() != null) {
                hexes.addArray().add(before.getPosition().getX()).add(before.getPosition().getY())
                    .add(before.getFacing()).add(before.getElevation());
            }
            if (walked) {
                for (UnitLocation at : path) {
                    if (at.coords() != null) {
                        hexes.addArray().add(at.coords().getX()).add(at.coords().getY()).add(at.facing()).add(at.elevation());
                    }
                }
            }
            place(row, now);
            row.put("proneBefore", before.isProne()).put("prone", now.isProne()).put("hullDown", now.isHullDown())
                .put("mp", now.mpUsed).put("hexes", now.delta_distance)
                .put("moveType", now.moved == null ? "MOVE_NONE" : now.moved.name())
                .put("masc", now.isMASCUsed()).put("supercharger", now.isSuperchargerUsed()).put("done", now.isDone());
            ObjectNode sent = SENT.remove(now.getId());
            if (sent != null) {
                row.set("sent", sent);
            }
            return row;
        }
        ObjectNode row = row(game, "state").put("id", now.getId());
        int size = row.size();
        changed(row, "prone", before.isProne(), now.isProne());
        changed(row, "hullDown", before.isHullDown(), now.isHullDown());
        changed(row, "shutdown", before.isShutDown(), now.isShutDown());
        changed(row, "shutdownChosen", before.isManualShutdown(), now.isManualShutdown());
        changed(row, "searchlight", before.isUsingSearchlight(), now.isUsingSearchlight());
        changed(row, "destroyed", before.isDestroyed() || before.isDoomed(), now.isDestroyed() || now.isDoomed());
        if (now.getCrew() != null && before.getCrew() != null) {
            changed(row, "unconscious", before.getCrew().isUnconscious(), now.getCrew().isUnconscious());
        }
        return row.size() == size ? null : row;
    }

    private static ObjectNode place(ObjectNode row, Entity unit) {
        if (unit.getPosition() != null) {
            row.put("x", unit.getPosition().getX()).put("y", unit.getPosition().getY());
        }
        return row.put("facing", unit.getFacing()).put("elevation", unit.getElevation());
    }

    private static void changed(ObjectNode row, String name, boolean before, boolean now) {
        if (before != now) {
            row.put(name, now);
        }
    }

    @Override
    public void gameNewAction(GameNewActionEvent event) {
        write(() -> event.getSource() instanceof Game game ? action(game, event.getAction()) : null);
    }

    private static ObjectNode action(Game game, EntityAction action) {
        if (action == null) {
            return null;
        }
        String kind = action.getClass().getSimpleName().replaceAll("(Attack)?Action$", "");
        ObjectNode row = row(game, "action")
            .put("kind", kind.substring(0, 1).toLowerCase(Locale.ROOT) + kind.substring(1)).put("id", action.getEntityId());
        Entity unit = game.getEntity(action.getEntityId());
        if (action instanceof AbstractAttackAction attack) {
            target(row, attack.getTargetType(), attack.getTargetId(), attack.getTarget(game));
        } else if (action instanceof SpotAction spot) {
            target(row, spot.getTargetType(), spot.getTargetId(), spot.getTarget(game));
        }
        if (action instanceof WeaponAttackAction shot && unit != null) {
            weapon(row, unit, shot);
        } else if (action instanceof PunchAttackAction punch) {
            row.put("limb", side(punch.getArm()));
        } else if (action instanceof KickAttackAction kick) {
            row.put("limb", side(kick.getLeg()));
        } else if (action instanceof ClubAttackAction club && club.getClub() != null) {
            row.put("name", club.getClub().getType().getShortName()).put("twoHanded", club.isZweihandering());
        } else if (action instanceof TorsoTwistAction twist) {
            row.put("facing", twist.getFacing());
        } else if (action instanceof FlipArmsAction flip) {
            row.put("flipped", flip.getIsFlipped());
        } else if (action instanceof RepairWeaponMalfunctionAction repair) {
            row.put("weapon", repair.getWeaponId());
        }
        targetNumber(row, game, action);
        return row;
    }

    private static void target(ObjectNode row, int type, int id, megamek.common.units.Targetable target) {
        row.put("targetType", type).put("target", id);
        if (target != null && target.getPosition() != null) {
            row.put("x", target.getPosition().getX()).put("y", target.getPosition().getY());
        }
    }

    private static void weapon(ObjectNode row, Entity unit, WeaponAttackAction shot) {
        row.put("weapon", shot.getWeaponId());
        Mounted<?> weapon = unit.getEquipment(shot.getWeaponId());
        if (weapon != null) {
            row.put("name", weapon.getType().getShortName());
            if (weapon.getModesCount() > 0 && !weapon.curMode().getName().isBlank()) {
                row.put("mode", weapon.curMode().getName());
            }
            Mounted<?> ammo = shot.getAmmoId() >= 0 ? unit.getEquipment(shot.getAmmoId()) : weapon.getLinked();
            if (ammo instanceof AmmoMounted) {
                row.put("ammo", unit.getEquipmentNum(ammo)).put("ammoName", ammo.getType().getShortName());
            }
        }
        if (shot.getAimingMode() != null && shot.getAimingMode() != AimingMode.NONE) {
            row.put("aim", shot.getAimedLocation()).put("aimMode", shot.getAimingMode().name());
        }
    }

    private static String side(int limb) {
        return switch (limb) {
            case 0 -> "both";
            case 1 -> "left";
            case 2 -> "right";
            case 3 -> "leftRear";
            case 4 -> "rightRear";
            default -> Integer.toString(limb);
        };
    }

    /** The target number as this client works it out when the attack is declared. */
    private static void targetNumber(ObjectNode row, Game game, EntityAction action) {
        try {
            if (action.getClass().getMethod("toHit", Game.class).invoke(action, game) instanceof ToHitData hit) {
                int value = hit.getValue();
                if (value == ToHitData.IMPOSSIBLE || value == ToHitData.AUTOMATIC_FAIL) {
                    row.put("tn", "impossible");
                } else if (value == ToHitData.AUTOMATIC_SUCCESS) {
                    row.put("tn", "automatic");
                } else {
                    row.put("tn", value);
                }
            }
        } catch (ReflectiveOperationException | RuntimeException unknown) {
            // Not an attack, or not worked out here.
        }
    }
}
