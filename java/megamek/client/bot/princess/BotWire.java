package megamek.client.bot.princess;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import java.util.StringJoiner;
import java.util.function.Predicate;
import megamek.client.bot.PhysicalOption;
import megamek.common.CriticalSlot;
import megamek.common.Hex;
import megamek.common.actions.EntityAction;
import megamek.common.actions.KickAttackAction;
import megamek.common.actions.PunchAttackAction;
import megamek.common.actions.TorsoTwistAction;
import megamek.common.actions.WeaponAttackAction;
import megamek.common.enums.MoveStepType;
import megamek.common.equipment.AmmoMounted;
import megamek.common.equipment.AmmoType;
import megamek.common.equipment.Mounted;
import megamek.common.equipment.WeaponMounted;
import megamek.common.game.Game;
import megamek.common.moves.MovePath;
import megamek.common.options.OptionsConstants;
import megamek.common.units.BipedMek;
import megamek.common.units.Entity;
import megamek.common.units.EntityMovementType;
import megamek.common.units.Mek;
import megamek.common.units.Terrains;

/** Text protocol with the bot programs: builds each request from public game state and checks every reply. An order
 * that cannot be carried out exactly is refused, and Princess Fixed plays that turn. */
public final class BotWire {
    private BotWire() {}
    static final Set<String> POLICIES = Set.of("queen", "council");
    private static final int[] LOC = { Mek.LOC_HEAD, Mek.LOC_CENTER_TORSO, Mek.LOC_LEFT_TORSO,
        Mek.LOC_RIGHT_TORSO, Mek.LOC_LEFT_ARM, Mek.LOC_RIGHT_ARM, Mek.LOC_LEFT_LEG, Mek.LOC_RIGHT_LEG };

    static boolean handles(String policy) { return POLICIES.contains(policy); }
    /** For test games with two bots. A snapshot never names the opponent's policy. */
    static String policyFor(Princess bot) {
        return LeagueSeat.policy(bot);
    }
    private static boolean mine(Princess bot) {
        return handles(policyFor(bot));
    }
    private static void require(boolean c, String reason) { if (!c) throw new IllegalArgumentException(reason); }
    private static int bit(boolean v) { return v ? 1 : 0; }
    private static int mode(EntityMovementType t) {
        return switch (t) {
            case MOVE_NONE -> 0;
            case MOVE_WALK, MOVE_VTOL_WALK, MOVE_CAREFUL_STAND -> 1;
            case MOVE_RUN, MOVE_SPRINT, MOVE_VTOL_RUN, MOVE_VTOL_SPRINT -> 2;
            case MOVE_JUMP -> 3;
            default -> throw new IllegalArgumentException("movement " + t);
        };
    }
    private static int level(Hex h, int type) { return h.containsTerrain(type) ? h.terrainLevel(type) : 0; }
    static int loc(int javaLoc) {
        for (int i = 0; i < LOC.length; i++) if (LOC[i] == javaLoc) return i;
        return -1;
    }
    /** First critical slot of a mount in its location, or -1. */
    static int slot(Entity m, Mounted<?> mount) {
        int l = mount.getLocation();
        for (int i = 0; i < m.getNumberOfCriticalSlots(l); i++) {
            var cs = m.getCritical(l, i);
            if (cs != null && cs.getType() == CriticalSlot.TYPE_EQUIPMENT
                  && (cs.getMount() == mount || cs.getMount2() == mount)) return i;
        }
        return -1;
    }

    /** Not on the board yet, and enters in this round's movement phase. */
    static boolean waiting(Game g, Entity m) { return waiting(g, m, false); }
    static boolean waiting(Game g, Entity m, boolean start) {
        return Wire6.mek(m) && !m.isDeployed() && (!m.isDone() || start || Wire6.on() && g.getPhase().isInitiativeReport()) && !m.isOffBoard() && !m.isTransported() && !m.isDestroyed()
              && !m.isDoomed() && !m.getCrew().isDead() && !g.getOutOfGameEntitiesVector().contains(m)
              && (start || !g.getPhase().isFiring() && !g.getPhase().isPhysical() && !g.getPhase().isOffboard())
              && (Game.rulesManager.getRulesGame().canWalkOnThisRound(m) || DeployWire.walksOnNext(g, m));
    }
    /** The seat's units that wait to walk on: Princess's own list leaves out those without a position. */
    private static List<Entity> withWaiting(Princess bot, List<Entity> onBoard) {
        var all = new ArrayList<>(onBoard);
        for (Entity e : bot.getGame().getEntitiesVector())
            if (e.getOwnerId() == bot.getLocalPlayer().getId() && !all.contains(e) && waiting(bot.getGame(), e)) all.add(e);
        return all;
    }

    /** Whether the programs know the mount as a weapon. */
    private static boolean declarable(WeaponMounted w) {
        var type = w.getType();
        return !type.hasFlag(megamek.common.equipment.WeaponType.F_AMS) && !type.hasFlag(megamek.common.equipment.WeaponType.F_C3M)
              && !type.hasFlag(megamek.common.equipment.WeaponType.F_C3MBS) && !type.hasFlag(megamek.common.equipment.WeaponType.F_B_POD);
    }
    /** One booster of the unit for the BOOST row, or "-" if it carries none. */
    private static String booster(Entity m, boolean supercharger, boolean moving) {
        boolean aboard = false, works = false;
        for (var misc : m.getMisc()) {
            var type = misc.getType();
            if (!type.hasFlag(megamek.common.equipment.MiscType.F_MASC)
                  || type.hasFlag(megamek.common.equipment.enums.MiscTypeFlag.S_JET_BOOSTER)
                  || type.hasFlag(megamek.common.equipment.enums.MiscTypeFlag.S_SUPERCHARGER) != supercharger) continue;
            aboard = true;
            works |= !misc.isInoperable() && !misc.isHit() && misc.curMode().equals("Armed");
        }
        if (!aboard) return "-";
        boolean used = supercharger ? m.isSuperchargerUsed() : m.isMASCUsed();
        boolean failed = used && (supercharger ? m.isSuperchargerFailed() : m.isMASCFailed());
        return bit(works) + ":" + (supercharger ? m.getSuperchargerTurns() : m.getMASCTurns()) + ":"
              + (supercharger ? m.getSuperchargerTarget() : m.getMASCTarget()) + ":" + (failed ? moving ? 2 : 3 : bit(used));
    }
    /** The first critical slot of an ECM suite that is switched off or to another use than ECM, or of a probe that is off. */
    private static boolean silentSuite(Entity m, int location, int index) {
        var s = m.getCritical(location, index);
        return s != null && s.getMount() instanceof megamek.common.equipment.MiscMounted suite
              && (suite.getType().hasFlag(megamek.common.equipment.MiscType.F_ECM) ? !suite.curMode().equals("ECM")
                    : suite.getType().hasFlag(megamek.common.equipment.MiscType.F_BAP) && suite.isModeTurnedOff())
              && slot(m, suite) == index;
    }
    /** A slot to report as damaged because its split weapon is out of action with too few hits for that: one hit takes a
     *  weapon, two an autocannon. */
    private static boolean lostSplit(Entity m, int location, int index) {
        var s = m.getCritical(location, index);
        if (s == null || !(s.getMount() instanceof WeaponMounted w) || !w.isSplit() || !(w.isHit() || w.isDestroyed())) return false;
        int missing = w.getType().hasFlag(megamek.common.equipment.WeaponType.F_AC) ? 2 : 1, before = 0;
        boolean seen = false;
        for (int l : LOC) for (int i = 0; i < m.getNumberOfCriticalSlots(l); i++) {
            var other = m.getCritical(l, i);
            seen |= l == location && i == index;
            if (other == null || other.getMount() != w) continue;
            if (other.isDamaged() || other.isMissing()) missing--;
            else if (!seen) before++;
        }
        return before < missing;
    }
    static void unit(StringBuilder b, Game g, Entity m, Entity actor) { unit(b, g, m, actor, false); }
    static void unit(StringBuilder b, Game g, Entity m, Entity actor, boolean start) {
        boolean waits = waiting(g, m, start), placing = !start && DeployWire.placing(g, m), off = waits || placing;
        require(Wire6.mek(m) && !m.isAirborne() && (off || m.getBoardId() == actor.getBoardId()
                && m.isDeployed() && m.getPosition() != null && !m.isOffBoard()), "unsupported unit " + m.getId());
        String name = m.getShortNameRaw();
        require(!name.isBlank() && name.chars().noneMatch(Character::isISOControl) && !name.contains("\t"), "unit name");
        // C3 equipment is inert for the bots, so a formed C3 network is refused.
        if (m.hasAnyC3System()) for (Entity e : g.getEntitiesVector())
            require(e == m || !m.onSameC3NetworkAs(e), "C3 network formed (unit " + m.getId() + "): C3 is inert on the bridge");
        StringJoiner armor = new StringJoiner(","), internal = new StringJoiner(","), crit = new StringJoiner(",");
        StringJoiner ammo = new StringJoiner(",");
        for (int l : LOC) {
            armor.add(Integer.toString(Math.max(0, m.getArmor(l))));
            internal.add(Integer.toString(Math.max(0, m.getInternal(l))));
            int mask = 0;
            for (int i = 0; i < m.getNumberOfCriticalSlots(l); i++) {
                var s = m.getCritical(l, i);
                // A breached slot does not work either. A breached location goes in the breached field instead. The
                // programs know no switch: an ECM suite that does not jam and an active probe that is off are damaged ones to
                // them. Nor do they know that MegaMek can take a split weapon with no critical hit.
                if (s != null && (s.isDamaged() || !Wire6.on() && silentSuite(m, l, i) || lostSplit(m, l, i) || (s.isBreached() && m.getLocationStatus(l)
                      != megamek.common.interfaces.ILocationExposureStatus.BREACHED))) mask |= 1 << i;
            }
            crit.add(Integer.toString(mask));
        }
        for (int i = 1; i <= 3; i++) armor.add(Integer.toString(Math.max(0, m.getArmor(LOC[i], true))));
        for (var bin : m.getAmmo()) {
            int l = loc(bin.getLocation()), s = slot(m, bin);
            if (l < 0 || s < 0) continue;
            ammo.add(l + ":" + s + ":" + Math.max(0, bin.getHittableShotsLeft()));
        }
        int breached = 0;
        for (int i = 0; i < LOC.length; i++)
            if (m.getLocationStatus(LOC[i]) == megamek.common.interfaces.ILocationExposureStatus.BREACHED) breached |= 1 << i;
        var p = m.getCrew();
        boolean movement = g.getPhase().isMovement() || g.getPhase().isDeployment();
        boolean done = Wire6.waitingDone(waits, movement, m.isDone());
        b.append("UNIT\t").append(m.getId()).append('\t').append(bit(actor.isEnemyOf(m))).append('\t')
         .append(name).append('\t').append(off ? 0 : m.getPosition().getX()).append('\t').append(off ? 0 : m.getPosition().getY())
         .append('\t').append(off ? 0 : m.getFacing()).append('\t').append(p.getGunnery()).append('\t')
         .append(p.getPiloting()).append('\t').append(m.heat).append('\t').append(bit(m.isProne()))
         .append('\t').append(bit(m.isShutDown())).append('\t').append(bit(p.isUnconscious())).append('\t')
         .append(p.getHits()).append('\t').append(bit(done)).append('\t').append(done ? mode(m.moved) : 0)
         .append('\t').append(done ? m.delta_distance : 0).append('\t').append(done ? m.mpUsed : 0)
         .append('\t').append(armor).append('\t').append(internal).append('\t').append(m.getWalkMP())
         .append('\t').append(m.getRunMPWithoutMASC()).append('\t').append(m.getJumpMP()).append('\t').append(crit)
         .append('\t').append(ammo.length() == 0 ? "-" : ammo.toString()).append('\t')
         .append(m.calculateBattleValue()).append('\t').append(breached == 0 ? "-" : Integer.toString(breached))
         .append('\t').append(m.getTotalOArmor()).append('\n');
        if (waits) b.append("WAIT\t").append(m.getId()).append('\t').append(m.getStartingPos()).append('\t').append(m.getStartingOffset()).append('\n');
        if (placing) b.append(DeployWire.row(g, m));
        // Values the program must derive for this unit. It logs any difference.
        b.append("CHECK\t").append(m.getId()).append('\t').append(m.getWalkMP()).append('\t').append(m.getRunMPWithoutMASC())
         .append('\t').append(m.getJumpMP()).append('\t').append(m.getBasePilotingRoll().getValue()).append('\t')
         .append(Wire6.cooling(m)).append('\n');
        StringJoiner rounds = new StringJoiner(",");
        for (var bin : m.getAmmo()) {
            int l = loc(bin.getLocation()), s = slot(m, bin);
            if (l < 0 || s < 0 || load(bin.getType()) < 0) continue;
            rounds.add(l + ":" + s + ":" + load(bin.getType()));
        }
        if (rounds.length() > 0) b.append("ROUNDS\t").append(m.getId()).append('\t').append(rounds).append('\n');
        // MASC and the supercharger (Core pp.180, 204): works:level:target:state. State: 0 not used this turn, 1 used, 2 failed
        // with its critical hits still to come, 3 failed.
        String masc = booster(m, false, movement && !done), supercharger = booster(m, true, movement && !done);
        if (masc.length() + supercharger.length() > 2)
            b.append("BOOST\t").append(m.getId()).append('\t').append(masc).append('\t').append(supercharger).append('\n');
        // A booster failed as this unit declared a run: it has not moved yet and must run (Core p.204).
        if (movement && !done && m.mpUsed == 0 && (m.isMASCUsed() || m.isSuperchargerUsed()))
            b.append("RUNONLY\t").append(m.getId()).append('\n');
        // Working shoulder actuators, left arm then right.
        if (!m.entityIsQuad()) b.append("SHOULDER\t").append(m.getId()).append('\t')
         .append(bit(m.hasWorkingSystem(Mek.ACTUATOR_SHOULDER, Mek.LOC_LEFT_ARM))).append('\t')
         .append(bit(m.hasWorkingSystem(Mek.ACTUATOR_SHOULDER, Mek.LOC_RIGHT_ARM))).append('\n');
        // The first critical hit on an autocannon in one slot: MegaMek leaves the slot undamaged (Core Rulebook p.183).
        for (var w : m.getWeaponList()) {
            int l = loc(w.getLocation()), s = slot(m, w);
            if (w.isAutocannonHit() && !w.isHit() && !w.isDestroyed() && l >= 0 && s >= 0 && m.occupiedCriticalSlots(w) == 1)
                b.append("ACHIT\t").append(m.getId()).append('\t').append(l).append('\t').append(s).append('\n');
        }
        // Damage taken this phase and not yet applied: id, doomed locations (one bit each), hit slots per location.
        int doomed = 0;
        var hitMasks = new StringJoiner(",");
        boolean pending = false;
        for (int i = 0; i < LOC.length; i++) {
            int l = LOC[i], mask = 0;
            if (m.getInternal(l) == megamek.common.equipment.IArmorState.ARMOR_DOOMED) doomed |= 1 << i;
            for (int k = 0; k < m.getNumberOfCriticalSlots(l); k++) {
                var s = m.getCritical(l, k);
                if (s != null && s.isHit() && !s.isDestroyed() && !s.isMissing()) mask |= 1 << k;
            }
            pending |= mask != 0;
            hitMasks.add(Integer.toString(mask));
        }
        // A charge or death from above declared this turn (Core Rulebook pp.78-79): id, target, 1 for death from above, MP.
        var da = m.getDisplacementAttack();
        if (da != null && !LeaguePhysical.ended(g, da)) {
            b.append("CHARGE\t").append(m.getId()).append('\t').append(da.getTargetId()).append('\t')
             .append(bit(da instanceof megamek.common.actions.DfaAttackAction)).append('\t').append(m.mpUsed).append('\n');
        }
        if (g.getPlanetaryConditions().isLowVisibility()) {
            b.append("LOWVIS\t").append(m.getId()).append('\t').append(bit(m.isIgnoringLowVisibility())).append('\n');
        }
        int stuck = bit(m.isStuck()) + 2 * bit(m.isHeldAgainOnStanding());
        if (stuck > 0) b.append("STUCK\t").append(m.getId()).append('\t').append(stuck).append('\n');
        if (m.heatFromExternal > 0 || m.heatFromMagma > 0 || Wire6.gained(m) > 0) {
            b.append("WARM\t").append(m.getId()).append('\t').append(Math.min(100, m.heatFromExternal)).append('\t').append(Math.min(100, m.heatFromMagma)).append(Wire6.on() ? "\t" + Wire6.gained(m) + Wire6.movementPart(m) : "").append('\n');
        }
        if (doomed != 0 || pending) {
            b.append("PENDING\t").append(m.getId()).append('\t').append(doomed).append('\t').append(hitMasks).append('\n');
        }
    }

