package megamek.client.bot.princess;

import java.io.ByteArrayInputStream;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.util.Map;
import java.util.StringJoiner;
import java.util.WeakHashMap;
import java.util.concurrent.ConcurrentHashMap;

import megamek.common.equipment.AmmoMounted;
import megamek.common.equipment.AmmoType;
import megamek.common.equipment.Mounted;
import megamek.common.equipment.WeaponMounted;
import megamek.common.game.Game;
import megamek.common.loaders.MekFileParser;
import megamek.common.units.Entity;
import megamek.common.units.LandAirMek;
import megamek.common.units.Mek;
import megamek.common.units.QuadVee;
import megamek.common.weapons.artillery.ArtilleryWeapon;
import megamek.logging.MMLogger;

/**
 * Meks that the bot programs do not read: LAMs, QuadVees, designs that are not on their list and loads they do not know. Princess Fixed
 * plays the bots' own. To the programs a guest on its legs is a Mek like any other, with a unit file that stands for its own
 * (stand_in.rs); one of ours is a Mek that another player moves. In its other forms it is a contact, like an aircraft.
 */
final class Guests {
    private static final MMLogger LOGGER = MMLogger.create(Guests.class);

    private Guests() {}

    /** On with mixed forces. `false` is for replays of older games. */
    static boolean enabled() {
        return !"false".equals(System.getProperty("megamek.bots.guests"))
              && !"false".equals(System.getProperty("megamek.bots.mixedUnits")) && X6.on();
    }

    static boolean is(Entity unit) {
        return unit instanceof Mek && enabled() && (unit instanceof LandAirMek || unit instanceof QuadVee
              || !LobbyCompatibility.readable(unit) || twin(unit));
    }

    /** The designs of a game that share a name and an armour, which the programs cannot tell apart, and whether it has any guest. */
    private static final class Roster {
        final int units;
        final java.util.Set<String> shared;
        Boolean guests;
        Roster(int units, java.util.Set<String> shared) { this.units = units; this.shared = shared; }
    }
    private static final Map<Game, Roster> rosters = new WeakHashMap<>();
    private static Roster roster(Game game) {
        int units = game.getEntitiesVector().size() + game.getOutOfGameEntitiesVector().size();
        synchronized (rosters) {
            var known = game.getPhase().isLounge() ? null : rosters.get(game);
            if (known == null || known.units != units) {
                known = new Roster(units, LobbyCompatibility.sharedNames(game));
                rosters.put(game, known);
            }
            return known;
        }
    }
    private static boolean twin(Entity unit) {
        return unit.getGame() != null && roster(unit.getGame()).shared.contains(LobbyCompatibility.key(unit));
    }

    /** Whether the game has a guest on either side, on the map or not. It stays so to the end. */
    static boolean any(Game game) {
        if (!enabled()) return false;
        var known = roster(game);
        if (known.guests == null) known.guests = java.util.stream.Stream.concat(game.getEntitiesVector().stream(),
              game.getOutOfGameEntitiesVector().stream()).anyMatch(Guests::is);
        return known.guests;
    }

    /** On its legs. In AirMek, fighter and vehicle form its height, its movement or its hit table is not a Mek's. */
    private static boolean standing(Entity unit) {
        return !unit.isAirborne() && !unit.isAirborneVTOLorWIGE()
              && !(unit instanceof LandAirMek lam && lam.getConversionMode() != LandAirMek.CONV_MODE_MEK)
              && !(unit instanceof QuadVee vee && vee.getConversionMode() != QuadVee.CONV_MODE_MEK);
    }

    // The unit files, asked for once. A unit can stand in several Game objects (Precognition's, a copy), so its design is the key.
    // Empty: there is none, and the unit stays a contact.
    private static final Map<String, String> files = new ConcurrentHashMap<>();
    private static String key(Entity unit) {
        int loads = 0;
        for (var bin : unit.getAmmo()) loads = 31 * loads + bin.getType().getInternalName().hashCode();
        return unit.getId() + "\t" + LobbyCompatibility.key(unit) + "\t" + unit.getEquipment().size() + "\t" + loads;
    }

