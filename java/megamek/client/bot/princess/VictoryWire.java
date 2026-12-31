package megamek.client.bot.princess;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Enumeration;
import java.util.List;
import megamek.common.Player;
import megamek.common.equipment.ObjectiveMarker;
import megamek.common.equipment.ObjectiveScoringScheme;
import megamek.common.game.Game;
import megamek.common.options.OptionsConstants;
import megamek.common.units.Entity;

/** Only public lobby rules and scores. The independent server watchdog is never a deadline. */
final class VictoryWire {
    private VictoryWire() {}

    private static final boolean VICTORY = KitCapabilities.enabled("BOT_VICTORY");
    private static final boolean OBJECTIVES = KitCapabilities.enabled("BOT_OBJECTIVES");

    private static int bit(boolean yes) {
        return yes ? 1 : 0;
    }

    private static int option(Game g, String use, String value) {
        return g.getOptions().booleanOption(use) ? g.getOptions().intOption(value) : -1;
    }

    private static void row(StringBuilder b, String key, int... values) {
        b.append(key);
        for (int n : values) b.append('\t').append(n);
        b.append('\n');
    }

    // KillCountVictory uses credited wrecks and carcasses, excluding friendly fire.
    private static void kills(Game g, Entity actor, Enumeration<Entity> victims, int[] total) {
        while (victims.hasMoreElements()) {
            Entity victim = victims.nextElement();
            Entity killer = g.getEntityFromAllSources(victim.getKillerId());
            if (killer != null && killer.getOwner().getTeam() != victim.getOwner().getTeam()
                  && killer.getOwner().getTeam() != Player.TEAM_NONE) {
                total[bit(killer.isEnemyOf(actor))]++;
            }
        }
    }

    static void append(StringBuilder b, Game g, Entity actor, List<Entity> units) {
        if (!VICTORY && !OBJECTIVES) return;
        var opts = g.getOptions();
        boolean zones = opts.booleanOption(OptionsConstants.VICTORY_USE_OBJECTIVES);
        if (zones ? !OBJECTIVES : !VICTORY) return;
        boolean check = opts.booleanOption(OptionsConstants.VICTORY_CHECK_VICTORY);
        if ((!check && !zones) || opts.booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND)
              || MixedUnits.mixedRoster(g) || g.getBoards().size() != 1) return;