    /** A destroyed unit: index, team and BV. */
    static void gone(StringBuilder b, Entity m, Entity actor) {
        String name = m.getShortNameRaw();
        require(!name.isBlank() && name.chars().noneMatch(Character::isISOControl) && !name.contains("\t"), "unit name");
        StringJoiner armor = new StringJoiner(","), internal = new StringJoiner(",");
        for (int l : LOC) {
            armor.add(Integer.toString(Math.max(0, m.getArmor(l))));
            internal.add(Integer.toString(Math.max(0, m.getInternal(l))));
        }
        for (int i = 1; i <= 3; i++) armor.add(Integer.toString(Math.max(0, m.getArmor(LOC[i], true))));
        var pos = m.getPosition();
        b.append("GONE\t").append(m.getId()).append('\t').append(bit(actor.isEnemyOf(m))).append('\t').append(name)
         .append('\t').append(pos == null ? 0 : pos.getX()).append('\t').append(pos == null ? 0 : pos.getY())
         .append('\t').append(Math.max(0, m.getFacing())).append("\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t")
         .append(armor).append('\t').append(internal).append("\t0\t0\t0\t0,0,0,0,0,0,0,0\t-\t")
         .append(m.calculateBattleValue()).append("\t-\t").append(m.getTotalOArmor()).append('\n');
    }

    /** What rain, snow, wind and extreme temperatures do to every unit, in MegaMek's own numbers; nothing on an ordinary day.
     *  Modifiers of energy, ballistic, missile and other weapon attacks and of piloting rolls, the heat that the cold takes
     *  off (less than 0: heat added), and 1 if rain keeps hexes from being set on fire. */
    private static String weather(Game g, Entity actor) {
        var sky = g.getPlanetaryConditions();
        var row = new StringJoiner("\t", "WEATHER\t", "\n");
        boolean any = false;
        for (String type : new String[] {"ISMediumLaser", "ISAC5", "ISLRM5", "ISMachine Gun"}) {
            var weapon = (megamek.common.equipment.WeaponType) megamek.common.equipment.EquipmentType.get(type);
            int n = megamek.common.actions.compute.ComputeEnvironmentalToHitMods.compileEnvironmentalToHitMods(g, actor, actor, weapon,
                  null, null, false).getModifiers().stream().filter(x -> !x.description().equals("low visibility"))
                  .mapToInt(megamek.common.TargetRollModifier::value).sum();
            any |= n != 0;
            row.add(Integer.toString(n));
        }
        int balance = actor.addConditionBonuses(new megamek.common.rolls.PilotingRollData(actor.getId(), 0, "weather"),
              EntityMovementType.MOVE_NONE).getValue();
        int extreme = sky.getTemperatureDifference(50, -30), cooling = sky.getTemperature() > 50 ? -extreme : extreme;
        var w = sky.getWeather();
        boolean rain = w.isLightRain() || w.isModerateRain() || w.isHeavyRainOrDownpour() || w.isGustingRain() || w.isLightningStorm();
        row.add(Integer.toString(balance)).add(Integer.toString(cooling)).add(Integer.toString(bit(rain)));
        // Core p.121: tenths of a G above Terran standard. The Core patch makes it change falls and jumps only.
        int gravity = Math.round(sky.getGravity() * 10) - 10;
        return (any || balance != 0 || cooling != 0 || rain ? row.toString() : "") + (gravity != 0 ? "GRAVITY\t" + gravity + "\n" : "");
    }

