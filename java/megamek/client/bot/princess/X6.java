package megamek.client.bot.princess;

import java.util.ArrayList;
import java.util.List;
import java.util.StringJoiner;
import megamek.common.CriticalSlot;
import megamek.common.actions.ChargeAttackAction;
import megamek.common.HitData;
import megamek.common.enums.ChargeLevel;
import megamek.common.equipment.AmmoType;
import megamek.common.equipment.INarcPod;
import megamek.common.equipment.MiscMounted;
import megamek.common.equipment.MiscType;
import megamek.common.equipment.Mounted;
import megamek.common.equipment.WeaponMounted;
import megamek.common.equipment.WeaponType;
import megamek.common.equipment.enums.MiscTypeFlag;
import megamek.common.game.Game;
import megamek.common.units.Entity;
import megamek.common.units.Mek;
import megamek.common.units.Terrains;

/**
 * The equipment state of a Mek that main's rows do not carry: the row {@code X6 <id> 2 name=n,n ...}. Used by the wire
 * ({@link Wire6}), the menu probe (through the wire's snapshot) and the resolution probe.
 *
 * The names belong to this row, however the reader stores them. {@code w@<location>.<slot>.<name>} names a weapon by its first critical
 * slot, because Java does not know the simulator's numbers. What the design file fixes (kinds, sizes, links) is not sent; the
 * import must find it itself. Boosters are in BOOST and RUNONLY, loads in ROUNDS, TAG hits in TAGGED. The reader:
 * bots_src/rust/src/wire6.rs.
 */
public final class X6 {
    private X6() { }

    static final int[] LOC = { Mek.LOC_HEAD, Mek.LOC_CENTER_TORSO, Mek.LOC_LEFT_TORSO, Mek.LOC_RIGHT_TORSO, Mek.LOC_LEFT_ARM,
          Mek.LOC_RIGHT_ARM, Mek.LOC_LEFT_LEG, Mek.LOC_RIGHT_LEG };
    static final int STEALTH = 1, NULL = 2, VOID = 4, CHAMELEON = 8, BLUE_SHIELD = 16, POINT_DEFENCE = 32, ECM = 64, PROBE = 128;

    /** On in every kit. -Dqueen.x6=false for a comparison. */
    public static boolean on() { return !"false".equals(System.getProperty("queen.x6")); }

    public static boolean enabled(Game game, String property, int required) {
        if (!on() || !KitCapabilities.enabled(property)
              || !megamek.common.options.OptionsConstants.RULES_CORE.equals(game.getOptions().stringOption(
                    megamek.common.options.OptionsConstants.RULES_SYSTEM))) return false;
        try {
            return (KitCapabilities.equipment() & required) == required;
        } catch (NumberFormatException ex) {
            return false;
        }
    }

    public static boolean mines(Game game) {
        return enabled(game, "queen.mines", (1 << 24) | 32 | 8);
    }

    public static boolean c3(Game game) {
        // Permission to hide is not evidence of a hidden contact.
        return enabled(game, "queen.c3", 272) && !game.getOptions().booleanOption("double_blind")
              && game.getEntitiesVector().stream().noneMatch(Entity::isHidden);
    }

    static boolean localTurrets(Entity m) {
        return BigMeks.group("BOT_MEKS_C") && m.getMisc().stream()
              .anyMatch(t -> is(t, MiscType.F_SHOULDER_TURRET) || is(t, MiscType.F_HEAD_TURRET));
    }

    // Same-location test in ServerHelper.isTurretTurnRefused. Phase and
    // shutdown restrictions affect orders, not the persistent lock.
    static boolean turretLocked(Entity m, WeaponMounted gun) {
        return m.getMisc().stream().anyMatch(t -> t.getLocation() == gun.getLocation()
              && megamek.common.compute.TurretFacing.isMekTurretItem(t) && (t.isHit() || t.isInoperable()));
    }