    /** Whether the programs are told of this unit as a Mek now. */
    static boolean described(Entity unit) {
        return standing(unit) && !files.getOrDefault(key(unit), "").isEmpty();
    }

    /** After a request was refused: the guests of this game are contacts from now on. False if they were already. */
    static boolean withdraw(Game game) {
        boolean any = false;
        for (var unit : game.getEntitiesVector()) {
            if (is(unit) && !files.getOrDefault(key(unit), "").isEmpty()) {
                files.put(key(unit), "");
                any = true;
            }
        }
        return any;
    }

    interface Program {
        String ask(String request) throws Exception;
    }

    /** Asks the bound bot's program for the unit files of guests that have none yet. */
    static void prepare(Game game) {
        prepare(game, request -> LiveBot.ask(LeagueSeat.executable(), request));
    }

    static void prepare(Game game, Program program) {
        if (!enabled() || !MixedUnits.active(game)) return;
        for (var unit : game.getEntitiesVector()) {
            if (!is(unit) || files.containsKey(key(unit))) continue;
            String file = "";
            try {
                String[] reply = program.ask("DESIGN\t" + text((Mek) unit) + guns(unit) + "\n").strip().split("\t", -1);
                if (reply.length == 2 && reply[0].equals("DESIGN")) {
                    file = reply[1];
                    if (copy((Mek) unit, file) == null) file = "";
                }
            } catch (Exception failure) {
                if (failure instanceof InterruptedException) Thread.currentThread().interrupt();
                LOGGER.warn(failure, "No unit file stands for {}", unit.getShortNameRaw());
            }
            if (file.isEmpty()) LOGGER.warn("{} is a contact to the bot programs", unit.getShortNameRaw());
            files.put(key(unit), file);
        }
    }

    /** MegaMek's own unit file of the design in one line, `^` for each break, each bin with standard rounds if its load is unknown. */
    private static String text(Mek unit) {
        String text = unit.getMtf();
        for (var bin : unit.getAmmo()) {
            var type = bin.getType();
            var plain = plain(unit, type);
            if (plain != type) text = text.replace("\n" + type.getInternalName(), "\n" + plain.getInternalName());
        }
        return text.replaceAll("[\\t\\r^]", " ").replace('\n', '^');
    }

    private static AmmoType plain(Entity unit, AmmoType type) {
        boolean known = LobbyCompatibility.supportedLoad(unit, type) && !LobbyCompatibility.mixedCaseless(unit, type);
        return known || type.getBaseAmmo() == null ? type : type.getBaseAmmo();
    }

    private static String guns(Entity unit) {
        var rows = new java.util.LinkedHashMap<String, String>();
        for (var gun : unit.getWeaponList()) {
            var type = gun.getType();
            // Core has no rule for a full-size piece on a unit. Direct fire as in Tactical Operations: out to 17 hexes.
            boolean piece = type instanceof ArtilleryWeapon;
            int damage = piece ? type.getRackSize() : MixedFire.designDamage(gun);
            int near = piece ? 6 : type.getShortRange(), mid = piece ? 12 : type.getMediumRange(), far = piece ? 17 : type.getLongRange();
            if (damage <= 0 || near < 0 || mid < near || far < mid || far == 0) continue;
            rows.put(type.getInternalName(), "\t" + type.getInternalName() + ":" + damage + ":" + near + ":" + mid + ":" + far + ":"
                  + Math.max(1, gun.getNumCriticalSlots()));
        }
        return String.join("", rows.values());
    }

    /** The GUEST row before the UNIT or GONE row of a guest. */
    static String row(Entity unit) {
        return is(unit) ? "GUEST\t" + unit.getId() + "\t" + files.get(key(unit)) + "\n" : "";
    }

    /** The SEAT row of a simultaneous firing turn, which needs none unless a Mek of the side is not the seat's own. */
    static String seat(Game game, Entity actor, java.util.List<Entity> pool) {
        // The ALLY row names those that are destroyed too.
        var units = new java.util.ArrayList<Entity>(game.getEntitiesVector());
        units.addAll(game.getOutOfGameEntitiesVector());
        return Sides.allies(game, actor, units).isEmpty() ? "" : Sides.seat(game, pool.stream().map(Entity::getId).toList());
    }

