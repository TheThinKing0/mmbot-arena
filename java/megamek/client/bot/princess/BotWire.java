package megamek.client.bot.princess;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.HashMap;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.StringJoiner;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.function.Predicate;
import megamek.client.bot.PhysicalOption;
import megamek.common.CriticalSlot;
import megamek.common.Hex;
import megamek.common.actions.EntityAction;
import megamek.common.actions.KickAttackAction;
import megamek.common.actions.PunchAttackAction;
import megamek.common.actions.SpotAction;
import megamek.common.actions.TorsoTwistAction;
import megamek.common.actions.WeaponAttackAction;
import megamek.common.board.Board;
import megamek.common.enums.AimingMode;
import megamek.common.enums.MoveStepType;
import megamek.common.equipment.AmmoMounted;
import megamek.common.equipment.AmmoType;
import megamek.common.equipment.Mounted;
import megamek.common.equipment.WeaponMounted;
import megamek.common.game.Game;
import megamek.common.interfaces.ILocationExposureStatus;
import megamek.common.moves.MovePath;
import megamek.common.options.OptionsConstants;
import megamek.common.units.BipedMek;
import megamek.common.units.Entity;
import megamek.common.units.EntityMovementType;
import megamek.common.units.Mek;
import megamek.common.units.Targetable;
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
    static int mode(EntityMovementType t) {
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
    static boolean declarable(WeaponMounted w) {
        var type = w.getType();
        return !type.hasFlag(megamek.common.equipment.WeaponType.F_AMS) && !type.hasFlag(megamek.common.equipment.WeaponType.F_C3M)
              && !type.hasFlag(megamek.common.equipment.WeaponType.F_C3MBS) && !type.hasFlag(megamek.common.equipment.WeaponType.F_B_POD)
              && !type.hasFlag(megamek.common.equipment.WeaponType.F_VGL);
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
    /**
     * The roster unit supplies deployment, guest identity and battle value. For a guest,
     * the program sees the substitute from Guests.view for its design and equipment.
     */
    static void unit(StringBuilder b, Game g, Entity unit, Entity view, Entity actor, boolean start) {
        boolean waits = waiting(g, unit, start);
        boolean placing = !start && DeployWire.placing(g, unit);
        boolean off = waits || placing;
        b.append(Guests.row(unit));
        require(Wire6.mek(view) && !view.isAirborne() && (off || view.getBoardId() == actor.getBoardId()
              && view.isDeployed() && view.getPosition() != null && !view.isOffBoard()), "unsupported unit " + view.getId());
        String name = view.getShortNameRaw();
        require(!name.isBlank() && name.chars().noneMatch(Character::isISOControl) && !name.contains("\t"), "unit name");
        if (!X6.c3(g) && view == unit && view.hasAnyC3System()) {
            for (Entity other : g.getEntitiesVector()) {
                require(other == view || !view.onSameC3NetworkAs(other),
                      "C3 network formed (unit " + view.getId() + "): C3 is inert on the bridge");
            }
        }

        StringJoiner armor = new StringJoiner(","), internal = new StringJoiner(","), crit = new StringJoiner(",");
        StringJoiner ammo = new StringJoiner(",");
        for (int l : LOC) {
            armor.add(Integer.toString(Math.max(0, view.getArmor(l))));
            internal.add(Integer.toString(Math.max(0, view.getInternal(l))));
            int mask = 0;
            for (int i = 0; i < view.getNumberOfCriticalSlots(l); i++) {
                var s = view.getCritical(l, i);
                // A whole breached location has its own mask. A single breached slot,
                // a lost split mount or a disabled legacy suite counts as damaged.
                if (s != null && (s.isDamaged() || !Wire6.on() && silentSuite(view, l, i) || lostSplit(view, l, i)
                      || s.isBreached() && view.getLocationStatus(l) != ILocationExposureStatus.BREACHED)) {
                    mask |= 1 << i;
                }
            }
            crit.add(Integer.toString(mask));
        }
        for (int i = 1; i <= 3; i++) armor.add(Integer.toString(Math.max(0, view.getArmor(LOC[i], true))));
        for (var bin : view.getAmmo()) {
            int l = loc(bin.getLocation()), s = slot(view, bin);
            if (l < 0 || s < 0 || BigMeks.second(view, bin, s)) continue;
            ammo.add(l + ":" + s + ":" + BigMeks.rounds(view, bin, s));
        }
        int breached = 0;
        for (int i = 0; i < LOC.length; i++) {
            if (view.getLocationStatus(LOC[i]) == ILocationExposureStatus.BREACHED) breached |= 1 << i;
        }

        var p = view.getCrew();
        boolean movement = g.getPhase().isMovement() || g.getPhase().isDeployment();
        boolean done = Wire6.waitingDone(waits, movement, view.isDone());
        b.append("UNIT\t").append(view.getId()).append('\t').append(bit(actor.isEnemyOf(view))).append('\t')
              .append(name).append('\t').append(off ? 0 : view.getPosition().getX()).append('\t').append(off ? 0 : view.getPosition().getY())
              .append('\t').append(off ? 0 : view.getFacing()).append('\t').append(p.getGunnery()).append('\t')
              .append(p.getPiloting()).append('\t').append(view.heat).append('\t').append(bit(view.isProne()))
              .append('\t').append(bit(view.isShutDown())).append('\t').append(bit(p.isUnconscious())).append('\t')
              .append(CoreRows.pilotHits(p)).append('\t').append(bit(done)).append('\t').append(done ? mode(view.moved) : 0)
              .append('\t').append(done ? view.delta_distance : 0).append('\t').append(done ? view.mpUsed : 0)
              .append('\t').append(armor).append('\t').append(internal).append('\t').append(view.getWalkMP())
              .append('\t').append(view.getRunMPWithoutMASC()).append('\t').append(view.getJumpMP()).append('\t').append(crit)
              .append('\t').append(ammo.length() == 0 ? "-" : ammo.toString()).append('\t')
              .append(battleValue(unit)).append('\t').append(breached == 0 ? "-" : Integer.toString(breached))
              .append('\t').append(view.getTotalOArmor()).append('\n');
        if (waits) {
            b.append("WAIT\t").append(view.getId()).append('\t').append(view.getStartingPos())
                  .append('\t').append(view.getStartingOffset()).append('\n');
        }
        if (placing) b.append(DeployWire.row(g, unit));
        appendEquipment(b, view, movement, done);
        appendPhaseState(b, g, view);
    }

    private static void appendEquipment(StringBuilder b, Entity m, boolean movement, boolean done) {
        // Values the program must derive for this unit. It logs any difference.
        b.append("CHECK\t").append(m.getId()).append('\t').append(m.getWalkMP()).append('\t').append(m.getRunMPWithoutMASC())
              .append('\t').append(m.getJumpMP()).append('\t').append(m.getBasePilotingRoll().getValue()).append('\t')
              .append(Wire6.cooling(m)).append('\n');
        StringJoiner rounds = new StringJoiner(",");
        for (var bin : m.getAmmo()) {
            int l = loc(bin.getLocation()), s = slot(m, bin);
            if (l < 0 || s < 0 || BigMeks.second(m, bin, s) || load(bin.getType()) < 0) continue;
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
    }

    private static void appendPhaseState(StringBuilder b, Game g, Entity m) {
        // Damage taken this phase and not yet applied: id, doomed locations (one bit each), hit slots per location.
        int doomed = 0;
        var hitMasks = new StringJoiner(",");
        boolean pending = false;
        for (int i = 0; i < LOC.length; i++) {
            int l = LOC[i], mask = 0;
            if (m.getInternal(l) == megamek.common.equipment.IArmorState.ARMOR_DOOMED) doomed |= 1 << i;
            for (int k = 0; k < m.getNumberOfCriticalSlots(l); k++) {
                var s = m.getCritical(l, k);
                if (s != null && s.isHit() && !s.isDestroyed()) mask |= 1 << k;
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
            b.append("WARM\t").append(m.getId()).append('\t').append(Math.min(100, m.heatFromExternal))
                  .append('\t').append(Math.min(100, m.heatFromMagma))
                  .append(Wire6.on() ? "\t" + Wire6.gained(m) + Wire6.movementPart(m) : "").append('\n');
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
        b.append(Guests.row(m)).append("GONE\t").append(m.getId()).append('\t').append(bit(actor.isEnemyOf(m))).append('\t').append(name)
         .append('\t').append(pos == null ? 0 : pos.getX()).append('\t').append(pos == null ? 0 : pos.getY())
         .append('\t').append(Math.max(0, m.getFacing())).append("\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t0\t")
         .append(armor).append('\t').append(internal).append("\t0\t0\t0\t0,0,0,0,0,0,0,0\t-\t")
         .append(battleValue(m)).append("\t-\t").append(m.getTotalOArmor()).append('\n');
    }

    /** The last round, if the game has MegaMek's own turn limit: an undecided game is a draw then. */
    private static String turnLimit(Game g) {
        var options = g.getOptions();
        if (!options.booleanOption(megamek.common.options.OptionsConstants.VICTORY_USE_GAME_TURN_LIMIT)) return "";
        if (KitCapabilities.enabled("BOT_VICTORY")
              && !options.booleanOption(megamek.common.options.OptionsConstants.VICTORY_CHECK_VICTORY)
              && !options.booleanOption(megamek.common.options.OptionsConstants.VICTORY_USE_OBJECTIVES)) return "";
        int last = options.intOption(megamek.common.options.OptionsConstants.VICTORY_GAME_TURN_LIMIT);
        return last < g.getCurrentRound() ? "" : "LIMIT\t" + last + "\tdraw\n";
    }

    /** What rain, snow, wind and extreme temperatures do to every unit, in MegaMek's own numbers; nothing on an ordinary day.
     *  Modifiers of energy, ballistic, missile and other weapon attacks and of piloting rolls, the heat that the cold takes
     *  off (less than 0: heat added), and 1 if rain keeps hexes from being set on fire. */
    private static String weather(Game g, Entity actor) {
        var sky = g.getPlanetaryConditions();
        // WEATHER applies to the Mek roster, even when a vehicle requests the board.
        // Core keeps gravity on its own GRAVITY row for falls and jumps.
        boolean vehicle = KitCapabilities.stability() && !(actor instanceof Mek)
              && Game.rulesManager instanceof megamek.common.rules.core.CoreRulesManager;
        String gravityLabel = vehicle ? megamek.client.ui.Messages.getString("WeaponAttackAction.Gravity") : null;
        var row = new StringJoiner("\t", "WEATHER\t", "\n");
        boolean any = false;
        for (String type : new String[] {"ISMediumLaser", "ISAC5", "ISLRM5", "ISMachine Gun"}) {
            var weapon = (megamek.common.equipment.WeaponType) megamek.common.equipment.EquipmentType.get(type);
            int n = megamek.common.actions.compute.ComputeEnvironmentalToHitMods.compileEnvironmentalToHitMods(g, actor, actor, weapon,
                  null, null, false).getModifiers().stream().filter(x -> !x.description().equals("low visibility")
                        && !x.description().equals(gravityLabel))
                  .mapToInt(megamek.common.TargetRollModifier::value).sum();
            any |= n != 0;
            row.add(Integer.toString(n));
        }
        boolean wind = megamek.common.rules.core.CoreWeather.windy(sky);
        int balance = actor.addConditionBonuses(new megamek.common.rolls.PilotingRollData(actor.getId(), 0, "weather"),
              EntityMovementType.MOVE_NONE).getModifiers().stream()
              .filter(x -> !wind || !x.description().equals(sky.getWind().toString())).mapToInt(megamek.common.TargetRollModifier::value).sum();
        // The request needs the outdoor value even if its actor is sheltered, and a Mek's even if a vehicle asks (Core p.121).
        if (wind) balance++;
        else if (Wire6.structuresOn() && actor.getPosition() != null && actor.getElevation() == 0
              && g.getHexOf(actor).containsTerrain(Terrains.BUILDING)) balance += sky.getWindPilotPenalty(actor);
        int extreme = sky.getTemperatureDifference(50, -30), cooling = sky.getTemperature() > 50 ? -extreme : extreme;
        var w = sky.getWeather();
        boolean rain = w.isLightRain() || w.isModerateRain() || w.isHeavyRainOrDownpour() || w.isGustingRain() || w.isLightningStorm();
        // Core pp.120-121: level of the temperature, Wind, rain or snowfall; nothing under Total Warfare.
        int[] core = megamek.common.rules.core.CoreWeather.effects(sky);
        if (core.length != 0) {
            cooling = -2 * core[0];
            rain |= core[2] != 0;
        }
        row.add(Integer.toString(balance)).add(Integer.toString(cooling)).add(Integer.toString(bit(rain)));
        if (core.length != 0 && (core[0] != 0 || core[1] != 0 || core[2] != 0)) {
            row.add("C1").add(Integer.toString(core[1])).add(Integer.toString(core[0]));
            any = true;
        }
        // Entity.hasBAP disables probes under EMI, independently of the attack modifier.
        if (sky.getEMI().isEMI()) {
            row.add("EMI");
            any = true;
        }
        // Core p.121: tenths of a G above Terran standard. The Core patch makes it change falls and jumps only.
        int gravity = Math.round(sky.getGravity() * 10) - 10;
        return (any || balance != 0 || cooling != 0 || rain ? row.toString() : "") + (gravity != 0 ? "GRAVITY\t" + gravity + "\n" : "");
    }

    static StringBuilder snapshot(Game g, Entity actor, String kind, String policy) {
        return snapshot(g, actor, kind, policy, false);
    }
    static StringBuilder snapshot(Game g, Entity actor, String kind, String policy, boolean start) {
        return snapshot(g, actor, kind, policy, start, false);
    }

    /** Write the common BOT2 rows in wire order. The phase adds its own rows and END. */
    static StringBuilder snapshot(Game g, Entity actor, String kind, String policy, boolean start, boolean recording) {
        require(POLICIES.contains(policy), "unknown policy");
        require(OptionsConstants.RULES_CORE.equals(g.getOptions().stringOption(OptionsConstants.RULES_SYSTEM))
                && !g.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND), "requires open Core");
        var board = g.getBoard(actor);
        var state = clientState(g);
        require(!LobbyCompatibility.ambiguousDesigns(g), "unsupported unit design");
        var b = new StringBuilder(32768);
        String weather = weather(g, actor);
        b.append("BOT2\t").append(kind).append('\t').append(policy).append('\t')
              .append(g.getPhase().isDeployment() ? Math.max(1, g.getCurrentRound()) : g.getCurrentRound())
              .append('\t').append(actor.getId()).append('\t').append(board.getWidth()).append('\t')
              .append(board.getHeight()).append('\n').append(weather);
        if (g.getOptions().booleanOption(OptionsConstants.ADVANCED_COMBAT_FLOATING_CRITS)) {
            b.append("OPTIONS\tfloating_crits\n");
        }
        b.append(turnLimit(g));
        appendTerrain(b, g, board, state.fireSeen);

        // Apply visibility before any consumer sees the roster, including victory and ally rows.
        // Wire6 also needs the live Mek views in exactly the order of the UNIT rows.
        List<Entity> units = visibleRoster(g, actor);
        var outOfGame = g.getOutOfGameEntitiesVector();
        var alive = new ArrayList<Entity>();
        var marks = kind.equals("ACT") || kind.equals("MOVE") ? new ArrayList<QuietRounds.Mark>() : null;
        for (Entity m : units) {
            if (!MixedUnits.roster(m)) continue;
            if (outOfGame.contains(m) || m.isOffBoard() || m.isDestroyed() || m.isDoomed() || m.getCrew().isDead()
                  || (!waiting(g, m, start) && (start || !DeployWire.placing(g, m))
                        && (!m.isDeployed() || m.getPosition() == null || !g.getBoard(actor).contains(m.getPosition())))) {
                gone(b, m, actor);
                continue;
            }
            Entity view = Guests.view(m);
            unit(b, g, m, view, actor, start);
            if (marks != null) marks.add(QuietRounds.Mark.of(m, actor));
            M1Actions.held(b, m);
            alive.add(view);
        }

        MixedUnits.contacts(b, g, actor, kind, units, recording);
        if (marks != null) {
            var counter = state.quiet.computeIfAbsent(actor.getOwnerId(), ignored -> new QuietRounds());
            int quiet = counter.note(g.getCurrentRound(), marks);
            if (quiet > 0) b.append("QUIET\t").append(quiet).append('\n');
        }
        VictoryWire.append(b, g, actor, units);
        b.append(Sides.allies(g, actor, units));
        if (kind.equals("FOCUS") || KitCapabilities.stability() && kind.equals("GROUND")) {
            var owned = units.stream().filter(e -> e.getOwnerId() == actor.getOwnerId() && MixedUnits.commanded(e))
                  .map(Entity::getId).toList();
            b.append(Sides.seat(g, owned));
        }
        Wire6.state(b, g, actor, alive, units, recording ? "LOG" : kind);
        if (BlindFire.supported(g) && (kind.equals("ACT") || kind.equals("MOVE") || kind.equals("FIRE"))) {
            b.append("SIMFIRE\t1\n");
        }
        if (!kind.equals("FOCUS") && state.focusRound == g.getCurrentRound()) {
            b.append(Guests.focus(g, actor, state.focusRow));
        }
        return b;
    }

    private static List<Entity> visibleRoster(Game g, Entity actor) {
        var units = new ArrayList<>(g.getEntitiesVector());
        for (Entity unit : g.getOutOfGameEntitiesVector()) {
            if (!units.contains(unit)) units.add(unit);
        }
        if (MixedUnits.active(g)) {
            units.removeIf(e -> e.isEnemyOf(actor) && !MixedUnits.visible(g, e, actor));
        }
        units.sort(Comparator.comparingInt(Entity::getId));
        return units;
    }

    /** Each hex's extra terrain rows precede its HEX row. Fire age belongs to this client. */
    private static void appendTerrain(StringBuilder b, Game g, Board board, Map<String, Integer> fireSeen) {
        for (int y = 0; y < board.getHeight(); y++) {
            for (int x = 0; x < board.getWidth(); x++) {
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
                if (h.containsTerrain(Terrains.IMPASSABLE)) b.append("IMPASSABLE\t").append(x).append('\t').append(y).append('\n');
                int magma = h.terrainLevel(Terrains.MAGMA);
                if (magma > 0) b.append("MAGMA\t").append(x).append('\t').append(y).append('\t').append(magma).append('\n');
                if (h.containsTerrain(Terrains.HAZARDOUS_LIQUID)) b.append("ACID\t").append(x).append('\t').append(y).append('\n');
                // Known terrain: woods or jungle (max 2), water depth, rough or rubble, road or pavement, ice. Other kinds are ignored.
                int woods = Math.min(2, Math.max(level(h, Terrains.WOODS), level(h, Terrains.JUNGLE)));
                b.append("HEX\t").append(x).append('\t').append(y).append('\t').append(h.getLevel()).append('\t')
                      .append(woods).append('\t').append(level(h, Terrains.WATER)).append('\t')
                      .append(bit(h.containsTerrain(Terrains.ROUGH)) + bit(h.containsTerrain(Terrains.RUBBLE))).append('\t')
                      .append(bit(h.containsTerrain(Terrains.ROAD) || h.containsTerrain(Terrains.PAVEMENT) || Wire6.flush(h))).append('\t')
                      .append(bit(h.containsTerrain(Terrains.ICE))).append('\t')
                      .append(level(h, Terrains.BUILDING)).append('\t').append(level(h, Terrains.BLDG_ELEV));
                // Fire: 1 set this turn, 2 burning since an earlier turn. Smoke: 1 light, 2 heavy (Core Rulebook pp.102, 123-124).
                int fire = 0, smoke = level(h, Terrains.SMOKE);
                if (smoke > 2) smoke = 1;
                if (h.containsTerrain(Terrains.FIRE)) {
                    int seen = fireSeen.computeIfAbsent(board.getBoardId() + ":" + x + ":" + y, k -> g.getCurrentRound());
                    fire = h.getFireTurn() > 0 || seen < g.getCurrentRound() ? 2 : 1;
                } else {
                    fireSeen.remove(board.getBoardId() + ":" + x + ":" + y);
                }
                if (fire != 0 || smoke != 0) b.append('\t').append(fire).append('\t').append(smoke);
                b.append('\n');
            }
        }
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
        Entity anchor = withWaiting(bot, bot.getEntitiesOwned()).stream().filter(e -> !MixedUnits.active(g) || MixedUnits.commanded(e)).filter(e -> (waiting(g, e) || e.isDeployed() && e.getPosition() != null)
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
        if (MixedUnits.active(g)) return MixedUnits.slots(g, actor);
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

    /** The first line that differs. */
    private static String changed(String a, String b) {
        String[] x = a.split("\n"), y = b.split("\n");
        int k = 0;
        while (k < Math.min(x.length, y.length) && x[k].equals(y[k])) k++;
        return (k < x.length ? x[k] : "end") + " | " + (k < y.length ? y[k] : "end");
    }

    /** The current Battle Value, whatever other threads calculate. */
    static int battleValue(Entity m) {
        return m.getUseManualBV() ? m.getManualBV() : megamek.common.battleValue.BVCalculator.getBVCalculator(m)
              .calculateBV(false, false);
    }

    static Entity activate(Princess bot, List<Entity> onBoard, Predicate<Entity> refused) {
        var all = withWaiting(bot, onBoard);
        String policy = policyFor(bot);
        if (!mine(bot)) return null;
        var own = all.stream().filter(e -> MixedUnits.commanded(e) && MixedTurns.available(bot.getGame(), e)).toList();
        if (!MixedUnits.active(bot.getGame()) && own.size() < all.size() && own.stream().allMatch(e -> e.isDone() || e.isImmobile() || !e.isDeployed())) return null;
        Game g = bot.getGame();
        String reason = "ok";
        var again = new ArrayList<String>();
        Entity choice = null;
        try {
            var turn = g.getTurn();
            require(turn != null && !g.getPhase().isSimultaneous(g), "nonstandard turn");
            for (int refresh = 0; choice == null; refresh++) {
                var pool = own.stream().map(e -> g.getEntity(e.getId())).filter(e -> e != null).filter(e -> !e.isDone() && !refused.test(e) && !e.isOffBoard() && (e.isDeployed() || waiting(g, e))
                        && e.getOwnerId() == bot.getLocalPlayer().getId() && turn.isValid(e.getOwnerId(), e, g)
                        && !e.isImmobile()).sorted(Comparator.comparingInt(Entity::getId)).toList();
                require(!pool.isEmpty(), "empty pool");
                Entity other = MixedUnits.active(g) && bot instanceof UnifiedNativeBot seat ? seat.otherToMove() : null;
                String waits = MixedUnits.waits(g, pool.getFirst(), other);
                if (pool.size() == 1 && waits.isEmpty()) {
                    choice = pool.getFirst();
                } else {
                    var anchor = pool.getFirst();
                    String before = snapshot(g, anchor, "ACT", policy).append(slots(g, anchor)).append(R1Movement.context(g, anchor, bot.getLocalPlayer())).append(LeagueSeat.seed()).toString();
                    var ids = new StringJoiner("\t", "POOL\t", "\n");
                    pool.forEach(e -> ids.add(Integer.toString(e.getId())));
                    String frame = LeaguePhysical.withMovementOrders(g, before + ids + waits + "END\n");
                    String answer = LiveBot.ask(exe(), frame);
                    require(g.getTurn() == turn, "stale pool: another turn");
                    // Entity.equals compares ids, even after a packet replaced the object.
                    boolean same = own.stream().map(e -> g.getEntity(e.getId())).filter(e -> e != null).filter(e -> !e.isDone() && !refused.test(e) && !e.isOffBoard() && (e.isDeployed() || waiting(g, e))
                        && e.getOwnerId() == bot.getLocalPlayer().getId() && turn.isValid(e.getOwnerId(), e, g)
                        && !e.isImmobile()).sorted(Comparator.comparingInt(Entity::getId)).toList().equals(pool) && pool.stream().allMatch(e -> g.getEntity(e.getId()) == e);
                    if (same && !waits.isEmpty()) same = g.getEntity(other.getId()) == other && !refused.test(other)
                          && turn.isValid(other.getOwnerId(), other, g) && waits.equals(MixedUnits.waits(g, anchor, other));
                    String after = same ? LeaguePhysical.withMovementOrders(g, snapshot(g, anchor, "ACT", policy).append(slots(g, anchor)).append(R1Movement.context(g, anchor, bot.getLocalPlayer())).append(LeagueSeat.seed()).toString() + ids + waits + "END\n") : "pool";
                    if (!frame.equals(after)) {
                        require(refresh < 3, same ? "stale pool" : "stale ACT input");
                        again.add(changed(frame, after));
                        continue;
                    }
                    choice = !waits.isEmpty() && answer.equals("WAIT\t" + other.getId()) ? other
                          : pool.stream().filter(e -> answer.equals("ACT\t" + e.getId())).findFirst()
                          .orElseThrow(() -> new IllegalArgumentException(answer));
                }
            }
        } catch (Exception | LinkageError e) {
            if (e instanceof InterruptedException) Thread.currentThread().interrupt();
            reason = e.toString();
        }
        log("{\"bot\":" + json(bot.getName()) + ",\"round\":" + g.getCurrentRound() + ",\"policy\":" + json(policy)
              + ",\"actor\":" + (choice == null ? -1 : choice.getId()) + ",\"reason\":" + json(reason) + (again.isEmpty() ? "" : ",\"again\":" + json(again.toString()))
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
    static MovePath route(Game g, Entity actor, String body, boolean run, int boosters, Wire6.Answer six) {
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
        actor.setElevation(six.entryLevel(actor, board.getHex(hex)));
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
        six.start(path, entry, body.startsWith("J"));
        if (entry) {
            if (body.startsWith("J")) path.addStep(MoveStepType.START_JUMP);
            path.addStep(MoveStepType.DEPLOY);
            if (!body.startsWith("J")) six.checkEntry(path);
            if (body.startsWith("J")) body = body.length() == 1 ? "H" : body.substring(1);
        }
        int nth = 0, travel = 0;
        if (!body.equals("H")) for (char c : body.toCharArray()) {
            if ("FBQWXZ".indexOf(c) >= 0) six.floor(path, travel++);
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
            if ("FBQWXZ".indexOf(c) >= 0) six.checkStep(path, travel - 1);
            var step = path.getLastStep();
            require(step != null && step.getType() == type, "dropped step " + c);
            require(step.getMovementType(false) != EntityMovementType.MOVE_ILLEGAL,
                  "illegal step " + c + " at " + step.getPosition() + " mp " + step.getMpUsed());
        }
        if (attack.isEmpty()) six.checkLanding(path);
        if (!attack.isEmpty()) {
            var target = g.getEntity(Integer.parseInt(attack.substring(1)));
            require(target != null && actor.isEnemyOf(target), "charge or DFA target");
            var type = attack.charAt(0) == 'C' ? MoveStepType.CHARGE : MoveStepType.DFA;
            if (type == MoveStepType.CHARGE) six.floor(path, travel);
            path.addStep(type, target);
            if (type == MoveStepType.CHARGE) six.checkStep(path, travel);
            var step = path.getLastStep();
            require(step != null && step.getType() == type && step.getPosition().equals(target.getPosition()),
                  "dropped " + type);
            require(step.getMovementType(false) != EntityMovementType.MOVE_ILLEGAL, "illegal " + type);
        }
        require(path.isMoveLegal(), "illegal route");
        return path;
    }
    /** The hex the move ends in; before a charge or death from above, the hex it starts from. */
    static megamek.common.board.Coords endHex(MovePath p) {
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
        require(actor.isProne() || Wire6.structuresOn() && Wire6.mek(actor) && actor.mpUsed > 0, "continued turn while standing");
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
        if (!mine(bot) || !MixedUnits.commanded(actor)) return null;
        Game g = bot.getGame();
        long start = System.nanoTime();
        int round = g.getCurrentRound();
        String reason = "ok", reply = "", used = "", limit = "", windowRow = "";
        MovePath answer = null;
        boolean exact = false, leftFallHex = false, liveChoice = false;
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
            for (int refresh = 0; ; refresh++) {
                String before = snapshot(g, actor, "MOVE", policy).append(slots(g, actor)).append(R1Movement.context(g, actor, bot.getLocalPlayer())).append(LeagueSeat.seed()).append(windowRow).toString();
                String frame = LeaguePhysical.withMovementOrders(g, before + "END\n");
                reply = LiveBot.ask(exe(), frame);
                require(g.getTurn() == turn, "stale movement turn");
                if (frame.equals(LeaguePhysical.withMovementOrders(g, before + "END\n"))
                      && before.equals(snapshot(g, actor, "MOVE", policy).append(slots(g, actor)).append(R1Movement.context(g, actor, bot.getLocalPlayer())).append(LeagueSeat.seed()).append(windowRow).toString())) break;
                require(Wire6.artilleryEnabled() && refresh < 2 && g.getEntity(actor.getId()) == actor
                      && !actor.isDone() && g.getPhase().isMovement(), "stale request");
            }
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
            if (answer == null && KitCapabilities.stability() && !continued && actor.isDeployed()
                  && bot instanceof UnifiedNativeBot seat && seat.getGame() == g && g.getTurn() == turn
                  && six.deckToWater(g,actor,x,y)) {
                // Reject the unplayable descent. A fresh worker choice
                // among host-checked paths still belongs to this actor.
                answer = FieldOrders.liveMove(seat,actor);
                liveChoice = true;
                reason = "live paths after deck descent";
            }
            require(answer != null, "no executable route " + errors);
            if (continued) reason = "window";
            // The server refuses a continued move that stays in the hex the unit fell into while another unit is there and a
            // way out exists.
            if (continued && bot instanceof PrincessFixed fixed && fixed.forcedExit(actor, answer)) {
                var out = leaveFallHex(g, actor);
                if (out != null) {
                    answer = out;
                    leftFallHex = true;
                    if (MixedUnits.active(g) && bot instanceof UnifiedNativeBot nativeBot)
                        nativeBot.forcedExitPath = out;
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
        LeagueSeat.requireAccepted(bot, "MOVE", ok && (leftFallHex || liveChoice || (exact && !reason.startsWith("fallback"))), reason);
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
                if (BigMeks.enabled() && actor.isSuperHeavy() && actor.getCritical(LOC[l], s).getMount2() != null
                      && (bins.containsKey(eq) || bin.getUsableShotsLeft() <= 0 || bin.isInoperable())) continue;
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
    static int modeIndex(megamek.common.equipment.Mounted<?> m, boolean indirect) {
        for (int k = 0; k < m.getModesCount(); k++) if (m.getMode(k).isIndirect() == indirect) return k;
        return -1;
    }
    /** The number of the current mode, 0 without modes. */
    static int modeNumber(megamek.common.equipment.Mounted<?> m) {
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
    private static boolean canBeNamedSpotter(Game g, Entity attacker, Entity spotter, megamek.common.units.Targetable target) {
        if (!naming()) return true;
        try {
            return (Boolean) canBeNamed.invoke(null, g, attacker, spotter, target);
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }
    static void setNamedSpotter(Entity attacker, megamek.common.units.Targetable target, int spotterId) {
        if (!naming()) return;
        try {
            setNamed.invoke(attacker, target, spotterId);
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }
    static int namedSpotter(Entity attacker, megamek.common.units.Targetable target) {
        if (!naming()) return Entity.NONE;
        try {
            return (Integer) getNamed.invoke(attacker, target);
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
        }
    }
    /** Mirrors the server's provisional spotting order (TWGameManager.declareIndirectAttack) on this client only. */
    static megamek.common.ToHitData previewIndirect(Game g, Entity attacker, megamek.common.units.Targetable target, Entity spotter,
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
        return !RideOrders.blocked(w) && w.isReady() && !w.isInoperable() && !w.isUsedThisRound() && !w.isBreached();
    }
    private static void fireReady(Game g, Entity a) {
        require(g.getPhase().isFiring() && BlindFire.eligible(g, a)
              && !a.isDone() && a.isEligibleForFiring(), "inactive shooter");
        // A posture taken with TAG stays for this phase (Core p.53).
        require(Wire6.on() || a.getSecondaryFacing() == a.getFacing() && !a.getArmsFlipped(), "prior twist or flip");
        for (var seen : MixedUnits.ordinaryActions(g)) require(seen.getEntityId() != a.getId(), "already declared");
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
        var b = BlindFire.snapshot(g, a, policy);
        for (var u : pool) for (var w : u.getWeaponList()) {
            int eq = u.getEquipmentNum(w), l = loc(w.getLocation()), s = slot(u, w);
            if (RideOrders.blocked(w)) {
                Entity rider = u.getExteriorUnitAt(w.getLocation(), w.isRearMounted());
                require(rider != null && l >= 0 && s >= 0, "blocked mount");
                b.append("BAMASK1\t").append(u.getId()).append('\t').append(rider.getId())
                        .append('\t').append(l).append(':').append(s).append('\n');
                continue;
            }
            if (eq < 0 || l < 0 || s < 0 || !ready(w) || !declarable(w)) continue;
            b.append("WEAPON\t").append(eq).append('\t').append(l).append('\t').append(s).append('\t').append(u.getId()).append('\n');
        }
        b.append("POOL");
        for (var u : pool) b.append('\t').append(u.getId());
        b.append('\n').append(BlindFire.active(g) ? Guests.seat(g, a, pool) : Sides.phase(g, a, pool.stream().map(Entity::getId).toList(), Sides.Turns.of(g).players())).append(declRows(g, a));
        WirePhase.append(b, g, a);
        b.append(seed);
        excluded.stream().sorted().forEach(id -> b.append("EXCLUDE\t").append(id).append('\n'));
        return LeaguePhysical.withMovementOrders(g, b.append("END\n").toString());
    }

    /** This seat's firing turns this phase: round, entity, number of game actions before the turn. */
    static synchronized void noteTurn(Game g, Entity shooter) {
        var ownTurns = clientState(g).ownTurns;
        int round = g.getCurrentRound();
        ownTurns.removeIf(t -> t[0] != round);
        ownTurns.add(new int[] {round, shooter.getId(), BlindFire.actions(g, shooter).size()});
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
        String outsideSpot = "";
        boolean among;  // it shot at another enemy of the bot, which the programs are not told
        final java.util.Map<Integer, Integer> targets = new java.util.LinkedHashMap<>();
        final List<List<String>> ws = new ArrayList<>(List.of(new ArrayList<>(), new ArrayList<>()));
        static final boolean MULTI = !"0".equals(System.getenv("BOT_CORE_MULTI"));
        final List<String> single = new ArrayList<>(), aim = new ArrayList<>(), loads = new ArrayList<>();
        Decl(Entity u) {
            this.u = u;
            twist = Guests.is(u) ? 0 : u.getArmsFlipped() ? LeagueArmReversal.WIRE_VALUE : offset(u);
        }
        String row() {
            var t = new ArrayList<>(targets.keySet());
            String t1 = t.isEmpty() ? "-1" : Integer.toString(t.get(0)), t2 = t.size() < 2 ? "-1" : Integer.toString(t.get(1));
            if (t.size() > 2) t2 = "T1:" + t.subList(1, t.size()).stream().map(String::valueOf)
                  .collect(java.util.stream.Collectors.joining(","));
            return "DECL\t" + u.getId() + '\t' + twist + '\t' + t1 + '\t' + (ws.get(0).isEmpty() ? "-" : String.join(",", ws.get(0)))
                  + '\t' + t2 + '\t' + (ws.get(1).isEmpty() ? "-" : ws.subList(1, ws.size()).stream().map(list -> String.join(",", list))
                        .collect(java.util.stream.Collectors.joining(";"))) + '\t'
                  + (single.isEmpty() ? "-" : String.join(",", single)) + '\t' + (aim.isEmpty() ? "-" : String.join(",", aim))
                  + '\t' + spotter + '\n' + (loads.isEmpty() ? "" : "LOAD\t" + u.getId() + '\t' + String.join(",", loads) + '\n');
        }
    }
    /** DECL rows: this phase's declarations in order, with this seat's empty turns from {@code ownTurns} in their place. */
    static synchronized String declRows(Game g, Entity actor) {
        var actions = BlindFire.actions(g, actor);
        var missing = Wire6.missingPrimaries(g, actor, actions);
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
        if (!Sides.two(g) && !BlindFire.active(g)) {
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
            if (!MixedUnits.publicMek(g, e, actor)) continue;
            if (Guests.is(e)) {
                // The public action identifies the guest, even when its mounts cannot be mapped.
                byId.computeIfAbsent(e.getId(), k -> {
                    var d = new Decl(e);
                    order.add(d);
                    return d;
                });
                continue;
            }
            cur = byId.computeIfAbsent(e.getId(), k -> {
                var d = new Decl(e);
                order.add(d);
                return d;
            });
            if (ea instanceof TorsoTwistAction tw) {
                cur.twist = BigMeks.twist(e, tw.getFacing());
            } else if (ea instanceof megamek.common.actions.FlipArmsAction fa && fa.getIsFlipped()) {
                cur.twist = 4;
            } else if (ea instanceof WeaponAttackAction w && w.getTargetType() == megamek.common.units.Targetable.TYPE_ENTITY) {
                var mount = e.getEquipment(w.getWeaponId());
                int l = loc(mount.getLocation()), sl = slot(e, mount);
                if (l < 0 || sl < 0 || !(mount instanceof WeaponMounted gun && declarable(gun))) continue;
                // The server consumes a teammate's SpotAction; the named spotter arrives in an entity update.
                Entity target = g.getEntity(w.getTargetId());
                if (missing.contains(e.getId())) continue;
                if (MixedUnits.active(g) && !MixedUnits.publicMek(g, target, actor)) {
                    // The mount is outside the Mek projection. Its public actor stays.
                    continue;
                }
                if (Sides.among(actor, e, target)) {
                    cur.among = true;
                    continue;
                }
                if (target != null && !g.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND)) {
                    int bound = namedSpotter(e, target);
                    if (bound != Entity.NONE) {
                        Entity spotter = g.getEntity(bound);
                        if (MixedUnits.active(g) && !MixedUnits.publicMek(g, spotter, actor)) {
                            // A named spotter is public, but a non-Mek has no slot in the firing roster.
                            if (spotter == null || !MixedUnits.visible(g, spotter, actor) || !spotter.isSpotting()
                                  || !megamek.common.units.Targetable.isSameTarget(spotter.getSpotTarget(g), target)) continue;
                            var mods = megamek.common.compute.Compute.namedSpotterModifiers(g, e, spotter, target);
                            if (mods == null || cur.spotter != -1) continue;
                            String binding = "XACT1\t" + e.getId() + "\t" + bound + "\t" + target.getId() + "\t" + mods.getValue() + "\n";
                            if (!cur.outsideSpot.isEmpty() && !cur.outsideSpot.equals(binding)) continue;
                            cur.outsideSpot = binding;
                        } else {
                        require(spotter != null && !spotter.isHidden() && spotter.isSpotting()
                              && megamek.common.units.Targetable.isSameTarget(spotter.getSpotTarget(g), target),
                              "inconsistent public spotter binding");
                        require(cur.spotter == -1 || cur.spotter == bound, "conflicting public spotter bindings");
                        if (!cur.outsideSpot.isEmpty()) continue;
                        cur.spotter = bound;
                        }
                    }
                }
                String ls = l + ":" + sl;
                Integer k = cur.targets.get(w.getTargetId());
                if (k == null) {
                    if (cur.targets.size() >= 2) {
                        if (!Decl.MULTI) { require(!Wire6.artillery(cur.u), "v6 cannot represent three unit targets"); continue; }
                        cur.ws.add(new ArrayList<>());
                    }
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
            boolean guest = Guests.is(d.u);
            boolean spots = !guest && actions.stream().anyMatch(x ->
                  x instanceof megamek.common.actions.SpotAction && x.getEntityId() == d.u.getId());
            // A shot between two other sides is outside our projection.
            // The same activation can still have a public launch or hex
            // shot. Keep its actor, just as for an omitted vehicle target.
            boolean omit = d.among && !KitCapabilities.stability();
            if (omit && d.targets.isEmpty() && d.twist == 0 && !spots) continue;
            boolean skip = guest || missing.contains(d.u.getId());
            String extra = skip || omit ? "" : M1Actions.extras(g, d.u, d.twist, !d.targets.isEmpty());
            String modes = skip ? "" : Wire6.declared(g, d.u, d.among || MixedUnits.active(g) ? d.ws : null,
                  KitCapabilities.stability() && !extra.isEmpty());
            b.append(d.row()).append(extra).append(modes).append(d.outsideSpot);
            // Core p.70. A shot at a vehicle or squad is absent from DECL,
            // but our own firing Mek is still attacking if it spots later.
            if (MixedUnits.active(g) && !"0".equals(System.getenv("BOT_CORE_SPOT"))
                  && !actor.isEnemyOf(d.u) && d.targets.isEmpty() && actions.stream().anyMatch(x ->
                        x instanceof WeaponAttackAction w && w.getEntityId() == d.u.getId()
                        && w.getTargetType() == megamek.common.units.Targetable.TYPE_ENTITY
                        && !MixedUnits.roster(g.getEntity(w.getTargetId())))) {
                b.append("XACT1\t").append(d.u.getId()).append("\tFIRE\n");
            }
            // Only the public action list names opposing actors. Never infer a
            // pass from done flags or from the remaining number of turns.
            if (actor.isEnemyOf(d.u) && !BlindFire.privatePhase(g) && d.targets.isEmpty() && d.twist == 0
                  && !spots && extra.isEmpty() && modes.isEmpty()
                  && actions.stream().anyMatch(x -> x.getEntityId() == d.u.getId())) {
                b.append("XACT1\t").append(d.u.getId()).append('\n');
            }
        }
        return b.toString();
    }
    /** The side's units that may take this firing turn, in ascending order. */
    static List<Entity> firePool(Princess bot, Game g) {
        LeaguePhysical.forgetCharges(g, false);
        var turn = BlindFire.turn(g, bot.getLocalPlayer().getId());
        return bot.getEntitiesOwned().stream().filter(e -> MixedUnits.commanded(e) && turn != null && turn.isValid(e.getOwnerId(), e, g) && e.getOwnerId() == bot.getLocalPlayer().getId() && !bot.isRefusedThisPhase(e) && MixedTurns.available(g, e) && canFire(g, e))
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
            if (chosen[0] != null) noteTurn(g, chosen[0]);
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
        FireLog audit = new FireLog();
        Set<Integer> excluded = Set.of();
        try {
            require(actor.getOwnerId() == bot.getLocalPlayer().getId() && !actor.isHidden(), "wrong or hidden actor");
            var turn = g.getTurn();
            int index = g.getTurnIndex();
            var pool = firePool(bot, g);
            require(pool.contains(hint), "hint not in the pool");
            var ticket = BlindFire.ticket(g, hint, pool);
            String plain = fireSnapshot(g, hint, policy, Set.of(), pool);

            // A flight update can change the public position without changing the turn.
            // Ask only on two equal reads. The final check still uses the hint and the full pool.
            for (int refresh = 0; ; refresh++) {
                String before = fireSnapshot(g, actor, policy, excluded, pool);
                String fresh = Wire6.artilleryEnabled()
                      ? fireSnapshot(g, actor, policy, excluded, pool)
                      : WirePhase.check(g, actor, policy, excluded, pool, before);
                if (before.equals(fresh)) reply = LiveBot.ask(exe(), before + fresh, "--phase", WirePhase.current(g, actor));
                if (ticket != null) ticket.verify();
                require(BlindFire.current(g, hint, turn, index), "stale firing turn");
                String latest = fireSnapshot(g, hint, policy, Set.of(), pool);
                if (before.equals(fresh) && plain.equals(latest)) break;
                require(Wire6.artilleryEnabled() && refresh < 2 && g.getEntity(actor.getId()) == actor
                      && pool.equals(firePool(bot, g)), "stale firing slot");
                plain = latest;
            }

            var six = Wire6.answer(reply);
            String[] fields = six.fields();
            if (fields[0].equals("UNSUPPORTED")) throw new IllegalArgumentException(reply);
            require(fields.length >= 2, "short reply");
            int id = Integer.parseInt(fields[1]);
            actor = pool.stream().filter(e -> e.getId() == id).findFirst()
                  .orElseThrow(() -> new IllegalArgumentException("actor not in pool"));
            chosen[0] = actor;
            require(actor.getOwnerId() == bot.getLocalPlayer().getId() && !actor.isHidden(), "wrong or hidden actor");
            require(fields[1].equals(Integer.toString(actor.getId())), "wrong actor");

            if (fields.length == 3 && fields[0].equals("FIND")) {
                var find = M1Actions.find(g, actor, fields[2]);
                plan = new FirePlan.Checked(List.of(find), List.of(), 0);
            } else if (fields.length == 3 && fields[0].equals("SPOT1") && !"0".equals(System.getenv("BOT_CORE_SPOT"))) {
                Entity target = g.getEntity(Integer.parseInt(fields[2]));
                require(target != null && actor.isEnemyOf(target) && !actor.isShutDown()
                      && !actor.getCrew().isUnconscious() && actor.getDisplacementAttack() == null
                      && (!actor.isSpotting() || megamek.common.compute.Compute.sameSpotTarget(
                            actor, actor.getSpotTarget(g), target))
                      && megamek.common.LosEffects.calculateLOS(g, actor, target).canSee(),
                      "invalid standalone spot");
                plan = new FirePlan.Checked(List.of(new SpotAction(actor.getId(), target)),
                      List.of(), 0);
            } else if (fields.length == 2 && fields[0].equals("PASS")) {
                six.send(bot, actor);
                plan = new FirePlan.Checked(List.of(), List.of(), 0);
            } else {
                Volley volley = new Volley(g, actor, six, audit);
                volley.preview();

                // The preview has restored the client. Check the original seat and position
                // one last time before sending any equipment changes.
                if (ticket != null) ticket.verify();
                require(plain.equals(fireSnapshot(g, hint, policy, Set.of(), pool)), "state changed during validation");
                plan = volley.send(bot);
            }
        } catch (BlindFire.Stale stale) {
            chosen[0] = null;
            throw stale;
        } catch (Exception | LinkageError e) {
            if (e instanceof InterruptedException) Thread.currentThread().interrupt();
            reason = e.toString();
        }
        audit.write(bot, g, actor, policy, plan, reason, reply, excluded);
        return plan;
    }

    /** Even a refused order records how far validation got. */
    private static final class FireLog {
        int dropped, ultra, indirectShots, aimed, namedAmmo;
        final List<String> why = new ArrayList<>();
        final List<String> spotFaults = new ArrayList<>();
        final List<String> spots = new ArrayList<>();

        void write(Princess bot, Game g, Entity actor, String policy, FirePlan.Checked plan, String reason,
              String reply, Set<Integer> excluded) {
            String fireLog = "{\"version\":2,\"bot\":" + json(bot.getName()) + ",\"round\":" + g.getCurrentRound() + ",\"actor\":" + actor.getId()
                  + ",\"policy\":" + json(policy) + ",\"decision\":" + json(plan == null ? "fallback" : "accepted")
                  + ",\"reason\":" + json(reason) + ",\"reply\":" + json(reply) + ",\"dropped\":" + dropped
                  + ",\"excluded\":" + json(excluded.toString()) + ",\"ultra\":" + ultra + ",\"aimed\":" + aimed
                  + ",\"namedAmmo\":" + namedAmmo + ",\"indirect\":" + indirectShots + ",\"spots\":" + json(String.join(",", spots))
                  + ",\"spotFaults\":" + json(String.join(" | ", spotFaults))
                  + ",\"drops\":" + json(String.join(" | ", why))
                  + ",\"weaponHeat\":" + (plan == null ? "null" : plan.weaponHeat())
                  + ",\"tn\":" + (plan == null ? "null" : plan.targetNumbers()) + "}";
            BlindFire.after(g, () -> log(fireLog, "queen.live.firelog"));
        }
    }

    /** One FIRE reply. Preview builds the action list locally. Only send commits equipment changes. */
    private static final class Volley {
        private final Game g;
        private final Entity actor;
        private final Wire6.Answer six;
        private final FireLog audit;
        private final int actorId, twist;

        // Target and weapon pairs occupy fields 3 through targetEnd - 1.
        private final String[] fields;
        private final int targetEnd;
        private final List<String> hexes = new ArrayList<>();
        private final Map<Integer, AmmoMounted> bins;
        private final Set<Integer> single = new HashSet<>();
        private final Map<Integer, Integer> aims = new HashMap<>();
        private final Map<Integer, Entity> spotters = new HashMap<>();

        private final List<EntityAction> commands = new ArrayList<>();
        private final List<Integer> targetNumbers = new ArrayList<>();
        private final Set<Integer> mounts = new HashSet<>();
        private final Map<Integer, Integer> originalModes = new TreeMap<>();
        private final Map<Integer, Integer> newModes = new TreeMap<>();
        private final Map<Integer, AmmoMounted> originalAmmo = new TreeMap<>();
        private int heat;

        Volley(Game g, Entity actor, Wire6.Answer six, FireLog audit) {
            this.g = g;
            this.actor = actor;
            this.six = six;
            this.audit = audit;
            fields = six.fields();

            // Read backwards. Keep XHEX rows in wire order, reject a second BIN and
            // take the leftmost value for the other tags.
            int end = fields.length;
            String spotField = "", singleField = "", aimField = "", binField = null;
            tags: while (end >= 7) {
                String value = fields[end - 1];
                switch (fields[end - 2]) {
                    case "XHEX" -> hexes.addFirst(value);
                    case "SPOT" -> spotField = value;
                    case "SINGLE" -> singleField = value;
                    case "AIM" -> aimField = value;
                    case "BIN" -> {
                        require(binField == null, "duplicate BIN field");
                        binField = value;
                    }
                    default -> { break tags; }
                }
                end -= 2;
            }
            targetEnd = end;
            require(fields[0].equals("FIRE") && (end == 5 || end == 7 || (Decl.MULTI && (end == 9 || end == 11))),
                  "unsupported plan");
            bins = namedBins(actor, binField);
            if (!singleField.isEmpty()) {
                for (String weapon : singleField.split(",")) single.add(Integer.parseInt(weapon));
            }
            if (!aimField.isEmpty()) {
                for (String entry : aimField.split(",")) {
                    String[] pair = entry.split(":");
                    int location = Integer.parseInt(pair[1]);
                    require(pair.length == 2 && location >= 0 && location < LOC.length, "AIM field");
                    aims.put(Integer.parseInt(pair[0]), LOC[location]);
                }
            }
            if (!spotField.isEmpty()) readSpotters(spotField);
            actorId = actor.getId();
            twist = Integer.parseInt(fields[2]);
        }

        private void readSpotters(String spotField) {
            for (String pair : spotField.split(",")) {
                String[] st = pair.split("[@:]");
                require(st.length >= 2, "SPOT field");
                int spotterId = Integer.parseInt(st[0]), targetId = Integer.parseInt(st[1]);
                Entity spotter = g.getEntity(spotterId), target = g.getEntity(targetId);
                require(spotter != null && target != null && spotter.getOwnerId() == actor.getOwnerId()
                      && spotterId != actor.getId(), "invalid spotter");
                if (!canBeNamedSpotter(g, actor, spotter, target)) {
                    // Keep the reason even if the shot works directly.
                    audit.spotFaults.add(spotterId + "@" + targetId + " native " + (st.length > 2 ? "mod " + st[2] : "")
                          + " java: " + spotterWhy(g, spotter, target));
                    continue;
                }
                require(!spotters.containsKey(targetId) && !spotters.containsValue(spotter),
                      "conflicting indirect target or spotter");
                spotters.put(targetId, spotter);
            }
        }

        void preview() {
            int original = actor.getSecondaryFacing(), facing = Math.floorMod(actor.getFacing() + twist, 6);
            // Arms flipped with TAG stay so.
            boolean flipped = actor.getArmsFlipped(), reverse = twist == LeagueArmReversal.WIRE_VALUE && !flipped;
            require(!flipped || twist == LeagueArmReversal.WIRE_VALUE, "the arms are reversed");
            require(reverse || flipped || (BigMeks.validTwist(actor, twist) && (facing == original
                  || (actor.canChangeSecondaryFacing() && actor.isValidSecondaryFacing(facing)))), "invalid twist");
            require(!reverse || hexes.stream().allMatch(row -> Wire6.on() && row.split(":", -1).length >= 6),
                  "legacy reversed hex attack");

            // Changing a weapon link can also change which weapon a shared bin points back to.
            var feeds = new IdentityHashMap<AmmoMounted, Mounted<?>>();
            if (Wire6.on() && !bins.isEmpty()) {
                for (var bin : actor.getAmmo()) {
                    var prior = bin.getLinkedBy();
                    if (prior != null && prior.getLinked() == bin) feeds.put(bin, prior);
                }
            }
            try (var posture = reverse ? LeagueArmReversal.preview(actor, commands) : null) {
                six.aimTurret(actor);
                if (!reverse && !flipped && facing != original) {
                    actor.setSecondaryFacing(facing, false);
                    require(actor.getSecondaryFacing() == facing, "twist failed");
                    commands.add(new TorsoTwistAction(actorId, facing));
                }
                var targets = new ArrayList<Entity>();
                for (int k = 3; k < targetEnd; k += 2) {
                    if (!fields[k + 1].equals("-")) targets.add(g.getEntity(Integer.parseInt(fields[k])));
                }

                // Order the volley as primary launches, primary hex shots, unit shots,
                // other hex shots and secondary launches. Posture actions have no target number.
                heat = Math.addExact(heat, six.launches(g, actor, commands, targetNumbers, mounts, bins, originalAmmo, false));
                boolean hexLeads = six.arrowLeads() || Wire6.primaryHex(g, actor, hexes, targets);
                int beforeGuns = commands.size(), beforeNumbers = targetNumbers.size();
                for (int k = 3; k < targetEnd; k += 2) {
                    if (fields[k + 1].equals("-")) continue;
                    int targetId = Integer.parseInt(fields[k]);
                    Entity target = g.getEntity(targetId);
                    require(target != null && actor.isEnemyOf(target) && !target.isDoomed() && !target.isDestroyed()
                          && target.isDeployed() && target.getPosition() != null, "invalid target");
                    for (String weapon : fields[k + 1].split(",")) {
                        previewShot(Integer.parseInt(weapon), targetId, target, targets, hexLeads);
                    }
                }
                previewHexes(beforeGuns, beforeNumbers);
                heat = Math.addExact(heat, six.launches(g, actor, commands, targetNumbers, mounts, bins, originalAmmo, true));
            } finally {
                // The arm preview closes first. Restore weapon modes and both ends of
                // each ammo link before restoring turret and torso facings.
                for (var e : originalModes.entrySet()) actor.getEquipment(e.getKey()).setMode(e.getValue());
                for (var e : originalAmmo.entrySet()) {
                    var gun = (WeaponMounted) actor.getEquipment(e.getKey());
                    if (!Wire6.on()) {
                        if (e.getValue() != null) actor.loadWeapon(gun, e.getValue());
                    } else if (gun.getLinkedAmmo() != e.getValue()) {
                        // Restoring a link is not a new load. An empty or damaged old bin cannot be loaded.
                        gun.setLinked(null);
                        gun.setLinked(e.getValue());
                    }
                }
                // setLinked also changes the bin's reverse link, including for shared feeds.
                feeds.forEach((bin, prior) -> {
                    if (prior.getLinked() == bin && bin.getLinkedBy() != prior) prior.setLinked(bin);
                });
                six.restore(actor);
                if (!reverse && !flipped && facing != original) {
                    actor.setSecondaryFacing(original, false);
                    actor.setAlreadyTwisted(false);
                }
            }
            require(audit.dropped == 0, "selected FIRE has an unexecutable shot");
            require(mounts.containsAll(bins.keySet()), "BIN for undeclared weapon");
        }

        private void previewShot(int idx, int targetId, Entity target, List<Entity> targets, boolean hexLeads) {
            require(idx >= 0 && idx < actor.getEquipment().size() && mounts.add(idx), "duplicate or invalid equipment");
            var mount = actor.getEquipment(idx);
            require(mount instanceof WeaponMounted w && actor.getWeaponList().contains(w) && ready(w), "invalid weapon");
            var shot = new WeaponAttackAction(actorId, targetId, idx);
            nameBin(shot, bins.get(idx));
            if (bins.get(idx) != null && hasLoads(mount)) {
                originalAmmo.put(idx, ((WeaponMounted) mount).getLinkedAmmo());
                boolean loaded = actor.loadWeapon((WeaponMounted) mount, bins.get(idx));
                require(!Wire6.on() || loaded, "could not preview named BIN");
            }
            if (aims.containsKey(idx)) {
                // Core pp.70, 200. Use the immobile target rule first.
                shot.setAimingMode(target.isImmobile() ? AimingMode.IMMOBILE : AimingMode.TARGETING_COMPUTER);
                shot.setAimedLocation(aims.get(idx));
                audit.aimed++;
            }

            // Try direct fire first, then a named spotter or a pod (Core pp.62, 70).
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
                Entity spotter = spotters.get(targetId);
                var viaSpotter = spotter != null
                      ? previewIndirect(g, actor, target, spotter, shot, indirectMode)
                      : Wire6.cannon(mount) ? null : Wire6.preview(g, mount, shot, indirectMode);
                if (viaSpotter != null && (spotter == null
                      ? legal(viaSpotter.getValue()) <= 12 : namedShot(viaSpotter.getValue()))) {
                    require(mount.setMode(indirectMode) && mount.curMode().isIndirect(), "launcher mode");
                    hit = viaSpotter;
                    audit.why.add(idx + " " + mount.getName() + " at " + targetId + " indirect via "
                          + (spotter == null ? "pod" : spotter.getId()) + ": " + hit.getDesc());
                }
            }
            if (originalModes.containsKey(idx) && modeNumber(mount) != originalModes.get(idx)) {
                newModes.put(idx, modeNumber(mount));
            }
            int n = hit.getValue();
            if (legal(n) <= 12) {
                n = hexLeads ? Wire6.secondary(actor, target, n) : WirePhase.secondTarget(actor, target, targets, n);
            }
            if (legal(n) > 12 && !(mount.curMode().isIndirect()
                  && spotters.containsKey(targetId) && namedShot(n))) {
                newModes.remove(idx);
                audit.dropped++;
                audit.why.add(idx + " " + mount.getName() + " at " + targetId + ": " + hit.getDesc());
                return;
            }
            heat = Math.addExact(heat, mount.getCurrentHeat());
            targetNumbers.add(n);
            commands.add(shot);
        }

        private void previewHexes(int beforeGuns, int beforeNumbers) {
            int primaryCount = 0;
            var hexSpots = new LinkedHashMap<Integer, Targetable>();
            boolean unitShots = !targetNumbers.isEmpty();
            for (String value : Wire6.artillery(actor) ? Wire6.groupHexes(hexes) : hexes) {
                WeaponAttackAction shot;
                int n;
                boolean first = false;
                if (value.split(":", -1).length == 5) {
                    shot = M1Actions.hexShot(g, actor, value, twist, unitShots, mounts);
                    n = WirePhase.hexNumber(g, actor, shot, commands);
                    require(legal(n) <= 12, "XHEX cannot be executed: " + n);
                } else {
                    int eq = Integer.parseInt(value.substring(0, value.indexOf(':')));
                    require(eq >= 0 && eq < actor.getEquipment().size()
                          && actor.getEquipment(eq) instanceof WeaponMounted && !mounts.contains(eq), "XHEX weapon");
                    var gun = (WeaponMounted) actor.getEquipment(eq);
                    if (bins.get(eq) != null) {
                        originalAmmo.put(eq, gun.getLinkedAmmo());
                        require(actor.loadWeapon(gun, bins.get(eq)), "invalid hex bin");
                    }
                    six.setMode(gun, eq, originalModes, single.contains(eq));
                    var order = Wire6.hexShot(g, actor, value, twist, mounts, bins.get(eq), originalModes, unitShots, commands);
                    if (originalModes.containsKey(eq) && modeNumber(gun) != originalModes.get(eq)) {
                        newModes.put(eq, modeNumber(gun));
                    }
                    shot = order.action();
                    n = order.number();
                    first = order.primary();
                    if (order.spotter() != null) {
                        int sid = order.spotter().getId();
                        var target = shot.getTarget(g);
                        require(!spotters.containsValue(order.spotter()), "spotter also bound to a unit");
                        Wire6.bindHex(hexSpots, sid, target);
                    }
                }
                heat = Math.addExact(heat, actor.getEquipment(shot.getWeaponId()).getCurrentHeat());
                if (first) {
                    commands.add(beforeGuns + primaryCount, shot);
                    targetNumbers.add(beforeNumbers + primaryCount++, n);
                } else {
                    targetNumbers.add(n);
                    commands.add(shot);
                }
            }
            for (var entry : hexSpots.entrySet()) {
                commands.add(new SpotAction(entry.getKey(), entry.getValue()));
            }
        }

        FirePlan.Checked send(Princess bot) {
            require(!targetNumbers.isEmpty(), "no executable selected shot");
            six.send(bot, actor);
            // Launchers and guns that must change between direct and indirect fire.
            for (var e : newModes.entrySet()) {
                var mount = actor.getEquipment(e.getKey());
                mount.setMode(e.getValue());
                require(modeNumber(mount) == e.getValue(), "launcher mode not instant " + mount.getName());
                bot.sendModeChange(actor.getId(), e.getKey(), e.getValue());
            }
            for (var c : commands) {
                if (c instanceof WeaponAttackAction w && actor.getEquipment(w.getWeaponId()).curMode().isIndirect()) {
                    audit.indirectShots++;
                }
            }
            sendUltraRates(bot);
            addSpotters();
            // The server fires from the linked bin, so send each change as FireControl.loadAmmo does.
            for (var c : commands) {
                if (!(c instanceof WeaponAttackAction w)) continue;
                var bin = bins.get(w.getWeaponId());
                if (bin == null) continue;
                require(actor.loadWeapon((WeaponMounted) actor.getEquipment(w.getWeaponId()), bin),
                      "could not load named BIN");
                bot.sendAmmoChange(actorId, w.getWeaponId(), w.getAmmoId(), w.getAmmoCarrier(), bin.getSwitchedReason());
                audit.namedAmmo++;
            }
            return new FirePlan.Checked(List.copyOf(commands), List.copyOf(targetNumbers), heat);
        }

        private void sendUltraRates(Princess bot) {
            // Each Ultra AC fires at the planned rate (Core Rulebook p.182).
            for (var c : commands) {
                if (!(c instanceof WeaponAttackAction w)) continue;
                var mount = actor.getEquipment(w.getWeaponId());
                String want = single.contains(w.getWeaponId()) ? "Single" : "Ultra";
                int modeIndex = -1;
                boolean ultraAc = false;
                for (int k = 0; k < mount.getModesCount(); k++) {
                    if (mount.getMode(k).equals("Ultra")) ultraAc = true;
                    if (mount.getMode(k).equals(want)) modeIndex = k;
                }
                if (!ultraAc) continue;
                require(modeIndex >= 0, "no " + want + " mode on " + mount.getName());
                if (want.equals("Ultra")) audit.ultra++;
                if (mount.curMode().equals(want)) continue;
                int heatBefore = mount.getCurrentHeat();
                mount.setMode(modeIndex);
                require(mount.curMode().equals(want), want + " mode not instant " + mount.getName());
                bot.sendModeChange(actor.getId(), w.getWeaponId(), modeIndex);
                heat = Math.addExact(heat, mount.getCurrentHeat() - heatBefore);
            }
        }

        private void addSpotters() {
            // Name the spotter, so that the server uses the same unit.
            var indirectTargets = new TreeSet<Integer>();
            for (var c : commands) {
                if (c instanceof WeaponAttackAction w && actor.getEquipment(w.getWeaponId()).curMode().isIndirect()) {
                    if (w.getTargetType() == Targetable.TYPE_ENTITY) indirectTargets.add(w.getTargetId());
                }
            }
            for (int targetId : indirectTargets) {
                Entity spotter = spotters.get(targetId);
                if (spotter == null && Wire6.on()) continue; // already validated by Core without a spotter
                require(spotter != null, "indirect shot without a named spotter");
                commands.add(new SpotAction(spotter.getId(), g.getEntity(targetId)));
                audit.spots.add(spotter.getId() + "@" + targetId);
            }
        }
    }

    private static int offset(Entity u) { return BigMeks.twist(u, u.getSecondaryFacing()); }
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
            require(BigMeks.validTwist(u, twist), "inconsistent orientation");
            b.append("PHYSICAL\t").append(u.getId()).append('\t').append(twist).append('\t')
             .append(bit(u.getAlreadyTwisted())).append('\t').append(bit(Wire6.limbBarred(u, Mek.LOC_LEFT_ARM)))
             .append('\t').append(bit(Wire6.limbBarred(u, Mek.LOC_RIGHT_ARM)))
             // A unit that spots for indirect fire this turn adds +1 to its physical attacks (Core Rulebook p.70).
             .append('\t').append(bit(u.isSpotting()))
             // A unit with flipped arms may not punch or push.
             .append('\t').append(bit(u.getArmsFlipped())).append('\n');
        }
        return b.append("END\n").toString();
    }
    /** Whether MegaMek allows this target number. Automatic hits count. */
    static boolean namedShot(int n) {
        return legal(n) <= 12 || !"0".equals(System.getenv("BOT_CORE_SPOT"))
              && n > 12 && n < megamek.common.rolls.TargetRoll.AUTOMATIC_FAIL;
    }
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