    static boolean off(Mounted<?> m) {
        String now = m.curMode().getName();
        return now.equalsIgnoreCase("Off") || now.equals("Powered Down");
    }

    static boolean is(Mounted<?> m, MiscTypeFlag flag) { return m instanceof MiscMounted && ((MiscType) m.getType()).hasFlag(flag); }

    /** 1 an advanced point defence system, 2 an Inner Sphere laser AMS, 3 a Clan one. */
    static int pointDefence(WeaponMounted w) {
        String n = w.getType().getInternalName();
        return n.contains("APDS") ? 1 : n.contains("LaserAntiMissile") ? (n.startsWith("CL") ? 3 : 2) : 0;
    }

    /** First slot of a mount: simulator location and slot, or null for equipment without one. */
    public static int[] at(Entity m, Mounted<?> mount) { return place(m, mount); }
    static int[] place(Entity m, Mounted<?> mount) {
        for (int l = 0; l < LOC.length; l++) {
            for (int k = 0; k < m.getNumberOfCriticalSlots(LOC[l]); k++) {
                CriticalSlot s = m.getCritical(LOC[l], k);
                if (s != null && (s.getMount() == mount || s.getMount2() == mount)) return new int[] { l, k };
            }
        }
        return null;
    }

    private static int damaged(Entity m, java.util.function.Predicate<Mounted<?>> which) {
        int n = 0;
        for (int l : LOC) {
            for (int k = 0; k < m.getNumberOfCriticalSlots(l); k++) {
                CriticalSlot s = m.getCritical(l, k);
                if (s != null && s.getMount() != null && which.test(s.getMount()) && s.isDamaged()) n++;
            }
        }
        return n;
    }

    /** The simulator's number of a munition (its enum), -1 for one it does not know. */
    public static int number(AmmoType type) { return munition(type); }
    static final int CLUSTER = 5, EXTENDED_RANGE = 12, HIGH_EXPLOSIVE = 13;
    static int munition(AmmoType type) {
        var set = type.getMunitionType();
        if (type.getAmmoType() == AmmoType.AmmoTypeEnum.FLUID_GUN && set.contains(AmmoType.Munitions.M_COOLANT)) return 26;
        if (type.getAmmoType() == AmmoType.AmmoTypeEnum.MEK_MORTAR && BigMeks.group("BOT_MEKS_C")) {
            if (set.contains(AmmoType.Munitions.M_AIRBURST)) return 27;
            if (set.contains(AmmoType.Munitions.M_ANTI_PERSONNEL)) return 28;
            if (set.contains(AmmoType.Munitions.M_FLARE)) return 29;
            if (set.contains(AmmoType.Munitions.M_SEMIGUIDED)) return 30;
            if (set.contains(AmmoType.Munitions.M_SMOKE_WARHEAD)) return 31;
        }
        // Core p.193. Ordinary Narc uses M_NARC_EX. Only iNarc uses this flag for explosive pods.
        if (set.contains(AmmoType.Munitions.M_EXPLOSIVE)) return type.getAmmoType() == AmmoType.AmmoTypeEnum.INARC ? 15 : -1;
        if (KitCapabilities.enabled("queen.mines")) {
            if (set.contains(AmmoType.Munitions.M_THUNDER_AUGMENTED)) return 32;
            if (set.contains(AmmoType.Munitions.M_THUNDER_INFERNO)) return 33;
            if (set.contains(AmmoType.Munitions.M_THUNDER_ACTIVE)) return 34;
            if (set.contains(AmmoType.Munitions.M_THUNDER_VIBRABOMB)) return 35;
        }
        if (KitCapabilities.enabled("queen.mines") && type.getAmmoType() == AmmoType.AmmoTypeEnum.ARROW_IV
              && set.contains(AmmoType.Munitions.M_FASCAM)) return 25;
        AmmoType.Munitions[] known = { AmmoType.Munitions.M_ARMOR_PIERCING, AmmoType.Munitions.M_CASELESS, AmmoType.Munitions.M_FLAK,
              AmmoType.Munitions.M_PRECISION, AmmoType.Munitions.M_CLUSTER, AmmoType.Munitions.M_AX_HEAD, AmmoType.Munitions.M_INFERNO,
              AmmoType.Munitions.M_SEMIGUIDED, AmmoType.Munitions.M_THUNDER, null, null, AmmoType.Munitions.M_EXTENDED_RANGE,
              AmmoType.Munitions.M_HIGH_EXPLOSIVE, AmmoType.Munitions.M_HOMING, AmmoType.Munitions.M_NARC_EX, AmmoType.Munitions.M_HAYWIRE,
              AmmoType.Munitions.M_ECM, AmmoType.Munitions.M_NEMESIS, null, AmmoType.Munitions.M_ARTEMIS_CAPABLE,
              AmmoType.Munitions.M_ARTEMIS_V_CAPABLE, AmmoType.Munitions.M_NARC_CAPABLE, AmmoType.Munitions.M_INFERNO_IV,
              AmmoType.Munitions.M_SMOKE };
        for (int i = 0; i < known.length; i++) if (known[i] != null && set.contains(known[i])) return i + 1;
        return set.contains(AmmoType.Munitions.M_STANDARD) || set.contains(AmmoType.Munitions.M_TORPEDO) ? 0 : -1;
    }