    static StringBuilder snapshot(Game g, Entity actor, String kind, String policy) {
        return snapshot(g, actor, kind, policy, false);
    }
    static StringBuilder snapshot(Game g, Entity actor, String kind, String policy, boolean start) {
        require(POLICIES.contains(policy), "unknown policy");
        require(OptionsConstants.RULES_CORE.equals(g.getOptions().stringOption(OptionsConstants.RULES_SYSTEM))
                && !g.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND), "requires open Core");
        var board = g.getBoard(actor);
        var state = clientState(g);
        require(!LobbyCompatibility.ambiguousDesigns(g), "unsupported unit design");
        var fireSeen = state.fireSeen;
        var b = new StringBuilder(32768);
        String weather = weather(g, actor);
        b.append("BOT2\t").append(kind).append('\t').append(policy).append('\t')
         .append(g.getPhase().isDeployment() ? Math.max(1, g.getCurrentRound()) : g.getCurrentRound())
         .append('\t').append(actor.getId()).append('\t').append(board.getWidth()).append('\t')
         .append(board.getHeight()).append('\n').append(weather);
        for (int y = 0; y < board.getHeight(); y++) for (int x = 0; x < board.getWidth(); x++) {
            Hex h = board.getHex(x, y);
            if (h.terrainLevel(Terrains.RUBBLE) >= Game.rulesManager.getRulesPhysical().getClubFindInRubble())
                b.append("RUBBLE\t").append(x).append('\t').append(y).append('\n');
            int limbs = Math.max(0, h.terrainLevel(Terrains.ARMS)) + Math.max(0, h.terrainLevel(Terrains.LEGS));
            if (limbs > 0) b.append("LIMBS\t").append(x).append('\t').append(y).append('\t').append(limbs).append('\n');
            // Core pp.122, 124, 127. A swamp of level 2 or 3 is quicksand, which the lobby does not let through.
            if (level(h, Terrains.SWAMP) == 1) b.append("SWAMP\t").append(x).append('\t').append(y).append('\n');
            if (h.containsTerrain(Terrains.SAND)) b.append("SAND\t").append(x).append('\t').append(y).append('\n');
            if (h.containsTerrain(Terrains.SNOW)) b.append("SNOW\t").append(x).append('\t').append(y).append('\n');
            int rapids = Math.min(2, level(h, Terrains.RAPIDS));
            if (rapids > 0) b.append("RAPIDS\t").append(x).append('\t').append(y).append('\t').append(rapids).append('\n');
            if (h.containsTerrain(Terrains.MUD)) b.append("MUD\t").append(x).append('\t').append(y).append('\n');
            if (h.terrainLevel(Terrains.FOLIAGE_ELEV) == 1) b.append("LOW\t").append(x).append('\t').append(y).append('\n');
            if (h.containsTerrain(Terrains.ULTRA_SUBLEVEL)) b.append("PIT\t").append(x).append('\t').append(y).append('\n');
            int magma = h.terrainLevel(Terrains.MAGMA);
            if (magma > 0) b.append("MAGMA\t").append(x).append('\t').append(y).append('\t').append(magma).append('\n');
            if (h.containsTerrain(Terrains.HAZARDOUS_LIQUID)) b.append("ACID\t").append(x).append('\t').append(y).append('\n');
            // Known terrain: woods or jungle (max 2), water depth, rough or rubble, road or pavement, ice. Other kinds are ignored.
            int woods = Math.min(2, Math.max(level(h, Terrains.WOODS), level(h, Terrains.JUNGLE)));
            b.append("HEX\t").append(x).append('\t').append(y).append('\t').append(h.getLevel()).append('\t')
             .append(woods).append('\t').append(level(h, Terrains.WATER)).append('\t')
             .append(bit(h.containsTerrain(Terrains.ROUGH)) + bit(h.containsTerrain(Terrains.RUBBLE))).append('\t')
             .append(bit(h.containsTerrain(Terrains.ROAD) || h.containsTerrain(Terrains.PAVEMENT))).append('\t')
             .append(bit(h.containsTerrain(Terrains.ICE))).append('\t')
             // Building class and height.
             .append(level(h, Terrains.BUILDING)).append('\t').append(level(h, Terrains.BLDG_ELEV));
            // Fire: 1 set this turn, 2 burning since an earlier turn. Smoke: 1 light, 2 heavy (Core Rulebook pp.102, 123-124).
            int fire = 0, smoke = level(h, Terrains.SMOKE);
            if (h.containsTerrain(Terrains.FIRE)) {
                int seen = fireSeen.computeIfAbsent(board.getBoardId() + ":" + x + ":" + y, k -> g.getCurrentRound());
                fire = h.getFireTurn() > 0 || seen < g.getCurrentRound() ? 2 : 1;
            } else {
                fireSeen.remove(board.getBoardId() + ":" + x + ":" + y);
            }
            if (fire != 0 || smoke != 0) b.append('\t').append(fire).append('\t').append(smoke);
            b.append('\n');
        }
        var units = new ArrayList<>(g.getEntitiesVector());
        for (Entity m : g.getOutOfGameEntitiesVector()) if (!units.contains(m)) units.add(m);
        units.sort(Comparator.comparingInt(Entity::getId));
        var outOfGame = g.getOutOfGameEntitiesVector();
        var alive = new ArrayList<Entity>();
        var marks = kind.equals("ACT") || kind.equals("MOVE") ? new ArrayList<QuietRounds.Mark>() : null;
        for (Entity m : units) {
            if (!(m instanceof Mek)) continue;
            // Destroyed, off the map or off the board (Core Rulebook pp.83, 114).
            if (outOfGame.contains(m) || m.isOffBoard() || m.isDestroyed() || m.isDoomed() || m.getCrew().isDead()
                  || !waiting(g, m, start) && (start || !DeployWire.placing(g, m)) && (!m.isDeployed() || m.getPosition() == null || !g.getBoard(actor).contains(m.getPosition()))) {
                gone(b, m, actor);
                continue;
            }
            unit(b, g, m, actor, start);
            if (marks != null) marks.add(QuietRounds.Mark.of(m, actor));
            M1Actions.held(b, m);
            alive.add(m);
        }
        if (marks != null) {
            var counter = state.quiet.computeIfAbsent(actor.getOwnerId(), ignored -> new QuietRounds());
            int quiet = counter.note(g.getCurrentRound(), marks);
            if (quiet > 0) b.append("QUIET\t").append(quiet).append('\n');
        }
        b.append(Sides.allies(g, actor, units));
        if (kind.equals("FOCUS")) {
            b.append(Sides.seat(g, units.stream().filter(e -> e.getOwnerId() == actor.getOwnerId() && e instanceof Mek).map(Entity::getId).toList()));
        }
        Wire6.state(b, g, actor, alive);
        if (!kind.equals("FOCUS") && state.focusRound == g.getCurrentRound()) b.append(state.focusRow);
        return b;
    }

    // Two clients can share one JVM. Neither may see the other's state.
    private static final class ClientState {
        final java.util.Map<Integer, QuietRounds> quiet = new java.util.concurrent.ConcurrentHashMap<>();
        final java.util.Map<String, Integer> fireSeen = new java.util.concurrent.ConcurrentHashMap<>();
        final java.util.Map<String, Segment> lastSegment = new java.util.concurrent.ConcurrentHashMap<>();
        final List<int[]> ownTurns = new ArrayList<>();
        volatile int focusRound = -1;
        volatile String focusRow = "";
    }
    private static final java.util.Map<Game, ClientState> clients = new java.util.IdentityHashMap<>();
    private static synchronized ClientState clientState(Game g) {
        return clients.computeIfAbsent(g, ignored -> new ClientState());
    }

    static synchronized void release(Game game) {
        clients.remove(game);
        WirePhase.release(game);
    }

    /** Asks once per round, before movement, for each side's focus. Later requests carry it as a FOCUS row. */
    static void roundStart(Princess bot) {
        LeaguePhysical.forgetCharges(bot.getGame(), true);
        prepareFocus(bot).run();
    }
    static Runnable prepareFocus(Princess bot) {
        String policy = policyFor(bot);
        if (!mine(bot) || !POLICIES.contains(policy)) return () -> {};
        Game g = bot.getGame();
        var state = clientState(g);
        state.lastSegment.keySet().removeIf(key -> !key.startsWith(g.getCurrentRound() + ":"));
        state.focusRow = "";
        state.focusRound = g.getCurrentRound();
        int round = g.getCurrentRound();
        var identity = g.getAllReports();
        Entity anchor = withWaiting(bot, bot.getEntitiesOwned()).stream().filter(e -> (waiting(g, e) || e.isDeployed() && e.getPosition() != null)
                    && !e.isOffBoard() && !e.isDestroyed()).min(Comparator.comparingInt(Entity::getId)).orElse(null);
        require(anchor != null, "no unit on the board");
        String frame = LeaguePhysical.withMovementOrders(g, snapshot(g, anchor, "FOCUS", policy).append("END\n").toString());
        return () -> {
        if (g != bot.getGame() || g.getCurrentRound() != round
                || identity != g.getAllReports()) return;
        String reason = "ok";
        try {
            String answer = LiveBot.ask(exe(), frame);
            require(answer.matches("FOCUS\t-?\\d+\t-1"), answer);
            if (g != bot.getGame() || g.getCurrentRound() != round || state.focusRound != round
                  || identity != g.getAllReports()) return;
            state.focusRow = answer + "\n";
        } catch (Exception | LinkageError e) {
            if (e instanceof InterruptedException) Thread.currentThread().interrupt();
            reason = e.toString();
        }
        log("{\"bot\":" + json(bot.getName()) + ",\"round\":" + g.getCurrentRound() + ",\"policy\":" + json(policy)
              + ",\"focus\":" + json(state.focusRow.strip()) + ",\"reason\":" + json(reason)
              + ",\"decision\":" + json("ok".equals(reason) ? "accepted" : "fallback") + "}", "queen.live.activationlog");
        LeagueSeat.requireAccepted(bot, "FOCUS", "ok".equals(reason), reason);
        };
    }
    static String slots(Game g, Entity actor) {
        var turns = g.getTurnsList();
        var later = new ArrayList<Integer>();
        for (int j = g.getTurnIndex() + 1; j < turns.size(); j++) later.add(turns.get(j).playerId());
        for (var crew : crews(g)) {
            int at = crew.isDone() ? -1 : later.lastIndexOf(crew.getOwnerId());
            if (at >= 0) later.remove(at);
        }
        var s = new StringBuilder("SLOTS");
        for (int player : later) s.append('\t').append(Sides.of(g, player, actor));
        return later.isEmpty() ? "" : s.append('\n').toString();
    }
    /** The ejected crews that take turns in this phase. */
    static List<Entity> crews(Game g) {
        return g.getEntitiesVector().stream().filter(e -> e instanceof megamek.common.units.EjectedCrew && e.isDeployed()
              && !e.isDestroyed() && !e.isDoomed() && !e.isOffBoard() && e.isEligibleFor(g.getPhase())).toList();
    }
    static String exe() { return LeagueSeat.executable(); }

    static String json(String text) {
        var s = new StringBuilder("\"");
        for (char c : text.toCharArray()) {
            if (c == '"' || c == '\\') s.append('\\');
            if (c < 32) s.append(String.format("\\u%04x", (int) c)); else s.append(c);
        }
        return s.append('"').toString();
    }
    private static synchronized void log(String line, String property) {
        if (Boolean.getBoolean("megamek.bots.diagnostics")) System.out.println(line);
        String name = System.getProperty(property, "");
        if (name.isBlank()) return;
        try {
            var file = Path.of(name).toAbsolutePath();
            Files.createDirectories(file.getParent());
            Files.writeString(file, line + "\n", StandardCharsets.UTF_8, StandardOpenOption.CREATE, StandardOpenOption.APPEND);
        } catch (IOException | RuntimeException e) {
            throw new LeagueSeat.Refusal("BotWire audit write failed", e);
        }
    }

    static Entity activate(Princess bot, List<Entity> onBoard, Predicate<Entity> refused) {
        var all = withWaiting(bot, onBoard);
        String policy = policyFor(bot);
        if (!mine(bot)) return null;
        var own = all.stream().filter(e -> e instanceof Mek).toList();
        if (own.size() < all.size() && own.stream().allMatch(e -> e.isDone() || e.isImmobile() || !e.isDeployed())) return null;
        Game g = bot.getGame();
        String reason = "ok";
        Entity choice = null;
        try {
            var turn = g.getTurn();
            require(turn != null && !g.getPhase().isSimultaneous(g), "nonstandard turn");
            var pool = own.stream().filter(e -> !e.isDone() && !refused.test(e) && !e.isOffBoard() && (e.isDeployed() || waiting(g, e))
                    && e.getOwnerId() == bot.getLocalPlayer().getId() && turn.isValid(e.getOwnerId(), e, g)
                    && !e.isImmobile()).sorted(Comparator.comparingInt(Entity::getId)).toList();
            require(!pool.isEmpty(), "empty pool");
            if (pool.size() == 1) {
                choice = pool.getFirst();
            } else {
                var anchor = pool.getFirst();
                String before = snapshot(g, anchor, "ACT", policy).append(slots(g, anchor)).append(R1Movement.context(g, anchor, bot.getLocalPlayer())).append(LeagueSeat.seed()).toString();
                var ids = new StringJoiner("\t", "POOL\t", "\n");
                pool.forEach(e -> ids.add(Integer.toString(e.getId())));
                String frame = LeaguePhysical.withMovementOrders(g, before + ids + "END\n");
                String answer = LiveBot.ask(exe(), frame);
                var repeated = new StringJoiner("\t", "POOL\t", "\n");
                own.stream().filter(e -> g.getEntity(e.getId()) == e && !e.isDone() && !refused.test(e)
                        && !e.isOffBoard() && (e.isDeployed() || waiting(g, e)) && !e.isImmobile()
                        && e.getOwnerId() == bot.getLocalPlayer().getId() && turn.isValid(e.getOwnerId(), e, g))
                      .map(Entity::getId).sorted().forEach(id -> repeated.add(Integer.toString(id)));
                require(frame.equals(LeaguePhysical.withMovementOrders(g, before + repeated + "END\n")), "stale ACT input");
                require(g.getTurn() == turn && (snapshot(g, anchor, "ACT", policy).append(slots(g, anchor)).append(R1Movement.context(g, anchor, bot.getLocalPlayer())).append(LeagueSeat.seed())).toString().equals(before), "stale pool");
                choice = pool.stream().filter(e -> answer.equals("ACT\t" + e.getId())).findFirst()
                      .orElseThrow(() -> new IllegalArgumentException(answer));
            }
        } catch (Exception | LinkageError e) {
            if (e instanceof InterruptedException) Thread.currentThread().interrupt();
            reason = e.toString();
        }
        log("{\"bot\":" + json(bot.getName()) + ",\"round\":" + g.getCurrentRound() + ",\"policy\":" + json(policy)
              + ",\"actor\":" + (choice == null ? -1 : choice.getId()) + ",\"reason\":" + json(reason)
              + ",\"decision\":" + json(choice == null ? "fallback" : "accepted") + "}", "queen.live.activationlog");
        LeagueSeat.requireAccepted(bot, "ACT", choice != null, reason);
        return choice;
    }

    private static java.lang.reflect.Method declaredRun;
    private static boolean declaredRunLooked;
    /** MovePath.setDeclaredRun, or null if this build lacks it. */
    private static synchronized java.lang.reflect.Method declaredRunSetter() {
        if (!declaredRunLooked) {
            declaredRunLooked = true;
            try {
                declaredRun = MovePath.class.getMethod("setDeclaredRun", boolean.class);
            } catch (ReflectiveOperationException e) {
                declaredRun = null;
            }
        }
        return declaredRun;
    }
    private static MovePath route(Game g, Entity actor, String body, boolean run) { return route(g, actor, body, run, 0, Wire6.PLAIN); }
    private static MovePath route(Game g, Entity actor, String body, boolean run, int boosters, Wire6.Answer six) {
        boolean waits = waiting(g, actor);
        require(waits == body.startsWith("E"), "entry of a unit on the board, or none");
        if (!waits) return route(g, actor, body, run, boosters, false, six);
        // As Princess does, this client's copy of the unit stands in the entry hex; the DEPLOY step tells the server.
        require(body.matches("E\\d+\\.\\d+\\.[0-5]:.*"), "entry");
        String[] at = body.substring(1, body.indexOf(':')).split("\\.");
        var hex = new megamek.common.board.Coords(Integer.parseInt(at[0]), Integer.parseInt(at[1]));
        var board = g.getBoard(actor);
        require(board.isLegalDeployment(hex, actor), "illegal entry hex " + hex);
        var before = actor.getPosition();
        int facing = actor.getFacing(), elevation = actor.getElevation();
        actor.setPosition(hex);
        actor.setFacing(Integer.parseInt(at[2]));
        actor.setSecondaryFacing(actor.getFacing());
        actor.setElevation(actor.elevationOccupied(board.getHex(hex)) - board.getHex(hex).getLevel());
        try {
            return route(g, actor, body.substring(body.indexOf(':') + 1), run, boosters, true, six);
        } catch (RuntimeException e) {
            actor.setPosition(before);
            actor.setFacing(facing);
            actor.setSecondaryFacing(facing);
            actor.setElevation(elevation);
            throw e;
        }
    }
    private static MovePath route(Game g, Entity actor, String body, boolean run, int boosters, boolean entry, Wire6.Answer six) {
        // Suffixes: P drops prone after the steps (Core Rulebook p.51); C<id> and D<id> end the move with a charge or death
        // from above on that unit (pp.78-79).
        if (entry && body.isEmpty()) body = "H";
        require(body.length() <= 256 && !body.isEmpty() && body.matches(Wire6.route()), "unrecognized route");
        String attack = "";
        if (body.matches(".*[CD]\\d+")) {
            int k = body.length();
            while (Character.isDigit(body.charAt(k - 1))) k--;
            attack = body.substring(k - 1);
            body = body.substring(0, k - 1);
        }
        var path = new MovePath(g, actor);
        path.setDeclaredBoosters(switch (boosters) {
            case 0 -> megamek.common.enums.MPBoosters.NONE;
            case 1 -> megamek.common.enums.MPBoosters.MASC_ONLY;
            case 2 -> megamek.common.enums.MPBoosters.SUPERCHARGER_ONLY;
            case 3 -> megamek.common.enums.MPBoosters.MASC_AND_SUPERCHARGER;
            default -> throw new IllegalArgumentException("boosters");
        });
        if (run) {
            var setter = declaredRunSetter();
            if (setter != null) {
                try {
                    setter.invoke(path, true);
                } catch (ReflectiveOperationException e) {
                    throw new IllegalStateException(e);
                }
            }
        }
        if (entry) {
            if (body.startsWith("J")) path.addStep(MoveStepType.START_JUMP);
            path.addStep(MoveStepType.DEPLOY);
            if (body.startsWith("J")) body = body.length() == 1 ? "H" : body.substring(1);
        }
        six.prepare(path);
        int nth = 0;
        if (!body.equals("H")) for (char c : body.toCharArray()) {
            six.beforeStep(path, nth++);
            var type = Wire6.shift(c) != null ? Wire6.shift(c) : switch (c) {
                case 'P' -> MoveStepType.GO_PRONE;
                case 'F' -> MoveStepType.FORWARDS;
                case 'B' -> MoveStepType.BACKWARDS;
                case 'L' -> MoveStepType.TURN_LEFT;
                case 'R' -> MoveStepType.TURN_RIGHT;
                case 'J' -> MoveStepType.START_JUMP;
                case 'S' -> MoveStepType.GET_UP;
                default -> throw new IllegalArgumentException("bad step");
            };
            path.addStep(type);
            var step = path.getLastStep();
            require(step != null && step.getType() == type, "dropped step " + c);
            require(step.getMovementType(false) != EntityMovementType.MOVE_ILLEGAL,
                  "illegal step " + c + " at " + step.getPosition() + " mp " + step.getMpUsed());
        }
        if (!attack.isEmpty()) {
            var target = g.getEntity(Integer.parseInt(attack.substring(1)));
            require(target != null && actor.isEnemyOf(target), "charge or DFA target");
            var type = attack.charAt(0) == 'C' ? MoveStepType.CHARGE : MoveStepType.DFA;
            path.addStep(type, target);
            var step = path.getLastStep();
            require(step != null && step.getType() == type && step.getPosition().equals(target.getPosition()),
                  "dropped " + type);
            require(step.getMovementType(false) != EntityMovementType.MOVE_ILLEGAL, "illegal " + type);
        }
        require(path.isMoveLegal(), "illegal route");
        return path;
    }
    /** The hex the move ends in; before a charge or death from above, the hex it starts from. */
    private static megamek.common.board.Coords endHex(MovePath p) {
        var last = p.getLastStep();
        if (last != null && (last.getType() == MoveStepType.CHARGE || last.getType() == MoveStepType.DFA)) {
            // A unit beside its target may charge without another step (Core p.78). getSecondLastStep() is then the charge itself.
            return p.length() > 1 ? p.getSecondLastStep().getPosition() : p.getEntity().getPosition();
        }
        return p.getFinalCoords();
    }

    /** A unit's last path this round, and how it entered its hex before that path. Keyed "round:id". */
    private record Segment(MovePath path, megamek.common.board.Coords start, int backward, int entered) {}
    /** WINDOW row of a turn continued after a fall or a failed stand (Core Rulebook p.51): id, declared mode (1 walk,
     *  2 run), hexes moved, MP spent, last hex entered backward, travel direction (6 = none). */
    private static String window(Game g, Entity actor) {
        require(actor.isProne(), "continued turn while standing");
        int m = mode(actor.moved);
        require(m == 1 || m == 2, "continued turn in mode " + actor.moved);
        var seg = clientState(g).lastSegment.get(g.getCurrentRound() + ":" + actor.getId());
        int backward = seg == null ? 0 : seg.backward(), entered = seg == null ? 6 : seg.entered();
        if (seg != null) {
            var here = actor.getPosition();
            // The first step that reached the hex the unit lies in.
            var from = seg.start();
            for (var step : seg.path().getStepVector()) {
                var t = step.getType();
                if (t == MoveStepType.FORWARDS || t == MoveStepType.BACKWARDS || Wire6.lateral(t)) {
                    if (step.getPosition().equals(here) && !from.equals(here)) {
                        backward = bit(step.isThisStepBackwards());
                        entered = from.direction(here);
                        break;
                    }
                }
                from = step.getPosition();
            }
        }
        return "WINDOW\t" + actor.getId() + "\t" + m + "\t" + actor.delta_distance + "\t" + actor.mpUsed + "\t"
              + backward + "\t" + entered + "\n";
    }

    /** A legal way out of the hex the unit fell into: stand if prone, up to three turns, one step. Null if none. */
    static MovePath leaveFallHex(Game g, Entity actor) {
        String[] turns = { "", "R", "L", "RR", "LL", "RRR" };
        for (String t : turns) for (String step : new String[] { "F", "B" }) {
            String body = (actor.isProne() ? "S" : "") + t + step;
            try {
                var p = route(g, actor, body, false);
                if (!p.getFinalCoords().equals(actor.getPosition())) return p;
            } catch (IllegalArgumentException | IllegalStateException e) {
            }
        }
        // The server also tries lateral steps. Mirror MoveStep.canLeaveHexAfterFall.
        for (String t : turns) for (var step : new MoveStepType[] { MoveStepType.FORWARDS,
                MoveStepType.BACKWARDS, MoveStepType.LATERAL_LEFT, MoveStepType.LATERAL_RIGHT }) {
            MovePath path = new MovePath(g, actor);
            if (actor.isProne()) path.addStep(MoveStepType.GET_UP);
            for (char c : t.toCharArray()) path.addStep(c == 'L' ? MoveStepType.TURN_LEFT : MoveStepType.TURN_RIGHT);
            path.addStep(step);
            if (path.isMoveLegal() && !actor.getPosition().equals(path.getFinalCoords())) return path;
        }
        return null;
    }

    public static MovePath choose(Princess bot, Entity actor) {
        String policy = policyFor(bot);
        if (!mine(bot) || !(actor instanceof Mek)) return null;
        Game g = bot.getGame();
        long start = System.nanoTime();
        int round = g.getCurrentRound();
        String reason = "ok", reply = "", used = "", limit = "", windowRow = "";
        MovePath answer = null;
        boolean exact = false, leftFallHex = false;
        int priorBackward = 0, priorEntered = 6;
        try {
            require(actor.getOwnerId() == bot.getLocalPlayer().getId(), "wrong player");
            require(g.getPhase().isMovement() && (actor.isDeployed() || waiting(g, actor)) && !actor.isDone(), "inactive actor");
            if (actor.mpUsed > 0) {
                windowRow = window(g, actor);
                String[] w = windowRow.strip().split("\t");
                priorBackward = Integer.parseInt(w[5]);
                priorEntered = Integer.parseInt(w[6]);
            }
            var turn = g.getTurn();
            String before = snapshot(g, actor, "MOVE", policy).append(slots(g, actor)).append(R1Movement.context(g, actor, bot.getLocalPlayer())).append(LeagueSeat.seed()).append(windowRow).toString();
            String frame = LeaguePhysical.withMovementOrders(g, before + "END\n");
            reply = LiveBot.ask(exe(), frame);
            require(frame.equals(LeaguePhysical.withMovementOrders(g, before + "END\n")), "stale MOVE orders");
            require(g.getTurn() == turn && snapshot(g, actor, "MOVE", policy).append(slots(g, actor)).append(R1Movement.context(g, actor, bot.getLocalPlayer())).append(LeagueSeat.seed()).append(windowRow).toString().equals(before), "stale request");
            var six = Wire6.answer(reply);
            String[] f = six.fields();
            if (f[0].equals("UNSUPPORTED")) throw new IllegalArgumentException(reply);
            // Optional ninth field: why the program had to decide again.
            if (f.length == 9 && f[8].startsWith("LIMIT ")) {
                limit = f[8];
                f = java.util.Arrays.copyOf(f, 8);
            }
            require(f.length == 8 && f[0].equals("MOVE") && f[1].equals(Integer.toString(actor.getId())), "invalid reply");
            int x = Integer.parseInt(f[2]), y = Integer.parseInt(f[3]), facing = Integer.parseInt(f[4]);
            String[] declared = f[6].split(":", 2);
            int mp = Integer.parseInt(f[5]), mode = Integer.parseInt(declared[0]);
            int boosters = declared.length == 1 ? 0 : Integer.parseInt(declared[1]);
            require(boosters == 0 || mode == 2, "boosters of a move that is no run");
            if (f[7].equals("H") && waiting(g, actor)) {
                // The unit cannot enter. A path without steps tells the server that it stays off the map.
                log("{\"version\":2,\"bot\":" + json(bot.getName()) + ",\"policy\":" + json(policy) + ",\"used\":" + json(policy)
                      + ",\"round\":" + round + ",\"actor\":" + actor.getId() + ",\"decision\":\"accepted\",\"route\":\"H\",\"exact\":true"
                      + ",\"reply\":" + json(reply) + ",\"reason\":\"stays off the map\",\"ms\":" + (System.nanoTime() - start) / 1_000_000
                      + "}", "queen.live.log");
                LeagueSeat.requireAccepted(bot, "MOVE", true, reason);
                return new MovePath(g, actor);
            }
            boolean continued = !windowRow.isEmpty();
            MovePath loose = null;
            var errors = new ArrayList<String>();
            for (String body : f[7].split("\\|")) {
                try {
                    // A run that spends no more than Walking MP must be declared (Core Rulebook pp.44-45).
                    var p = route(g, actor, body, mode == 2 && !body.equals("H"), boosters, six);
                    require(p.hasActiveMASC() == ((boosters & 1) != 0) && p.hasActiveSupercharger() == ((boosters & 2) != 0),
                          "boosters differ");
                    var d = endHex(p);
                    if (d.getX() != x || d.getY() != y || p.getFinalFacing() != facing) { errors.add(body + ": endpoint"); continue; }
                    // The server keeps a continued move's declared mode, so only the MP is compared.
                    int m = body.equals("H") ? (continued || six.moves() ? mode : 0) : mode(p.getLastStepMovementType());
                    boolean modeOk = m == mode || continued;
                    int pathMp = body.equals("H") && continued ? actor.mpUsed : p.getMpUsed();
                    if (modeOk && pathMp == mp) { answer = p; used = body; exact = true; break; }
                    if (loose == null && modeOk) { loose = p; used = body; }
                    errors.add(body + ": mp " + pathMp + " mode " + m);
                } catch (IllegalArgumentException e) {
                    errors.add(body + ": " + e.getMessage());
                }
            }
            if (answer == null) answer = loose;
            require(answer != null, "no executable route " + errors);
            if (continued) reason = "window";
            // The server refuses a continued move that stays in the hex the unit fell into while another unit is there and a
            // way out exists.
            if (continued && bot instanceof PrincessFixed fixed && fixed.forcedExit(actor, answer)) {
                var out = leaveFallHex(g, actor);
                if (out != null) {
                    answer = out;
                    leftFallHex = true;
                    used = "";
                    exact = false;
                    reason = "fallback: r1 leave (simulator found no way out)";
                }
            }
        } catch (Exception | LinkageError e) {
            if (e instanceof InterruptedException) Thread.currentThread().interrupt();
            reason = e.toString();
            answer = null;
        }
        if (answer != null && !used.isEmpty()) {
            clientState(g).lastSegment.put(round + ":" + actor.getId(), new Segment(answer, actor.getPosition(), priorBackward, priorEntered));
        }
        boolean ok = answer != null;
        log("{\"version\":2,\"bot\":" + json(bot.getName()) + ",\"policy\":" + json(policy)
              + ",\"used\":" + json(ok ? policy : "java") + ",\"round\":" + round + ",\"actor\":" + actor.getId()
              + ",\"decision\":\"" + (ok && !reason.startsWith("fallback") ? "accepted" : "fallback") + "\",\"route\":" + json(used)
              + ",\"window\":" + json(windowRow.strip()) + ",\"limit\":" + json(limit)
              + ",\"exact\":" + exact + ",\"x\":" + (ok ? answer.getFinalCoords().getX() : -1)
              + ",\"y\":" + (ok ? answer.getFinalCoords().getY() : -1)
              + ",\"facing\":" + (ok ? answer.getFinalFacing() : -1) + ",\"mp\":" + (ok ? answer.getMpUsed() : -1)
              + ",\"reply\":" + json(reply) + ",\"reason\":" + json(reason)
              + ",\"ms\":" + (System.nanoTime() - start) / 1_000_000 + "}", "queen.live.log");
        LeagueSeat.requireAccepted(bot, "MOVE", ok && (leftFallHex || (exact && !reason.startsWith("fallback"))), reason);
        return answer;
    }

    /** Ammunition per weapon: equipment number, bin location, bin's first critical slot. BIN_AUTO has no entry. */
    static java.util.Map<Integer, AmmoMounted> namedBins(Entity actor, String field) {
        var bins = new java.util.HashMap<Integer, AmmoMounted>();
        if (field == null) return bins;
        for (String entry : field.split(",", -1)) {
            String[] parts = entry.split(":", -1);
            require(parts.length == 3, "BIN field");
            int eq = Integer.parseInt(parts[0]), l = Integer.parseInt(parts[1]), s = Integer.parseInt(parts[2]);
            require(eq >= 0 && eq < actor.getEquipment().size() && actor.getEquipment(eq) instanceof WeaponMounted,
                  "invalid BIN weapon");
            var weapon = (WeaponMounted) actor.getEquipment(eq);
            require(!bins.containsKey(eq) && !weapon.getType().hasFlag(megamek.common.equipment.WeaponType.F_ONE_SHOT),
                  "duplicate or one-shot BIN");
            require(l >= 0 && l < LOC.length && s >= 0 && s < actor.getNumberOfCriticalSlots(LOC[l]), "BIN slot");
            for (var bin : actor.getAmmo()) {
                if (bin.getLocation() != LOC[l] || slot(actor, bin) != s) continue;
                require(AmmoType.isAmmoValid(bin, weapon.getType()) && actor.getEquipmentNum(bin) >= 0, "unusable BIN");
                require(bins.putIfAbsent(eq, bin) == null, "ambiguous or duplicate BIN");
            }
            require(bins.containsKey(eq), "unknown BIN");
        }
        return bins;
    }

    static void nameBin(WeaponAttackAction shot, AmmoMounted bin) {
        if (bin == null) return;
        shot.setAmmoId(bin.getEquipmentNum());
        shot.setAmmoMunitionType(bin.getType().getMunitionType());
        shot.setAmmoCarrier(bin.getEntity().getId());
    }

    /** The first mode that is (or is not) indirect fire, or -1. */
    private static int modeIndex(megamek.common.equipment.Mounted<?> m, boolean indirect) {
        for (int k = 0; k < m.getModesCount(); k++) if (m.getMode(k).isIndirect() == indirect) return k;
        return -1;
    }
    /** The number of the current mode, 0 without modes. */
    private static int modeNumber(megamek.common.equipment.Mounted<?> m) {
        for (int k = 0; k < m.getModesCount(); k++) if (m.getMode(k).equals(m.curMode())) return k;
        return 0;
    }
    // By reflection, so that this also runs on a MegaMek without named spotters.
    private static java.lang.reflect.Method canBeNamed, setNamed, getNamed;
    private static boolean namingLooked;
    private static synchronized boolean naming() {
        if (!namingLooked) {
            namingLooked = true;
            try {
                canBeNamed = megamek.common.compute.Compute.class.getMethod("canBeNamedSpotter", Game.class, Entity.class,
                      Entity.class, megamek.common.units.Targetable.class);
                setNamed = Entity.class.getMethod("setNamedSpotter", megamek.common.units.Targetable.class, int.class);
                getNamed = Entity.class.getMethod("getNamedSpotter", megamek.common.units.Targetable.class);
            } catch (ReflectiveOperationException e) {
                canBeNamed = setNamed = getNamed = null;
            }
        }
        return canBeNamed != null;
    }
    private static boolean canBeNamedSpotter(Game g, Entity attacker, Entity spotter, Entity target) {
        if (!naming()) return true;
        try {
            return (Boolean) canBeNamed.invoke(null, g, attacker, spotter, target);
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }
    private static void setNamedSpotter(Entity attacker, Entity target, int spotterId) {
        if (!naming()) return;
        try {
            setNamed.invoke(attacker, target, spotterId);
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }
    private static int namedSpotter(Entity attacker, Entity target) {
        if (!naming()) return Entity.NONE;
        try {
            return (Integer) getNamed.invoke(attacker, target);
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }
    /** Mirrors the server's provisional spotting order (TWGameManager.declareIndirectAttack) on this client only. */
    static megamek.common.ToHitData previewIndirect(Game g, Entity attacker, Entity target, Entity spotter,
            WeaponAttackAction shot, int mode) {
        if (spotter == null || !naming() || !canBeNamedSpotter(g, attacker, spotter, target)) return null;
        var mount = attacker.getEquipment(shot.getWeaponId());
        if (!mount.pendingMode().equals(Mounted.MODE_NONE) || !mount.canInstantSwitch(mode)) return null;
        int priorMode = modeNumber(mount);
        int priorBinding = namedSpotter(attacker, target);
        if (priorBinding != Entity.NONE && priorBinding != spotter.getId()) return null;
        boolean priorSpotting = spotter.isSpotting();
        int priorTarget = spotter.getSpotTargetId();
        // A unit that spots for another target keeps that target.
        if (!priorSpotting && priorTarget != Entity.NONE) return null;
        try {
            if (!priorSpotting) {
                spotter.setSpotting(true);
                spotter.setSpotTarget(target.getTargetType(), target.getId());
            }
            if (priorBinding == Entity.NONE) setNamedSpotter(attacker, target, spotter.getId());
            if (!mount.setMode(mode) || !mount.curMode().isIndirect()
                  || megamek.common.compute.Compute.findSpotter(g, attacker, target) != spotter) return null;
            return shot.toHit(g);
        } finally {
            try {
                mount.setMode(priorMode);
            } finally {
                try {
                    if (priorBinding == Entity.NONE) setNamedSpotter(attacker, target, priorBinding);
                } finally {
                    if (!priorSpotting) {
                        spotter.setSpotTargetId(priorTarget);
                        spotter.setSpotting(false);
                    }
                }
            }
        }
    }
    /** Why this unit may not spot for an indirect attack on the target, for the log. */
    private static String spotterWhy(Game g, Entity spotter, Entity target) {
        var why = new StringJoiner(", ");
        if (spotter.isDestroyed() || spotter.isDoomed()) why.add("destroyed");
        if (spotter.isShutDown()) why.add("shut down");
        if (spotter.getCrew().isUnconscious()) why.add("crew unconscious");
        if (spotter.isSpotting() && spotter.getSpotTargetId() != target.getId()) why.add("spots " + spotter.getSpotTargetId());
        if (spotter.getDisplacementAttack() != null) why.add("charging");
        var los = megamek.common.LosEffects.calculateLOS(g, spotter, target);
        if (!los.canSee()) why.add("no line of sight");
        else why.add("LOS mods " + los.losModifiers(g).getDesc());
        return why.toString();
    }
    static boolean ready(WeaponMounted w) {
        return w.isReady() && !w.isInoperable() && !w.isUsedThisRound() && !w.isBreached();
    }
    private static void fireReady(Game g, Entity a) {
        require(g.getPhase().isFiring() && g.getTurn() != null && g.getTurn().isValid(a.getOwnerId(), a, g)
              && !a.isDone() && a.isEligibleForFiring(), "inactive shooter");
        // A posture taken with TAG stays for this phase (Core p.53).
        require(Wire6.on() || a.getSecondaryFacing() == a.getFacing() && !a.getArmsFlipped(), "prior twist or flip");
        for (var seen : Collections.list(g.getActions())) require(seen.getEntityId() != a.getId(), "already declared");
    }
    private static boolean canFire(Game g, Entity a) {
        try {
            fireReady(g, a);
            return true;
        } catch (IllegalArgumentException e) {
            return false;
        }
    }
    /** FIRE request: the weapons of every unit in {@code pool}, the POOL row, this phase's declarations and the
     *  excluded targets. */
    static String fireSnapshot(Game g, Entity a, String policy, Set<Integer> excluded, List<Entity> pool) {
        return fireSnapshot(g, a, policy, excluded, pool, LeagueSeat.seed());
    }
    static String fireSnapshot(Game g, Entity a, String policy, Set<Integer> excluded, List<Entity> pool, String seed) {
        for (var u : pool) fireReady(g, u);
        var b = snapshot(g, a, "FIRE", policy);
        for (var u : pool) for (var w : u.getWeaponList()) {
            int eq = u.getEquipmentNum(w), l = loc(w.getLocation()), s = slot(u, w);
            if (eq < 0 || l < 0 || s < 0 || !ready(w) || !declarable(w)) continue;
            b.append("WEAPON\t").append(eq).append('\t').append(l).append('\t').append(s).append('\t').append(u.getId()).append('\n');
        }
        b.append("POOL");
        for (var u : pool) b.append('\t').append(u.getId());
        b.append('\n').append(Sides.phase(g, a, pool.stream().map(Entity::getId).toList(), Sides.Turns.of(g).players())).append(declRows(g, a));
        WirePhase.append(b, g, a);
        b.append(seed);
        excluded.stream().sorted().forEach(id -> b.append("EXCLUDE\t").append(id).append('\n'));
        return LeaguePhysical.withMovementOrders(g, b.append("END\n").toString());
    }

    /** This seat's firing turns this phase: round, entity, number of game actions before the turn. */
    private static synchronized void noteTurn(Game g, Entity shooter) {
        var ownTurns = clientState(g).ownTurns;
        int round = g.getCurrentRound();
        ownTurns.removeIf(t -> t[0] != round);
        ownTurns.add(new int[] {round, shooter.getId(), Collections.list(g.getActions()).size()});
    }
    /** One unit's declaration as read from the public action list. */
    /** The load of a weapon with a choice of ammunition: LB-X slug 0, cluster round 1; ATM standard 0, extended-range 1,
     *  high-explosive 2; MML LRM 0, SRM 1. Others -1. */
    static int load(AmmoType type) { return Wire6.load(type, loadOf(type)); }
    private static int loadOf(AmmoType type) {
        var munitions = type.getMunitionType();
        return switch (type.getAmmoType()) {
            case AC_LBX -> munitions.contains(AmmoType.Munitions.M_CLUSTER) ? 1 : 0;
            case ATM -> munitions.contains(AmmoType.Munitions.M_HIGH_EXPLOSIVE) ? 2 : munitions.contains(AmmoType.Munitions.M_EXTENDED_RANGE) ? 1 : 0;
            case MML -> type.hasFlag(AmmoType.F_MML_LRM) ? 0 : 1;
            default -> -1;
        };
    }

    static boolean hasLoads(Mounted<?> gun) {
        return Wire6.fed(gun) || gun.getType() instanceof megamek.common.equipment.WeaponType type && switch (type.getAmmoType()) {
            case AC_LBX, ATM, MML -> true;
            default -> false;
        };
    }

    private static final class Decl {
        final Entity u;
        int twist = 0, spotter = -1;
        boolean among;  // it shot at another enemy of the bot, which the programs are not told
        final java.util.Map<Integer, Integer> targets = new java.util.LinkedHashMap<>();
        final List<List<String>> ws = List.of(new ArrayList<>(), new ArrayList<>());
        final List<String> single = new ArrayList<>(), aim = new ArrayList<>(), loads = new ArrayList<>();
        Decl(Entity u) {
            this.u = u;
            twist = u.getArmsFlipped() ? LeagueArmReversal.WIRE_VALUE : offset(u);
        }
        String row() {
            var t = new ArrayList<>(targets.keySet());
            String t1 = t.isEmpty() ? "-1" : Integer.toString(t.get(0)), t2 = t.size() < 2 ? "-1" : Integer.toString(t.get(1));
            return "DECL\t" + u.getId() + '\t' + twist + '\t' + t1 + '\t' + (ws.get(0).isEmpty() ? "-" : String.join(",", ws.get(0)))
                  + '\t' + t2 + '\t' + (ws.get(1).isEmpty() ? "-" : String.join(",", ws.get(1))) + '\t'
                  + (single.isEmpty() ? "-" : String.join(",", single)) + '\t' + (aim.isEmpty() ? "-" : String.join(",", aim))
                  + '\t' + spotter + '\n' + (loads.isEmpty() ? "" : "LOAD\t" + u.getId() + '\t' + String.join(",", loads) + '\n');
        }
    }
    /** DECL rows: this phase's declarations in order, with this seat's empty turns from {@code ownTurns} in their place. */
    static synchronized String declRows(Game g, Entity actor) {
        var actions = Collections.list(g.getActions());
        var order = new ArrayList<Decl>();
        var byId = new java.util.HashMap<Integer, Decl>();
        var holds = new ArrayList<int[]>();
        for (var t : clientState(g).ownTurns) if (t[0] == g.getCurrentRound()) holds.add(t);
        // A noted unit that is not done did not take that turn. If a unit that held did, it is done without an action.
        var held = g.getEntitiesVector().stream().filter(e -> Sides.tookTurn(g, e) && e.getOwnerId() == actor.getOwnerId()
              && e.getId() != actor.getId() && holds.stream().noneMatch(t -> t[1] == e.getId())
              && actions.stream().noneMatch(x -> x.getEntityId() == e.getId())).map(Entity::getId).sorted().iterator();
        // Nor did one that is noted again later.
        var notTaken = holds.stream().filter(t -> g.getEntity(t[1]) != null && !g.getEntity(t[1]).isDone()
              || holds.subList(holds.indexOf(t) + 1, holds.size()).stream().anyMatch(s -> s[1] == t[1])).toList();
        holds.replaceAll(t -> notTaken.contains(t) && held.hasNext() ? new int[] {t[0], held.next(), t[2]} : t);
        holds.removeIf(notTaken::contains);
        if (!Sides.two(g)) {
            holds.clear();
            holds.addAll(Sides.holds(g, actor));
        }
        Decl cur = null;
        for (int j = 0; j <= actions.size(); j++) {
            for (var t : holds) {
                if (t[2] == j && !byId.containsKey(t[1]) && actions.stream().noneMatch(x -> x.getEntityId() == t[1])) {
                    Entity e = g.getEntity(t[1]);
                    if (e != null) {
                        var d = new Decl(e);
                        byId.put(t[1], d);
                        order.add(d);
                    }
                }
            }
            if (j == actions.size()) break;
            var ea = actions.get(j);
            Entity e = g.getEntity(ea.getEntityId());
            if (e == null || !(e instanceof Mek)) continue;
            cur = byId.computeIfAbsent(e.getId(), k -> {
                var d = new Decl(e);
                order.add(d);
                return d;
            });
            if (ea instanceof TorsoTwistAction tw) {
                cur.twist = Math.floorMod(tw.getFacing() - e.getFacing() + 3, 6) - 3;
            } else if (ea instanceof megamek.common.actions.FlipArmsAction fa && fa.getIsFlipped()) {
                cur.twist = 4;
            } else if (ea instanceof WeaponAttackAction w && w.getTargetType() == megamek.common.units.Targetable.TYPE_ENTITY) {
                var mount = e.getEquipment(w.getWeaponId());
                int l = loc(mount.getLocation()), sl = slot(e, mount);
                if (l < 0 || sl < 0 || !(mount instanceof WeaponMounted gun && declarable(gun))) continue;
                // The server consumes a teammate's SpotAction; the named spotter arrives in an entity update.
                Entity target = g.getEntity(w.getTargetId());
                if (Sides.among(actor, e, target)) {
                    cur.among = true;
                    continue;
                }
                if (target != null && !g.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND)) {
                    int bound = namedSpotter(e, target);
                    if (bound != Entity.NONE) {
                        Entity spotter = g.getEntity(bound);
                        require(spotter != null && !spotter.isHidden() && spotter.isSpotting()
                              && megamek.common.units.Targetable.isSameTarget(spotter.getSpotTarget(g), target),
                              "inconsistent public spotter binding");
                        require(cur.spotter == -1 || cur.spotter == bound, "conflicting public spotter bindings");
                        cur.spotter = bound;
                    }
                }
                String ls = l + ":" + sl;
                Integer k = cur.targets.get(w.getTargetId());
                if (k == null) {
                    if (cur.targets.size() >= 2) continue;
                    k = cur.targets.size();
                    cur.targets.put(w.getTargetId(), k);
                }
                cur.ws.get(k).add(ls);
                if (mount.curMode().equals("Single")) cur.single.add(ls);
                if (hasLoads(gun)) {
                    int load = Wire6.publicLoad(e, w, gun);
                    if (load >= 0) cur.loads.add(ls + ":" + load);
                }
                if (w.getAimedLocation() != Entity.LOC_NONE) {
                    for (int i = 0; i < LOC.length; i++) if (LOC[i] == w.getAimedLocation()) cur.aim.add(ls + ":" + i);
                }
            }
        }
        var b = new StringBuilder();
        for (var d : order) {
            if (d.u.getId() == actor.getId()) continue;
            if (!d.among) {
                b.append(d.row()).append(M1Actions.extras(g, d.u, d.twist, !d.targets.isEmpty())).append(Wire6.declared(g, d.u, null));
            } else if (!d.targets.isEmpty() || d.twist != 0 || actions.stream().anyMatch(x ->
                  x instanceof megamek.common.actions.SpotAction && x.getEntityId() == d.u.getId())) {
                b.append(d.row()).append(Wire6.declared(g, d.u, d.ws));
            }
        }
        return b.toString();
    }
    /** The side's units that may take this firing turn, in ascending order. */
    static List<Entity> firePool(Princess bot, Game g) {
        LeaguePhysical.forgetCharges(g, false);
        var turn = g.getTurn();
        return bot.getEntitiesOwned().stream().filter(e -> e instanceof Mek && turn != null && turn.isValid(e.getOwnerId(), e, g) && e.getOwnerId() == bot.getLocalPlayer().getId() && !bot.isRefusedThisPhase(e) && canFire(g, e))
              .sorted(Comparator.comparingInt(Entity::getId)).toList();
    }
    public record Turn(Entity shooter, FirePlan.Checked plan) {}
    /** The unit that fires this turn and its checked plan. A null plan leaves the unit to Princess Fixed. */
    public static Turn fireTurn(Princess bot, Entity hint) {
        if (!mine(bot)) return null;
        Game g = bot.getGame();
        Entity[] chosen = {hint};
        FirePlan.Checked plan = null;
        try {
            plan = fire(bot, hint, chosen);
        } finally {
            noteTurn(g, chosen[0]);
        }
        LeagueSeat.requireAccepted(bot, "FIRE", plan != null, "native fire refused");
        return new Turn(chosen[0], plan);
    }
    public static FirePlan.Checked fire(Princess bot, Entity actor) { return fire(bot, actor, new Entity[] {actor}); }
    private static FirePlan.Checked fire(Princess bot, Entity hint, Entity[] chosen) {
        String policy = policyFor(bot);
        if (!mine(bot)) return null;
        Entity actor = hint;
        Game g = bot.getGame();
        FirePlan.Checked plan = null;
        String reason = "ok", reply = "";
        int dropped = 0, ultra = 0, indirectShots = 0, aimed = 0, namedAmmo = 0;
        var why = new ArrayList<String>();
        var spotFaults = new ArrayList<String>();
        var excluded = new java.util.TreeSet<Integer>();
        var spots = new ArrayList<String>();
        try {
            require(actor.getOwnerId() == bot.getLocalPlayer().getId() && !actor.isHidden(), "wrong or hidden actor");
            var turn = g.getTurn();
            int index = g.getTurnIndex();
            var pool = firePool(bot, g);
            require(pool.contains(hint), "hint not in the pool");
            String plain = fireSnapshot(g, hint, policy, Set.of(), pool);
            // A target whose every planned shot is impossible in MegaMek is excluded and the program asked again, up to three times.
            for (int attempt = 0; plan == null; attempt++) {
                String before = fireSnapshot(g, actor, policy, excluded, attempt == 0 ? pool : List.of(actor));
                String fresh = WirePhase.check(g, actor, policy, excluded,
                      attempt == 0 ? pool : List.of(actor), before);
                reply = LiveBot.ask(exe(), before + fresh, "--phase", WirePhase.current(g, actor));
                require(turn == g.getTurn() && index == g.getTurnIndex() && plain.equals(fireSnapshot(g, hint, policy, Set.of(), pool)), "stale firing slot");
                var six = Wire6.answer(reply);
                String[] f = six.fields();
                if (f[0].equals("UNSUPPORTED")) throw new IllegalArgumentException(reply);
                require(f.length >= 2, "short reply");
                if (attempt == 0) {
                    int id = Integer.parseInt(f[1]);
                    actor = pool.stream().filter(e -> e.getId() == id).findFirst().orElseThrow(() -> new IllegalArgumentException("actor not in pool"));
                    chosen[0] = actor;
                    require(actor.getOwnerId() == bot.getLocalPlayer().getId() && !actor.isHidden(), "wrong or hidden actor");
                }
                require(f[1].equals(Integer.toString(actor.getId())), "wrong actor");
                if (f.length == 3 && f[0].equals("FIND")) {
                    var find = M1Actions.find(g, actor, f[2]);
                    plan = new FirePlan.Checked(List.of(find), List.of(), 0);
                    break;
                }
                if (f.length == 2 && f[0].equals("PASS")) {
                    six.send(bot, actor);
                    plan = new FirePlan.Checked(List.of(), List.of(), 0);
                    break;
                }
                // Optional tagged fields: SPOT names spotters (Core Rulebook p.62), SINGLE lists rapid-fire weapons firing one shot
                // (p.182), AIM lists aimed shots (p.70).
                var hexes = new ArrayList<String>();
                String spotField = "", singleField = "", aimField = "", binField = null;
                while (f.length >= 7 && java.util.Set.of("SPOT", "SINGLE", "AIM", "BIN", "XHEX").contains(f[f.length - 2])) {
                    switch (f[f.length - 2]) {
                        case "XHEX" -> hexes.addFirst(f[f.length - 1]);
                        case "SPOT" -> spotField = f[f.length - 1];
                        case "SINGLE" -> singleField = f[f.length - 1];
                        case "AIM" -> aimField = f[f.length - 1];
                        case "BIN" -> {
                            require(binField == null, "duplicate BIN field");
                            binField = f[f.length - 1];
                        }
                    }
                    f = java.util.Arrays.copyOf(f, f.length - 2);
                }
                require(f[0].equals("FIRE") && (f.length == 5 || f.length == 7), "unsupported plan");
                var bins = namedBins(actor, binField);
                var single = new HashSet<Integer>();
                for (String s : singleField.isEmpty() ? new String[0] : singleField.split(",")) single.add(Integer.parseInt(s));
                var aims = new java.util.HashMap<Integer, Integer>();
                for (String s : aimField.isEmpty() ? new String[0] : aimField.split(",")) {
                    String[] q = s.split(":");
                    int l = Integer.parseInt(q[1]);
                    require(q.length == 2 && l >= 0 && l < LOC.length, "AIM field");
                    aims.put(Integer.parseInt(q[0]), LOC[l]);
                }
                // Check each named spotter before any shot is judged with it.
                var named = new java.util.HashMap<Integer, Entity>();
                for (String pair : spotField.isEmpty() ? new String[0] : spotField.split(",")) {
                    String[] st = pair.split("[@:]");
                    require(st.length >= 2, "SPOT field");
                    int spotterId = Integer.parseInt(st[0]), targetId = Integer.parseInt(st[1]);
                    Entity spotter = g.getEntity(spotterId), target = g.getEntity(targetId);
                    require(spotter != null && target != null && spotter.getOwnerId() == actor.getOwnerId()
                          && spotterId != actor.getId(), "invalid spotter");
                    if (!canBeNamedSpotter(g, actor, spotter, target)) {
                        // This unit may not spot here. Its indirect shots are dropped below.
                        spotFaults.add(spotterId + "@" + targetId + " native " + (st.length > 2 ? "mod " + st[2] : "")
                              + " java: " + spotterWhy(g, spotter, target));
                        continue;
                    }
                    named.put(targetId, spotter);
                }
                int uid = actor.getId(), twist = Integer.parseInt(f[2]);
                int original = actor.getSecondaryFacing(), facing = Math.floorMod(actor.getFacing() + twist, 6);
                // Arms flipped with TAG stay so.
                boolean flipped = actor.getArmsFlipped(), reverse = twist == LeagueArmReversal.WIRE_VALUE && !flipped;
                require(!flipped || twist == LeagueArmReversal.WIRE_VALUE, "the arms are reversed");
                require(reverse || flipped || (twist >= -1 && twist <= 1 && (facing == original
                      || (actor.canChangeSecondaryFacing() && actor.isValidSecondaryFacing(facing)))), "invalid twist");
                require(!reverse || hexes.isEmpty(), "unsupported reversed arm hex attack");
                var commands = new ArrayList<EntityAction>();
                var tn = new ArrayList<Integer>();
                var mounts = new HashSet<Integer>();
                var blocked = new ArrayList<Integer>();
                var originalModes = new java.util.TreeMap<Integer, Integer>();
                var newModes = new java.util.TreeMap<Integer, Integer>();
                var links = new java.util.TreeMap<Integer, AmmoMounted>();
                int heat = 0;
                try (var posture = reverse ? LeagueArmReversal.preview(actor, commands) : null) {
                    six.aimTurret(actor);
                    if (!reverse && !flipped && facing != original) {
                        actor.setSecondaryFacing(facing, false);
                        require(actor.getSecondaryFacing() == facing, "twist failed");
                        commands.add(new TorsoTwistAction(uid, facing));
                    }
                    var targets = new ArrayList<Entity>();
                    for (int k = 3; k + 1 < f.length; k += 2) {
                        if (!f[k + 1].equals("-")) targets.add(g.getEntity(Integer.parseInt(f[k])));
                    }
                    for (int k = 3; k + 1 < f.length; k += 2) {
                        if (f[k + 1].equals("-")) continue;
                        int targetId = Integer.parseInt(f[k]);
                        Entity target = g.getEntity(targetId);
                        require(target != null && actor.isEnemyOf(target) && !target.isDoomed() && !target.isDestroyed()
                              && target.isDeployed() && target.getPosition() != null, "invalid target");
                        int fired = 0;
                        for (String field : f[k + 1].split(",")) {
                            int idx = Integer.parseInt(field);
                            require(idx >= 0 && idx < actor.getEquipment().size() && mounts.add(idx), "duplicate or invalid equipment");
                            var mount = actor.getEquipment(idx);
                            require(mount instanceof WeaponMounted w && actor.getWeaponList().contains(w) && ready(w), "invalid weapon");
                            var shot = new WeaponAttackAction(uid, targetId, idx);
                            nameBin(shot, bins.get(idx));
                            if (bins.get(idx) != null && hasLoads(mount)) {
                                links.put(idx, ((WeaponMounted) mount).getLinkedAmmo());
                                boolean loaded = actor.loadWeapon((WeaponMounted) mount, bins.get(idx));
                                require(!Wire6.on() || loaded, "could not preview named BIN");
                            }
                            if (aims.containsKey(idx)) {
                                // Aimed shot at an immobile target, or at any other with a targeting computer (Core
                                // Rulebook pp.70, 200).
                                shot.setAimingMode(target.isImmobile() ? megamek.common.enums.AimingMode.IMMOBILE
                                      : megamek.common.enums.AimingMode.TARGETING_COMPUTER);
                                shot.setAimedLocation(aims.get(idx));
                                aimed++;
                            }
                            // Indirect fire needs a target out of sight (Core Rulebook pp.62, 70) and is judged with the named spotter. Modes
                            // are tried on this client and restored below.
                            int directMode = mount.curMode().isIndirect() ? modeIndex(mount, false) : -1;
                            int indirectMode = modeIndex(mount, true);
                            if (directMode >= 0 || indirectMode >= 0) {
                                require(mount.pendingMode().equals(Mounted.MODE_NONE), "launcher mode change pending");
                                originalModes.putIfAbsent(idx, modeNumber(mount));
                            }
                            if (directMode >= 0) mount.setMode(directMode);
                            six.setMode(mount, idx, originalModes, single.contains(idx));
                            var hit = shot.toHit(g);
                            if (legal(hit.getValue()) > 12 && indirectMode >= 0) {
                                Entity spotter = named.get(targetId);
                                var viaSpotter = spotter == null ? Wire6.preview(g, mount, shot, indirectMode)
                                      : previewIndirect(g, actor, target, spotter, shot, indirectMode);
                                if (viaSpotter != null && legal(viaSpotter.getValue()) <= 12) {
                                    require(mount.setMode(indirectMode) && mount.curMode().isIndirect(), "launcher mode");
                                    hit = viaSpotter;
                                    why.add(idx + " " + mount.getName() + " at " + targetId + " indirect via " + (spotter == null ? "pod" : spotter.getId())
                                          + ": " + hit.getDesc());
                                }
                            }
                            if (originalModes.containsKey(idx) && modeNumber(mount) != originalModes.get(idx)) {
                                newModes.put(idx, modeNumber(mount));
                            }
                            int n = hit.getValue();
                            if (legal(n) <= 12) n = WirePhase.secondTarget(actor, target, targets, n);
                            if (legal(n) > 12) {
                                newModes.remove(idx);
                                dropped++;
                                why.add(idx + " " + mount.getName() + " at " + targetId + ": " + hit.getDesc());
                                continue;
                            }
                            fired++;
                            heat = Math.addExact(heat, mount.getCurrentHeat());
                            tn.add(n);
                            commands.add(shot);
                        }
                        if (fired == 0) blocked.add(targetId);
                    }
                    boolean unitShots = !tn.isEmpty();
                    for (String value : hexes) {
                        WeaponAttackAction shot;
                        if (value.split(":", -1).length == 5) {
                            shot = M1Actions.hexShot(g, actor, value, twist, unitShots, mounts);
                        } else {
                            int eq = Integer.parseInt(value.substring(0, value.indexOf(':')));
                            require(eq >= 0 && eq < actor.getEquipment().size() && actor.getEquipment(eq) instanceof WeaponMounted && !mounts.contains(eq), "XHEX weapon");
                            var gun = (WeaponMounted) actor.getEquipment(eq);
                            if (bins.get(eq) != null) {
                                links.put(eq, gun.getLinkedAmmo());
                                require(actor.loadWeapon(gun, bins.get(eq)), "could not preview hex BIN");
                            }
                            six.setMode(gun, eq, originalModes, single.contains(eq));
                            if (originalModes.containsKey(eq) && modeNumber(gun) != originalModes.get(eq)) newModes.put(eq, modeNumber(gun));
                            shot = Wire6.hexShot(g, actor, value, twist, unitShots, mounts, bins.get(eq));
                        }
                        int n = WirePhase.hexNumber(g, actor, shot, commands);
                        require(legal(n) <= 12, "XHEX cannot be executed: " + n);
                        heat = Math.addExact(heat, actor.getEquipment(shot.getWeaponId()).getCurrentHeat());
                        tn.add(n);
                        commands.add(shot);
                    }
                } finally {
                    for (var e : originalModes.entrySet()) actor.getEquipment(e.getKey()).setMode(e.getValue());
                    for (var e : links.entrySet()) {
                        if (e.getValue() != null) actor.loadWeapon((WeaponMounted) actor.getEquipment(e.getKey()), e.getValue());
                        else if (Wire6.on()) actor.getEquipment(e.getKey()).setLinked(null);
                    }
                    six.restore(actor);
                    if (!reverse && !flipped && facing != original) {
                        actor.setSecondaryFacing(original, false);
                        actor.setAlreadyTwisted(false);
                    }
                }
                require(dropped == 0, "selected FIRE has an unexecutable shot");
                require(mounts.containsAll(bins.keySet()), "BIN for undeclared weapon");
                require(plain.equals(fireSnapshot(g, hint, policy, Set.of(), pool)), "state changed during validation");
                if (!tn.isEmpty()) {
                    six.send(bot, actor);
                    // Launchers and guns that must change between direct and indirect fire.
                    for (var e : newModes.entrySet()) {
                        var mount = actor.getEquipment(e.getKey());
                        mount.setMode(e.getValue());
                        require(modeNumber(mount) == e.getValue(), "launcher mode not instant " + mount.getName());
                        bot.sendModeChange(actor.getId(), e.getKey(), e.getValue());
                    }
                    for (var c : commands) {
                        if (c instanceof WeaponAttackAction w && actor.getEquipment(w.getWeaponId()).curMode().isIndirect()) indirectShots++;
                    }
                    // Each Ultra AC fires at the planned rate (Core Rulebook p.182).
                    for (var c : commands) {
                        if (!(c instanceof WeaponAttackAction w)) continue;
                        var mount = actor.getEquipment(w.getWeaponId());
                        String want = single.contains(w.getWeaponId()) ? "Single" : "Ultra";
                        int mi = -1;
                        boolean ultraAc = false;
                        for (int k = 0; k < mount.getModesCount(); k++) {
                            if (mount.getMode(k).equals("Ultra")) ultraAc = true;
                            if (mount.getMode(k).equals(want)) mi = k;
                        }
                        if (!ultraAc) continue;
                        require(mi >= 0, "no " + want + " mode on " + mount.getName());
                        if (want.equals("Ultra")) ultra++;
                        if (mount.curMode().equals(want)) continue;
                        int heatBefore = mount.getCurrentHeat();
                        mount.setMode(mi);
                        require(mount.curMode().equals(want), want + " mode not instant " + mount.getName());
                        bot.sendModeChange(actor.getId(), w.getWeaponId(), mi);
                        heat = Math.addExact(heat, mount.getCurrentHeat() - heatBefore);
                    }
                    // Name the spotter, so that the server uses the same unit.
                    var indirectTargets = new java.util.TreeSet<Integer>();
                    for (var c : commands) {
                        if (c instanceof WeaponAttackAction w && actor.getEquipment(w.getWeaponId()).curMode().isIndirect()) {
                            indirectTargets.add(w.getTargetId());
                        }
                    }
                    for (int targetId : indirectTargets) {
                        Entity spotter = named.get(targetId);
                        if (spotter == null && Wire6.on()) continue; // already validated by Core without a spotter
                        require(spotter != null, "indirect shot without a named spotter");
                        commands.add(new megamek.common.actions.SpotAction(spotter.getId(), g.getEntity(targetId)));
                        spots.add(spotter.getId() + "@" + targetId);
                    }
                    // The server fires from the linked bin, so send each change as FireControl.loadAmmo does.
                    for (var c : commands) {
                        if (!(c instanceof WeaponAttackAction w)) continue;
                        var bin = bins.get(w.getWeaponId());
                        if (bin == null) continue;
                        require(actor.loadWeapon((WeaponMounted) actor.getEquipment(w.getWeaponId()), bin),
                              "could not load named BIN");
                        bot.sendAmmoChange(uid, w.getWeaponId(), w.getAmmoId(), w.getAmmoCarrier(), bin.getSwitchedReason());
                        namedAmmo++;
                    }
                    plan = new FirePlan.Checked(List.copyOf(commands), List.copyOf(tn), heat);
                } else {
                    throw new IllegalArgumentException("no executable selected shot");
                }
            }
        } catch (Exception | LinkageError e) {
            if (e instanceof InterruptedException) Thread.currentThread().interrupt();
            reason = e.toString();
        }
        log("{\"version\":2,\"bot\":" + json(bot.getName()) + ",\"round\":" + g.getCurrentRound() + ",\"actor\":" + actor.getId()
              + ",\"policy\":" + json(policy) + ",\"decision\":" + json(plan == null ? "fallback" : "accepted")
              + ",\"reason\":" + json(reason) + ",\"reply\":" + json(reply) + ",\"dropped\":" + dropped
              + ",\"excluded\":" + json(excluded.toString()) + ",\"ultra\":" + ultra + ",\"aimed\":" + aimed
              + ",\"namedAmmo\":" + namedAmmo + ",\"indirect\":" + indirectShots + ",\"spots\":" + json(String.join(",", spots))
              + ",\"spotFaults\":" + json(String.join(" | ", spotFaults))
              + ",\"drops\":" + json(String.join(" | ", why))
              + ",\"weaponHeat\":" + (plan == null ? "null" : plan.weaponHeat())
              + ",\"tn\":" + (plan == null ? "null" : plan.targetNumbers()) + "}", "queen.live.firelog");
        return plan;
    }

    private static int offset(Entity u) { return Math.floorMod(u.getSecondaryFacing() - u.getFacing() + 3, 6) - 3; }
    private static boolean physReady(Game g, Entity a) {
        return g.getPhase().isPhysical() && g.getTurn() != null && g.getTurn().isValid(a.getOwnerId(), a, g)
              && !a.isDone() && a.isEligibleForPhysical() && !a.isProne()
              && Collections.list(g.getActions()).stream().noneMatch(x -> x.getEntityId() == a.getId());
    }
    static String physSnapshot(Game g, Entity a, String policy, List<Entity> pool) {
        require(physReady(g, a), "inactive physical actor");
        for (var u : pool) require(physReady(g, u), "inactive physical pool unit");
        var b = snapshot(g, a, "PHYS", policy);
        b.append("POOL");
        for (var u : pool) b.append('\t').append(u.getId());
        b.append('\n');
        for (var u : g.getEntitiesVector()) {
            if (u.isDoomed() || u.isDestroyed() || u.getCrew().isDead() || !u.isDeployed() || u.getPosition() == null) continue;
            if (u == a) require(u.getDisplacementAttack() == null, "unsupported prior action");
            int twist = offset(u);
            require(Math.abs(twist) <= 1, "inconsistent orientation");
            b.append("PHYSICAL\t").append(u.getId()).append('\t').append(twist).append('\t')
             .append(bit(u.getAlreadyTwisted())).append('\t').append(bit(Wire6.armBarred(u, Mek.LOC_LEFT_ARM)))
             .append('\t').append(bit(Wire6.armBarred(u, Mek.LOC_RIGHT_ARM)))
             // A unit that spots for indirect fire this turn adds +1 to its physical attacks (Core Rulebook p.70).
             .append('\t').append(bit(u.isSpotting()))
             // A unit with flipped arms may not punch or push.
             .append('\t').append(bit(u.getArmsFlipped())).append('\n');
        }
        return b.append("END\n").toString();
    }
    /** Whether MegaMek allows this target number. Automatic hits count. */
    private static int legal(int n) {
        return n <= 12 && n != megamek.common.rolls.TargetRoll.CHECK_FALSE ? n : Integer.MAX_VALUE;
    }
    static PhysicalOption physical(Princess bot, Entity hint) {
        String policy = policyFor(bot);
        if (!mine(bot)) return null;
        LeagueSeat.requireAccepted(bot, "PHYS", false, "typed PHYS adapter unavailable");
        return null;
    }
}
