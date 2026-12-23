package megamek.client.bot.princess;

import java.util.Set;
import java.util.StringJoiner;
import megamek.common.Hex;
import megamek.common.game.Game;
import megamek.common.options.OptionsConstants;
import megamek.common.rules.core.CoreRulesManager;
import megamek.common.units.BipedMek;
import megamek.common.units.Entity;
import megamek.common.units.EntityMovementType;
import megamek.common.units.Mek;
import megamek.common.units.Terrains;

/** FIRE1 request. It has the LIVE1 map layout. */
final class FireWire {
    static final int[] LOC = { Mek.LOC_HEAD, Mek.LOC_CENTER_TORSO, Mek.LOC_LEFT_TORSO,
        Mek.LOC_RIGHT_TORSO, Mek.LOC_LEFT_ARM, Mek.LOC_RIGHT_ARM, Mek.LOC_LEFT_LEG, Mek.LOC_RIGHT_LEG };
    private static final Set<String> POLICIES = Set.of("queen", "princess", "legacy", "v4");
    static void require(boolean condition, String reason) {
        if (!condition) throw new IllegalArgumentException(reason);
    }
    private static int bit(boolean value) { return value ? 1 : 0; }
    private static int mode(EntityMovementType movement) {
        return switch (movement) {
            case MOVE_NONE -> 0;
            case MOVE_WALK -> 1;
            case MOVE_RUN -> 2;
            case MOVE_JUMP -> 3;
            default -> throw new IllegalArgumentException("movement " + movement);
        };
    }
    private static int level(Hex h, int type) {
        return h.containsTerrain(type) ? h.terrainLevel(type) : 0;
    }
    private static void unit(StringBuilder b, Entity m, Entity actor) {
        require(m instanceof BipedMek && m.getBoardId() == actor.getBoardId() && !m.isAirborne()
                && m.isDeployed() && m.getPosition() != null && !m.isOffBoard(), "unsupported unit " + m.getId());
        String name = m.getShortNameRaw();
        require(!name.isBlank() && name.chars().noneMatch(Character::isISOControl), "unit name");
        StringJoiner armor = new StringJoiner(","), internal = new StringJoiner(",");
        StringJoiner crit = new StringJoiner(","), ammo = new StringJoiner(",");
        boolean damaged = false;
        for (int loc : LOC) {
            armor.add(Integer.toString(Math.max(0, m.getArmor(loc))));
            internal.add(Integer.toString(Math.max(0, m.getInternal(loc))));
            int mask = 0;
            for (int i = 0; i < m.getNumberOfCriticalSlots(loc); i++) {
                var slot = m.getCritical(loc, i);
                if (slot != null && slot.isDamaged()) mask |= 1 << i;
            }
            damaged |= mask != 0;
            crit.add(Integer.toString(mask));
        }
        for (int i = 1; i <= 3; i++) armor.add(Integer.toString(Math.max(0, m.getArmor(LOC[i], true))));
        for (var bin : m.getAmmo()) ammo.add(Integer.toString(bin.getUsableShotsLeft()));
        var pilot = m.getCrew();
        b.append("UNIT\t").append(m.getId()).append('\t').append(bit(actor.isEnemyOf(m))).append('\t')
         .append(name).append('\t').append(m.getPosition().getX()).append('\t').append(m.getPosition().getY())
         .append('\t').append(m.getFacing()).append('\t').append(pilot.getGunnery()).append('\t')
         .append(pilot.getPiloting()).append('\t').append(m.heat).append('\t').append(bit(m.isProne()))
         .append('\t').append(bit(m.isShutDown())).append('\t').append(bit(pilot.isUnconscious())).append('\t')
         .append(pilot.getHits()).append('\t').append(1).append('\t').append(mode(m.moved))
         .append('\t').append(m.delta_distance).append('\t').append(m.mpUsed).append('\t').append(armor)
         .append('\t').append(internal).append('\t').append(m.getWalkMP()).append('\t').append(m.getRunMP())
         .append('\t').append(m.getJumpMP()).append('\t').append(bit(damaged)).append('\t')
         .append(ammo.length() == 0 ? "-" : ammo.toString()).append('\t').append(crit).append('\n');
    }

    static String snapshot(Game g, Entity actor, String policy) {
        return snapshot(g, actor, policy, false);
    }
    static String snapshot(Game g, Entity actor, String policy, boolean physical) {
        require(POLICIES.contains(policy), "unknown policy");
        require(OptionsConstants.RULES_CORE.equals(g.getOptions().stringOption(OptionsConstants.RULES_SYSTEM))
                && Game.rulesManager != null && Game.rulesManager.getClass() == CoreRulesManager.class
                && !g.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND), "requires open Core");
        require((physical ? g.getPhase().isPhysical() : g.getPhase().isFiring())
                && g.getTurn() != null && g.getTurn().isValid(actor.getOwnerId(), actor, g)
                && actor.isDeployed() && !actor.isDone() && actor.getPosition() != null
                && (physical ? actor.isEligibleForPhysical() : actor.isEligibleForFiring())
                && !actor.isImmobile() && !actor.isProne(), "inactive actor");
        var board = g.getBoard(actor);
        StringBuilder b = new StringBuilder(16384);
        b.append(physical ? "PHYS1\t" : "FIRE1\t").append(policy).append('\t').append(g.getCurrentRound()).append('\t')
         .append(actor.getId()).append('\t').append(board.getWidth()).append('\t').append(board.getHeight()).append('\n');
        for (int y = 0; y < board.getHeight(); y++) for (int x = 0; x < board.getWidth(); x++) {
            var h = board.getHex(x, y);
            for (int k : h.getTerrainTypes()) {
                switch (k) {
                    case Terrains.WOODS, Terrains.WATER, Terrains.ROUGH, Terrains.PAVEMENT, Terrains.ROAD,
                         Terrains.FLUFF, Terrains.GROUND_FLUFF, Terrains.ROAD_FLUFF, Terrains.WATER_FLUFF,
                         Terrains.INCLINE_TOP, Terrains.INCLINE_BOTTOM, Terrains.INCLINE_HIGH_TOP,
                         Terrains.INCLINE_HIGH_BOTTOM, Terrains.FOLIAGE_ELEV, Terrains.DEPLOYMENT_ZONE -> {}
                    default -> throw new IllegalArgumentException("unsupported terrain " + k + " at " + x + "," + y);
                }
            }
            require(!h.containsTerrain(Terrains.WATER), "wet board");
            int woods = level(h, Terrains.WOODS);
            require(woods <= 2 && level(h, Terrains.ROUGH) <= 1, "extreme terrain");
            b.append("HEX\t").append(x).append('\t').append(y).append('\t').append(h.getLevel()).append('\t')
             .append(woods).append('\t').append(level(h, Terrains.WATER)).append('\t')
             .append(bit(h.containsTerrain(Terrains.ROUGH))).append('\t')
             .append(bit(h.containsTerrain(Terrains.ROAD) || h.containsTerrain(Terrains.PAVEMENT))).append('\n');
        }
        for (Entity m : g.getEntitiesVector()) {
            if (m.isDestroyed() || m.isDoomed() || m.getCrew().isDead()) continue;
            unit(b, m, actor);
        }
        return b.toString();
    }
}