    /** What the rows of a unit are read from: a guest as the Mek of its stand-in file in the same state, every other unit itself. */
    static Entity view(Entity unit) {
        if (!is(unit)) return unit;
        var view = copy((Mek) unit, files.get(key(unit)));
        if (view == null) throw new IllegalArgumentException("no view of unit " + unit.getId());
        return view;
    }

    // What the rows say of a unit beside its armour, slots and mounts. A build without one of these goes without it.
    private static final String[] STATE = { "game", "id", "ownerId", "owner", "position", "boardId", "facing", "sec_facing", "twistedPhase", "done", "prone",
          "shutDown", "manualShutdown", "doomed", "destroyed", "armsFlipped", "unjammingRAC", "stuckInSwamp", "heldAgainOnStanding",
          "ignoringLowVisibility", "displacementAttack", "heat", "heatBuildup", "heatFromExternal", "heatFromMagma", "coolFromExternal",
          "heatBreakdown", "mpUsed", "moved", "delta_distance", "isJumpingNow", "spotting", "spotTargetId", "crew", "startingPos",
          "startingOffset", "deployRound", "deployed", "elevation", "climbing", "tsempHitsThisTurn", "tsempEffect", "firedTsempThisTurn",
          "taserShutdownRounds", "taserInterference", "taserInterferenceRounds", "taserInterferenceHeat", "blueShieldRounds",
          "nMASCLevel", "bMASCWentUp", "usedMASC", "failedMASC", "nSuperchargerLevel", "bSuperchargerWentUp", "usedSupercharger",
          "failedSupercharger", "hasDamagedRHS", "consecutiveRHSUses", "pendingINarcPods", "iNarcPods", "pendingNarcPods", "narcPods",
          "stalled", "stalledThisTurn", "checkForCrit", "levelsFallen", "justMovedIntoIndustrialKillingWater",
          "shouldDieAtEndOfTurnBecauseOfWater", "offBoardDistance", "conveyance", "nCoolantSystemLevel", "bCoolantWentUp",
          "bUsedCoolantSystem", "bDamagedCoolantSystem", "nCoolantSystemMOS" };
    private static final String[] ARRAYS = { "exposure", "locationBlownOff", "locationBlownOffThisPhase", "armorDamagedThisTurn",
          "hardenedArmorDamaged", "rearHardenedArmorDamaged", "frontArcFired", "rearArcFired" };
    private static final String[] MOUNT = { "usedThisRound", "destroyed", "hit", "missing", "useless", "breachedThisPhase" };
    private static final String[] SAME_MOUNT = { "jammed", "jammedThisPhase", "fired", "tsempDowntime", "autocannonHit", "AMSused", "facing",
          "chargeState", "mode", "pendingMode", "damageTaken" };
    private static final Map<String, java.util.Optional<Field>> fields = new ConcurrentHashMap<>();

    private static java.util.Optional<Field> field(Class<?> kind, String name) {
        return fields.computeIfAbsent(kind.getName() + "." + name, key -> {
            for (Class<?> at = kind; at != null; at = at.getSuperclass()) {
                try {
                    var field = at.getDeclaredField(name);
                    field.setAccessible(true);
                    return java.util.Optional.of(field);
                } catch (NoSuchFieldException above) {
                    continue;
                }
            }
            return java.util.Optional.empty();
        });
    }

    /** The names that this build of MegaMek does not have, for the check of a kit. */
    static String unknownState() {
        var names = new StringJoiner(", ");
        for (var list : new String[][] { STATE, ARRAYS }) for (String name : list) if (field(Mek.class, name).isEmpty()) names.add(name);
        for (var list : new String[][] { MOUNT, SAME_MOUNT }) for (String name : list) if (field(Mounted.class, name).isEmpty()) names.add(name);
        return names.toString();
    }