        Player[] side = new Player[2];
        int[] initial = new int[2];
        for (var player : g.getPlayersList()) {
            if (player.isObserver()) continue;
            int i = bit(player.isEnemyOf(actor.getOwner()));
            if (side[i] != null && side[i].isEnemyOf(player)) return;
            side[i] = player;
            initial[i] += player.getInitialBV();
        }
        if (side[0] == null || side[1] == null) return;
        // A team and an independent player use separate score tables. There is
        // no single ordering for a tie between those tables in VictoryResult.
        if ((side[0].getTeam() == Player.TEAM_NONE) != (side[1].getTeam() == Player.TEAM_NONE)) return;
        int destroyed = check ? option(g, OptionsConstants.VICTORY_USE_BV_DESTROYED,
              OptionsConstants.VICTORY_BV_DESTROYED_PERCENT) : -1;
        int ratio = check ? option(g, OptionsConstants.VICTORY_USE_BV_RATIO,
              OptionsConstants.VICTORY_BV_RATIO_PERCENT) : -1;
        int count = check ? option(g, OptionsConstants.VICTORY_USE_KILL_COUNT,
              OptionsConstants.VICTORY_GAME_KILL_COUNT) : -1;
        boolean commander = check && opts.booleanOption(OptionsConstants.VICTORY_COMMANDER_KILLED);
        var points = new StringBuilder();
        if (zones && !objectives(points, g, side)) return;
        int[] credited = new int[2];
        if (count >= 0) {
            kills(g, actor, g.getWreckedEntities(), credited);
            kills(g, actor, g.getCarcassEntities(), credited);
        }
        // The highest kill count wins one condition. For equal positive totals the first
        // small numbered team in the server's HashMap wins. Two unteamed players score no kills.
        int first = side[0].getTeam() == Player.TEAM_NONE && side[1].getTeam() == Player.TEAM_NONE
              ? 2 : bit(side[1].getTeam() < side[0].getTeam());
        var roster = new StringBuilder();
        for (Entity u : units) {
            if (!MixedUnits.roster(u)) continue;
            boolean present = g.getEntity(u.getId()) != null && !u.isDestroyed() && !u.isCarcass()
                  && !u.isCaptured() && !u.isOffBoard();
            if (present && (u.isHidden() || !u.isDeployed() || u.getPosition() == null
                  || u.getTransportId() != Entity.NONE)) return;
            int bv = present && (destroyed >= 0 || ratio >= 0) && u.countForStrengthSum() ? u.getStrength() : 0;
            row(roster, "VUNIT1", u.getId(), bv, bit(u.isCommander()), bit(present),
                  bit(zones && present && u.isCrippled()));
        }
        row(b, "VICTORY1", bit(check), opts.intOption(OptionsConstants.VICTORY_ACHIEVE_CONDITIONS),
              destroyed, ratio, count, bit(commander), initial[0], initial[1], credited[0], credited[1], first);
        b.append(roster).append(points);
    }

    private static int held(ObjectiveScoringScheme scheme, Player p) {
        return p.getTeam() == Player.TEAM_NONE
              ? scheme.getHeldTurns(ObjectiveScoringScheme.NO_SIDE, p.getId())
              : scheme.getHeldTurns(p.getTeam(), ObjectiveScoringScheme.NO_SIDE);
    }

    // Never read a hidden designation, a scan note, or a future roll. Decline incomplete
    // mission models rather than score just the visible half of a mixed objective.
    private static boolean objectives(StringBuilder b, Game g, Player[] side) {
        if (g.getOptions().booleanOption(OptionsConstants.VICTORY_USE_SENSOR_CHECK)) return false;
        for (Entity u : g.getEntitiesVector()) {
            if (u.getDistinctCarriedObjects().stream().anyMatch(ObjectiveMarker.class::isInstance)) return false;
        }
        List<String> rows = new ArrayList<>();
        for (var entry : g.getGroundObjects().entrySet()) {
            for (var object : entry.getValue()) {
                if (!(object instanceof ObjectiveMarker marker) || marker.isDestroyed()) continue;
                var scheme = marker.getScoringScheme();
                if (marker.isPotential() || marker.isMobile() || marker.isFragile()
                      || scheme.retainsControlWhenEmpty()) return false;
                if (scheme.isDecided()) continue;
                int kind = switch (scheme.getPreset()) {
                    case STANDARD -> 0;
                    case RAID -> scheme.isRaidPaidEveryEndPhase() ? 1 : 2;
                    case HOLD -> 3;
                    default -> -1;
                };
                if (kind < 0) return false;
                var owner = g.getPlayer(marker.getOwnerId());
                int home = owner == null ? 2 : bit(owner.isEnemyOf(side[0]));
                var c = entry.getKey();
                var line = new StringBuilder();
                row(line, "ZONE1", c.getX(), c.getY(), marker.getControlRadius(), kind, home,
                      marker.getVictoryPointValue(), scheme.getThreshold(), held(scheme, side[0]), held(scheme, side[1]));
                rows.add(line.toString());
            }
        }
        if (rows.size() > 128) return false;
        row(b, "ZONES1", side[0].getPublicSideVP(), side[1].getPublicSideVP(),
              g.getOptions().intOption(OptionsConstants.VICTORY_VP_WIN_THRESHOLD),
              bit(g.getOptions().booleanOption(OptionsConstants.VICTORY_VP_SUDDEN_DEATH)));
        Collections.sort(rows);
        rows.forEach(b::append);
        return true;
    }
}