    /** Pods by simulator location, homing 1, ECM 2, haywire 4, Nemesis 8 (a Narc pod is a homing pod). */
    private static int[] pods(Entity m, String narc, String improved) {
        int[] out = new int[LOC.length];
        try {
            for (String name : List.of(narc, improved)) {
                var field = Entity.class.getDeclaredField(name);
                field.setAccessible(true);
                for (Object pod : (List<?>) field.get(m)) {
                    int at = pod instanceof INarcPod p ? p.location() : ((megamek.common.equipment.NarcPod) pod).getLocation();
                    for (int l = 0; l < LOC.length; l++) if (LOC[l] == at) out[l] |= pod instanceof INarcPod p ? p.type() : 1;
                }
            }
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException("Narc pods are kept elsewhere in this build", e);
        }
        return out;
    }

    private static final class Row {
        final StringJoiner text = new StringJoiner("\t");
        void add(String name, int... v) {
            boolean any = false;
            var list = new StringJoiner(",");
            for (int x : v) { any |= x != 0; list.add(Integer.toString(x)); }
            if (any) text.add(name + "=" + list);
        }
        /** Also when 0: the member is not 0 after the import. */
        void always(String name, int v) { text.add(name + "=" + v); }
    }

    // Core pp.78,194,196. A null weapon is the server's legacy automatic choice.
    static int chargeWeapon(Entity mek, ChargeAttackAction charge) {
        String weapon = charge.getWeapon();
        if (weapon == null) return ChargeAttackAction.hasLance(mek) ? 1 : ChargeAttackAction.spikeClusters(mek) > 0 ? 2 : 0;
        return switch (weapon) {
            case "LANCE" -> 1;
            case "SPIKES" -> 2;
            case "NONE" -> 0;
            default -> throw new IllegalArgumentException("charge weapon " + weapon);
        };
    }

    // Mek.isShutDown() includes stalls. These two serialised flags have no
    // public accessors in the pinned build. Read them only for a stalled ICE.
    private static boolean driveFlag(Mek mek, Class<?> owner, String name) { return (Boolean) hidden(mek, owner, name); }

    private static Object hidden(Mek mek, Class<?> owner, String name) {
        try {
            var field = owner.getDeclaredField(name);
            field.setAccessible(true);
            return field.get(mek);
        } catch (ReflectiveOperationException e) {
            throw new IllegalStateException("Missing state " + name, e);
        }
    }

    /** The RISC laser pulse module of a weapon that still works, or null. */
    static MiscMounted pulseModule(Mounted<?> weapon) {
        if (!BigMeks.group("BOT_MEKS_D") || !(weapon instanceof WeaponMounted laser)) return null;
        var module = laser.getEnhancement(MiscType.F_RISC_LASER_PULSE_MODULE);
        return module == null || module.isInoperable() ? null : module;
    }