    private static void take(Object from, Object to, Class<?> kind, String... names) {
        try {
            for (String name : names) {
                var field = field(kind, name);
                if (field.isEmpty()) continue;
                Object value = field.get().get(from), old = field.get().get(to);
                if (!field.get().getType().isArray()) field.get().set(to, value);
                else if (value != null && old != null) System.arraycopy(value, 0, old, 0,
                      Math.min(java.lang.reflect.Array.getLength(value), java.lang.reflect.Array.getLength(old)));
            }
        } catch (IllegalAccessException impossible) {
            throw new IllegalStateException(impossible);
        }
    }

    private static Mek copy(Mek unit, String file) {
        Mek view;
        try {
            view = (Mek) new MekFileParser(new ByteArrayInputStream(file.replace('^', '\n').getBytes(StandardCharsets.UTF_8)), "guest.mtf").getEntity();
        } catch (Exception unreadable) {
            LOGGER.warn(unreadable, "The unit file that stands for {} cannot be read", unit.getShortNameRaw());
            return null;
        }
        if (view.getFailedEquipment().hasNext() || view.getTotalOArmor() != unit.getTotalOArmor()) {
            LOGGER.warn("The unit file that stands for {} is not the same Mek", unit.getShortNameRaw());
            return null;
        }
        take(unit, view, Mek.class, STATE);
        take(unit, view, Mek.class, ARRAYS);
        int limit = view.isTripodMek() ? 3 : view.entityIsQuad() ? 0 : 1;
        int twist = Math.floorMod(unit.getSecondaryFacing() - unit.getFacing() + 3, 6) - 3;
        if (Math.abs(twist) > limit) view.setSecondaryFacing(Math.floorMod(unit.getFacing() + Math.clamp(twist, -limit, limit), 6), false);
        for (int l = 0; l < Math.min(view.locations(), unit.locations()); l++) {
            view.setArmor(Math.min(unit.getArmor(l), view.getOArmor(l)), l);
            if (view.hasRearArmor(l)) view.setArmor(Math.min(unit.getArmor(l, true), view.getOArmor(l, true)), l, true);
            view.setInternal(Math.min(unit.getInternal(l), view.getOInternal(l)), l);
            for (int k = 0; k < Math.min(view.getNumberOfCriticalSlots(l), unit.getNumberOfCriticalSlots(l)); k++) {
                var from = unit.getCritical(l, k);
                var to = view.getCritical(l, k);
                if (from == null || to == null) continue;
                to.setHit(from.isHit());
                to.setDestroyed(from.isDestroyed());
                to.setMissing(from.isMissing());
                to.setBreached(from.isBreached());
                if (to.isArmored() && !from.isArmored()) to.setArmored(false);
                if (from.getMount() != null && to.getMount() != null) mount(from.getMount(), to.getMount());
                if (from.getMount2() != null && to.getMount2() != null) mount(from.getMount2(), to.getMount2());
            }
        }
        return view;
    }

    private static void mount(Mounted<?> from, Mounted<?> to) {
        take(from, to, Mounted.class, MOUNT);
        if (from instanceof AmmoMounted && to instanceof AmmoMounted) to.setShotsLeft(Math.min(from.getBaseShotsLeft(), to.getBaseShotsLeft()));
        if (from.getType() != to.getType()) return;
        take(from, to, Mounted.class, SAME_MOUNT);
        take(from, to, from.getClass(), "damageTaken");
    }

    /** The FOCUS row, or nothing if its target has since become a Mek or a contact. The programs then take the next one. */
    static String focus(Game game, Entity actor, String row) {
        if (row.isEmpty() || !MixedUnits.active(game)) return row;
        int id = Integer.parseInt(row.split("\t")[1]);
        boolean stands = id < 0 ? game.getEntitiesVector().stream().noneMatch(e -> e.isEnemyOf(actor) && MixedUnits.publicMek(game, e, actor)
              && MixedUnits.onMap(game, e, actor))
              : java.util.stream.Stream.concat(game.getEntitiesVector().stream(), game.getOutOfGameEntitiesVector().stream())
                    .anyMatch(e -> e.getId() == id && MixedUnits.roster(e));
        return stands ? row : "";
    }
}