    /** All members of {@code m} that are not at their default; */
    public static String row(Game g, Entity m) {
        var r = new Row();
        boolean emp = BigMeks.group("BOT_MEKS_C");
        if (emp) {
            // Joined Nova networks need network ranges as well as the local
            // suite. Keep them on fallback until the network reader is ready.
            if (m.hasNovaCEWS() && g.getEntitiesVector().stream().anyMatch(e -> e.getId() != m.getId() && e.hasNovaCEWS()
                  && !e.isEnemyOf(m) && java.util.Objects.equals(e.getC3NetId(), m.getC3NetId()))) {
                r.add("nova_network", 1);
            }
            // The victim need not carry any of these weapons. A capability
            // marker on the shooter keeps older bridges from losing recharge.
            if (m.getWeaponList().stream().anyMatch(w -> w.getType().hasAnyFlag(WeaponType.F_TSEMP, WeaponType.F_TASER))) {
                r.add("emp_version", 1);
            }
            // A taser stops an IndustrialMek for four turns (TaserEffects). The row's first version ends at three.
            boolean longer = m.getTaserShutdownRounds() > 3 || m.getTaserInterferenceRounds() > 3;
            r.add(longer ? "emp2" : "emp1", m.getTsempEffect(), m.getTsempHitsThisTurn(), m.isFiredTsempThisTurn() ? 1 : 0,
                  m.getTaserShutdownRounds(), m.getTaserInterferenceRounds(), m.getTaserInterference(),
                  m.getTaserInterferenceHeat() ? 1 : 0);
        }
        if (m instanceof Mek mek) {
            r.add("big", BigMeks.state(m));
            if (BigMeks.enabled() && m.isTripodMek()) {
                // The normal PENDING row covers only the first eight locations.
                int cl = Mek.LOC_CENTER_LEG;
                int pending = 0;
                for (int k = 0; k < mek.getNumberOfCriticalSlots(cl); k++) {
                    var slot = mek.getCritical(cl, k);
                    if (slot != null && slot.isHit() && !slot.isDestroyed()) pending |= 1 << k;
                }
                r.add("cl_pending", mek.isLocationDoomed(cl) && !mek.isLocationBad(cl) ? 1 : 0, pending);
            }
            if (mek.isStalled()) {
                r.add("stalled", 1);
                r.add("stall_new", driveFlag(mek, Mek.class, "stalledThisTurn") ? 1 : 0);
                r.add("thermal_shutdown", driveFlag(mek, Entity.class, "shutDown") ? 1 : 0);
            }
            if (mek.isIndustrial()) {
                r.add("industrial_crit", mek.isCheckForCrit() ? 1 : 0);
                r.add("levels_fallen", mek.getLevelsFallen());
                r.add("water_entry", mek.isJustMovedIntoIndustrialKillingWater() ? 1 : 0);
                r.add("water_due", mek.shouldDieAtEndOfTurnBecauseOfWater() ? 1 : 0);
            }
            r.add("woke", m.getCrew().isWokenThisRound() ? 1 : 0);
            // Core pp. 90, 224. The slot remains operational after absorbing a hit.
            // Send the empty mask too, so the last expended layer stays gone.
            int[] remaining = new int[LOC.length];
            int damaged = 0;
            boolean plated = false;
            for (int l = 0; l < LOC.length; l++) {
                if (mek.isArmorDamagedThisTurn(LOC[l])) damaged |= 1 << l;
                for (int k = 0; k < mek.getNumberOfCriticalSlots(LOC[l]); k++) {
                    CriticalSlot slot = mek.getCritical(LOC[l], k);
                    if (slot == null) continue;
                    plated |= slot.isOriginalArmored();
                    if (slot.isArmored()) remaining[l] |= 1 << k;
                }
            }
            if (plated) {
                var masks = new StringJoiner(",");
                for (int mask : remaining) masks.add(Integer.toString(mask));
                r.text.add("slot_armored=" + masks);
            }
            // Core p.208. An explicit zero distinguishes a quiet turn from a missing observation.
            r.always("armor_hit_turn", damaged);
            // The game list is authoritative on a remote client. The entity can
            // also carry the action before it reaches the list.
            ChargeAttackAction charge = m.getDisplacementAttack() instanceof ChargeAttackAction a ? a : null;
            for (var action : java.util.Collections.list(g.getDisplacementAttacks())) {
                if (action instanceof ChargeAttackAction c && c.getEntityId() == m.getId()) charge = c;
            }
            if (charge != null) r.always("charge_weapon", chargeWeapon(m, charge));
        }
        // systems with a switch (E2, E9, E11)
        int fitted = 0, on = 0, pending = 0;
        boolean separateProbe = emp && m.getMisc().stream().anyMatch(t -> is(t, MiscType.F_NOVA))
              && m.getMisc().stream().anyMatch(t -> is(t, MiscType.F_BAP) && !is(t, MiscType.F_ECM));
        for (var misc : m.getMisc()) {
            int bit = is(misc, MiscType.F_STEALTH) ? STEALTH : is(misc, MiscType.F_NULL_SIG) ? NULL : is(misc, MiscType.F_VOID_SIG) ? VOID
                  : is(misc, MiscType.F_CHAMELEON_SHIELD) ? CHAMELEON : is(misc, MiscType.F_BLUE_SHIELD) ? BLUE_SHIELD : 0;
            if (is(misc, MiscType.F_ECM)) bit |= ECM;
            if (is(misc, MiscType.F_BAP) && !(separateProbe && is(misc, MiscType.F_NOVA))) bit |= PROBE;
            fitted |= bit;
            // a system that is lost has its bit cleared (E2, E11); one that starts off has "Off" for its first mode
            if (!misc.isInoperable() && !off(misc)) on |= bit;
            // Core p.180. Keep the current state for valuation. A pending
            // change still needs an answer even when the chosen value ties.
            if (!misc.isInoperable() && !misc.pendingMode().equals(Mounted.MODE_NONE)) pending |= bit;
            // Core p.207. Failure breaches the mount without hitting a slot.
            if ((bit & BLUE_SHIELD) != 0 && misc.isInoperable()) r.add("blue_lost", 1);
        }
        List<Integer> defence = new ArrayList<>();
        int[][] pd = new int[4][];
        int systems = 0;
        for (int l = 0; l < LOC.length; l++) {
            var seen = new java.util.HashSet<Mounted<?>>();
            for (int k = 0; k < m.getNumberOfCriticalSlots(LOC[l]); k++) {
                CriticalSlot s = m.getCritical(LOC[l], k);
                if (s == null || !(s.getMount() instanceof WeaponMounted w) || pointDefence(w) == 0 || !seen.add(w) || systems == 4) continue;
                // Core p.206, patch 0435. The second engagement exhausts the system.
                int uses = w.isUsedThisRound() ? 2 : w.isAMSused() ? 1 : 0;
                int pdPower = !w.isInoperable() && !off(w) ? 1 : 0;
                pd[systems++] = new int[] { pointDefence(w), l, w.isInoperable() ? 1 : 0, uses, pdPower };
                if (!w.isInoperable() && !w.pendingMode().equals(Mounted.MODE_NONE)) pending |= POINT_DEFENCE;
                fitted |= POINT_DEFENCE;
                if (!w.isInoperable() && !off(w)) on |= POINT_DEFENCE;
            }
        }
        if (fitted != 0) r.always("sys_on", on);
        r.add("sys_pending", pending);
        if (systems != 0) {
            int[] flat = new int[20];
            for (int i = 0; i < systems; i++) System.arraycopy(pd[i], 0, flat, 5 * i, 5);
            r.add("pd", flat);
        }
        r.add("blue_turns", m.getBlueShieldRounds());
        // heat sinks switched off (SINKS); coolant pod, radical heat sinks, wing, super-cooled myomer (E11)
        int sinks = 0, order6 = 0;
        for (var misc : m.getMisc()) {
            if ((is(misc, MiscType.F_HEAT_SINK) || is(misc, MiscType.F_DOUBLE_HEAT_SINK)) && !misc.isDestroyed() && !misc.isBreached()
                  && off(misc)) sinks++;
            if (is(misc, MiscType.F_RADICAL_HEATSINK)) {
                r.always("rhs", misc.isInoperable() || m.hasDamagedRHS() ? 2 : 1);
                if (misc.curMode().equals("On")) order6 |= 2;
                // Kept only for a unit with radical heat sinks (Core p.209): any weapon fired this turn, one without heat included.
                r.add("fired", m.getWeaponList().stream().anyMatch(Mounted::isUsedThisRound) ? 1 : 0);
            }
        }
        r.add("sinks_off", sinks);
        if (m instanceof Mek carrier && carrier.hasTracks() && carrier.getMovementMode().isTracked()) r.add("tracked", 1);
        r.add("external_cooling", Math.min(9, m.coolFromExternal));
        if (sinks > 0 && m instanceof Mek mek && (mek.hasLaserHeatSinks() || mek.hasCompactHeatSinks())) {
            int[] disabled = new int[LOC.length];
            for (int l = 0; l < LOC.length; l++) {
                for (int k = 0; k < m.getNumberOfCriticalSlots(LOC[l]); k++) {
                    CriticalSlot slot = m.getCritical(LOC[l], k);
                    if (slot != null && slot.getMount() instanceof MiscMounted sink
                          && (is(sink, MiscType.F_HEAT_SINK) || is(sink, MiscType.F_DOUBLE_HEAT_SINK))
                          && !sink.isDestroyed() && !sink.isBreached() && off(sink)) disabled[l] |= 1 << k;
                }
            }
            r.add("sink_slots_off", disabled);
        }
        r.add("rhs_uses", m.getConsecutiveRHSUses());
        if (BigMeks.group("BOT_MEKS_D") && m instanceof Mek mek) for (var misc : m.getMisc()) if (is(misc, MiscType.F_EMERGENCY_COOLANT_SYSTEM)) {
            // Works, turns of use that still count, used in the turn before, used in this End Phase, leaks. MegaMek starts it by itself.
            r.text.add("coolant1=" + (misc.isInoperable() || misc.isHit() ? 0 : 1) + "," + hidden(mek, Mek.class, "nCoolantSystemLevel")
                  + "," + (driveFlag(mek, Mek.class, "bCoolantWentUp") ? 1 : 0) + "," + (driveFlag(mek, Mek.class, "bUsedCoolantSystem") ? 1 : 0)
                  + "," + (mek.hasDamagedCoolantSystem() ? 1 : 0));
            if (mek.hasDamagedCoolantSystem() && !m.hasWorkingMisc(MiscType.F_RADICAL_HEATSINK) && m.getMisc().stream().noneMatch(x -> is(x, MiscType.F_RADICAL_HEATSINK)))
                r.add("fired", m.getWeaponList().stream().anyMatch(Mounted::isUsedThisRound) ? 1 : 0);
        }
        int fittedPods = 0, livePods = 0;
        for (var a : m.getAmmo()) {
            if (a.getType().getAmmoType() != AmmoType.AmmoTypeEnum.COOLANT_POD) continue;
            fittedPods++;
            if (!a.isInoperable() && a.getUsableShotsLeft() > 0) livePods++;
            if (a.curMode().equals("dump") && (order6 & 1) == 0) {
                int[] at = place(m, a);
                order6 |= 1 | (at == null ? 0 : (1 + at[0]) << 4);
            }
        }
        if (fittedPods != 0) r.always("cool_pods", livePods);
        r.add("heat_order", order6);
        r.add("wing_hits", damaged(m, x -> is(x, MiscType.F_PARTIAL_WING)));
        r.add("scm_hits", m.hasSCM() ? m.damagedSCMCritCount() : 0);
        // structure and armour kept in halves (E6-D, E11-B)
        int structure = 0, armour = 0;
        if (m instanceof Mek mek) {
            for (int l = 0; l < LOC.length; l++) {
                if (mek.hasReinforcedStructure(LOC[l]) && mek.getInternal(LOC[l]) > 0
                      && mek.getReinforcedStructureCapacity(LOC[l]) % 2 == 1) structure |= 1 << l;
                // Mek keeps separate rearHardenedArmorDamaged flags. Rust's
                // rear CT, LT and RT are faces 8, 9 and 10 respectively.
                if (mek.isHardenedArmorDamaged(new HitData(LOC[l]))) armour |= 1 << l;
                if (l >= 1 && l <= 3 && mek.isHardenedArmorDamaged(new HitData(LOC[l], true))) armour |= 1 << (l + 7);
            }
        }
        r.add("structure_half", structure);
        r.add("armor_half", armour);
        // Narc pods (E10)
        r.add("pods", pods(m, "narcPods", "iNarcPods"));
        r.add("pods_new", pods(m, "pendingNarcPods", "pendingINarcPods"));
        // shields (E7c), quad turret (QT), place in a building (U0)
        int[] da = new int[2], dc = new int[2];
        int raised = 0;
        boolean shield = false;
        for (var misc : m.getMisc()) {
            if (!is(misc, MiscType.F_SHIELD)) continue;
            int arm = misc.getLocation() == Mek.LOC_LEFT_ARM ? 0 : 1;
            shield = true;
            da[arm] = misc.getDamageAbsorption(m, misc.getLocation());
            dc[arm] = misc.getCurrentDamageCapacity(m, misc.getLocation());
            if (misc.curMode().getName().equals(MiscType.S_ACTIVE_SHIELD)) raised = arm + 1;
        }
        if (shield) { r.text.add("shield_da=" + da[0] + "," + da[1]); r.text.add("shield_dc=" + dc[0] + "," + dc[1]); }
        r.add("shield_raised", raised);
        var hex = m.getPosition() == null ? null : g.getBoard(m).getHex(m.getPosition());
        if (Wire6.structuresOn()) r.add("wind_psr", g.getPlanetaryConditions().getWindPilotPenalty(m));
        if (KitCapabilities.stability() && m instanceof Mek) {
            // This loss is separate from the piloting penalty. MegaMek applies it after heat.
            var sky = g.getPlanetaryConditions();
            int loss = Math.max(0, -sky.getMovementMods(m));
            if (loss > 0 && sky.getWind().isTornadoF1ToF3() && sky.getWeather().isClear()
                  && m.getCrew().getOptions().stringOption(megamek.common.options.OptionsConstants.MISC_ENV_SPECIALIST)
                        .equals(megamek.common.units.Crew.ENVIRONMENT_SPECIALIST_WIND)) loss--;
            if (loss != 0) r.add("wind_mp", loss);
        }
        if (hex != null && m.isDeployed() && Wire6.structuresOn()) {  // a unit still to walk on may have a place in name
            int up = m.getElevation();
            if (hex.containsTerrain(Terrains.BUILDING) && !hex.containsTerrain(Terrains.BRIDGE)) {
                r.add("stand", up >= hex.terrainLevel(Terrains.BLDG_ELEV) ? 2 : 1);
            } else if (Wire6.deck(hex)) {
                r.add("stand", up >= hex.terrainLevel(Terrains.BRIDGE_ELEV) ? 3 : 4);
            }
        }
        if (emp && m instanceof Mek) {
            int[] panels = new int[11];
            boolean fittedPanels = false;
            for (var plate : m.getMisc()) if (is(plate, MiscType.F_MODULAR_ARMOR)) {
                int[] at = place(m, plate);
                if (at == null) continue;
                int face = at[0];
                if (plate.isRearMounted() && face >= 1 && face <= 3) face += 7;
                fittedPanels = true;
                if (!plate.isDestroyed()) panels[face] += Math.max(0, plate.getBaseDamageCapacity() - plate.getDamageTaken());
            }
            if (fittedPanels) {
                var remaining = new StringJoiner(",");
                for (int value : panels) remaining.add(Integer.toString(value));
                r.text.add("modular1=" + remaining);
            }
        }
        boolean sentTurret = false;
        boolean local = localTurrets(m);
        // weapons
        for (WeaponMounted w : m.getWeaponList()) {
            int[] at = place(m, w);
            if (at == null || pointDefence(w) != 0 || w.getType().hasAnyFlag(WeaponType.F_B_POD, WeaponType.F_VGL)) continue;
            if ((w.getType().hasFlag(WeaponType.F_C3M) || w.getType().hasFlag(WeaponType.F_C3MBS))
                  && c3(g)) continue;
            String p = "w@" + at[0] + "." + at[1] + ".";
            r.add(p + "jammed", w.isJammed() ? 1 : 0);
            if (w.isOneShot() && w.getLinkedAmmo() != null)
                r.add(p + "round", Wire6.integralLoad(m, w, w.getLinkedAmmo()));
            r.add(p + "spent", w.getType().hasFlag(WeaponType.F_ONE_SHOT) && w.isFired() ? 1 : 0);
            if (emp && w.getType().hasFlag(WeaponType.F_TSEMP) && !w.getType().hasFlag(WeaponType.F_ONE_SHOT)) {
                r.add(p + "pulse", w.isTSEMPDowntime() ? 2 : w.isFired() ? 1 : 0);
            }
            r.add(p + "off", off(w) ? 1 : 0);
            int charge = w.getChargeState() == ChargeLevel.CHARGED ? 2 : w.getChargeState() == ChargeLevel.CHARGING ? 1 : 0;
            if (w.getLinkedBy() instanceof MiscMounted c && is(c, MiscType.F_PPC_CAPACITOR)) {
                charge = c.isInoperable() ? 0 : c.curMode().getName().equals("Charge") ? 2 : c.pendingMode().getName().equals("Charge") ? 1 : 0;
            }
            r.add(p + "charge", charge);
            // the Artemis system of a launcher is switched off (`Question::Guidance`, Core pp.180, 197)
            if (w.getLinkedBy() instanceof MiscMounted c && (is(c, MiscType.F_ARTEMIS) || is(c, MiscType.F_ARTEMIS_V))) r.add(p + "guide_off", off(c) ? 1 : 0);
            if (w.isMekTurretMounted() && local) {
                r.text.add(p + "turret1=" + Math.floorMod(w.getFacing(), 6) + "," + (turretLocked(m, w) ? 1 : 0));
            } else if (w.isMekTurretMounted() && !sentTurret) {
                r.add("turret_facing", Math.floorMod(w.getFacing(), 6));
                sentTurret = true;
            }
            // 0420 destroys the mount even when the slot roll scores no hits.
            if (w.isDestroyed() && m.getAmmo().stream().anyMatch(a ->
                  a.getType().getAmmoType() == w.getType().getAmmoType()
                  && a.getType().getRackSize() == w.getType().getRackSize()
                  && a.getType().getMunitionType().contains(AmmoType.Munitions.M_CASELESS))) {
                r.add(p + "feed_broken", 1);
            }
        }
        for (var misc : m.getMisc()) if (is(misc, MiscType.F_QUAD_TURRET) && (misc.isInoperable() || misc.isHit())) r.add("turret_locked", 1);
        // The unit declared with its move that it clears its jammed guns; it may still attack (Core p.183).
        r.add("unjam", m.isUnjammingRAC() ? 1 : 0);
        return "X6\t" + m.getId() + "\t2" + (r.text.length() == 0 ? "" : "\t" + r.text) + "\n";
    }
}
