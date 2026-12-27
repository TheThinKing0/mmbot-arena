package megamek.client.bot.princess;

import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.StringJoiner;
import java.util.TreeMap;
import java.util.Vector;
import java.util.concurrent.FutureTask;
import java.util.concurrent.TimeUnit;
import java.util.function.Predicate;
import megamek.client.Client;
import megamek.common.CriticalSlot;
import megamek.common.Hex;
import megamek.common.HexTarget;
import megamek.common.actions.ClubAttackAction;
import megamek.common.actions.EntityAction;
import megamek.common.actions.FlipArmsAction;
import megamek.common.actions.KickAttackAction;
import megamek.common.actions.PunchAttackAction;
import megamek.common.actions.TorsoTwistAction;
import megamek.common.actions.WeaponAttackAction;
import megamek.common.board.Board;
import megamek.common.board.Coords;
import megamek.common.enums.GamePhase;
import megamek.common.enums.ChargeLevel;
import megamek.common.enums.MoveStepType;
import megamek.common.equipment.AmmoMounted;
import megamek.common.equipment.AmmoType;
import megamek.common.equipment.MiscMounted;
import megamek.common.equipment.MiscType;
import megamek.common.equipment.enums.MiscTypeFlag;
import megamek.common.equipment.Mounted;
import megamek.common.equipment.WeaponMounted;
import megamek.common.equipment.WeaponType;
import megamek.common.game.Game;
import megamek.common.moves.MovePath;
import megamek.common.units.BipedMek;
import megamek.common.units.Entity;
import megamek.common.units.Mek;
import megamek.common.units.QuadMek;
import megamek.common.units.Targetable;
import megamek.common.units.Terrains;

/**
 * What the wire carries beyond main's: switches, TAG, rates, charges, turrets, quads, shields and structures. Every entry point
 * asks {@link #on()} first; off, every request and order is main's own.
 * Methods of Core fixes that main does not have are called by reflection, so that this compiles on main's Core too.
 */
final class Wire6 {
    private Wire6() {}

    static boolean on() { return X6.on(); }

    private static void require(boolean ok, String reason) { if (!ok) throw new IllegalArgumentException(reason); }

    /** Cooling: the radical system adds to it only when it is ordered (`cooling6`). */
    static int cooling(Entity m) { return on() && m instanceof Mek mek ? mek.getHeatCapacity(true, false) : m.getHeatCapacity(); }

    static boolean mek(Entity m) { return m instanceof BipedMek || on() && m instanceof QuadMek; }

    // ---- Core fixes that main does not have ----
    private static Object call(Object on, Class<?> type, String name, Class<?>[] kinds, Object... values) {
        try {
            Method m = type.getMethod(name, kinds);
            return m.invoke(on, values);
        } catch (InvocationTargetException e) {
            throw new IllegalArgumentException(name + ": " + e.getCause(), e);
        } catch (ReflectiveOperationException e) {
            throw new IllegalArgumentException("this Core build has no " + type.getSimpleName() + "." + name, e);
        }
    }

    // ---- state: rows after the units ----

    /** Rows after the units; {@code alive} has those with a UNIT row. */
    static void state(StringBuilder b, Game g, Entity actor, List<Entity> alive) {
        if (!on()) return;
        b.append("WIRE6\t2\n");
        structures(b, g, g.getBoard(actor));
        ground(b, g.getBoard(actor));
        for (Entity m : alive) b.append(X6.row(g, m));
        sides(b, g, alive);
        // POSE id twist flipped: a posture taken with TAG, which holds in the Ranged Attack Phase (Core p.53).
        if (g.getPhase().isFiring()) for (Entity m : alive) {
            int twist = Math.floorMod(m.getSecondaryFacing() - m.getFacing() + 3, 6) - 3;
            if (twist != 0 || m.getArmsFlipped())
                b.append("POSE\t").append(m.getId()).append('\t').append(twist).append('\t').append(m.getArmsFlipped() ? 1 : 0).append('\n');
        }
    }

    /** Core pp.102–103. Total so far, including completed movement. External heat and magma have their own fields. */
    static int gained(Entity m) { return on() ? Math.max(0, m.heatBuildup) : 0; }

    // HeatResolver records the movement contribution at the end of Movement.
    // Preserve that value even if a later shot destroys a partial wing (p.204).
    // A different locale or an old server may leave only the total usable.
    static String movementPart(Entity m) {
        var buildup = m.getHeatBreakdown().buildup();
        int heat = 0;
        for (String key : List.of("movementStanding", "movementWalking", "movementRunning",
              "movementJumping", "damagedRadicalHeatSink")) {
            var part = buildup.get(megamek.common.Messages.getString("HeatBreakdown." + key));
            if (part != null) heat += part.totalHeat();
        }
        return heat > 0 && heat <= gained(m) ? "\t" + heat : "";
    }

    /** SIDE from to hexes: the sides chosen this turn for lines along hex borders (v6 0156), readable by every client. */
    @SuppressWarnings("unchecked")
    private static void sides(StringBuilder b, Game g, List<Entity> alive) {
        Method line;
        try {
            line = Game.class.getMethod("getSightLine", int.class, int.class);
        } catch (NoSuchMethodException e) {
            return;
        }
        for (Entity from : alive) for (Entity to : alive) if (from.getId() < to.getId()) {
            List<Coords> hexes;
            try {
                hexes = (List<Coords>) line.invoke(g, from.getId(), to.getId());
            } catch (ReflectiveOperationException e) {
                throw new IllegalArgumentException("sight line", e);
            }
            if (hexes != null && !hexes.isEmpty())
                b.append("SIDE\t").append(from.getId()).append('\t').append(to.getId()).append('\t').append(hexes(hexes)).append('\n');
        }
    }

    private static int level(Hex h, int type) { return h.containsTerrain(type) ? h.terrainLevel(type) : 0; }

    /** The bridges of each game as this client first saw them: {@code IBuilding} forgets a fallen hex. */
    private static final Map<Game, List<List<Coords>>> bridgesOf = Collections.synchronizedMap(new java.util.WeakHashMap<>());

    private static List<List<Coords>> bridges(Board board) {
        var out = new ArrayList<List<Coords>>();
        var seen = new java.util.HashSet<Coords>();
        for (int y = 0; y < board.getHeight(); y++) for (int x = 0; x < board.getWidth(); x++) {
            var c = new Coords(x, y);
            if (!board.getHex(c).containsTerrain(Terrains.BRIDGE) || seen.contains(c)) continue;
            var span = board.getBuildingAt(c);
            require(span != null, "bridge without a structure at " + c);
            var hexes = new ArrayList<Coords>(span.getCoordsList());
            hexes.sort(Comparator.comparingInt(Coords::getY).thenComparingInt(Coords::getX));
            seen.addAll(hexes);
            out.add(hexes);
        }
        return out;
    }

    /** BLD 1 "x y class kind levels deck span doomed heat"; SPAN 1 id hexes destroyed (`bldwire6.rs`). A client does not know
     *  the heat a hex has taken this phase, nor which structures fall at its end: both are sent as 0. */
    private static void structures(StringBuilder b, Game g, Board board) {
        var bridges = bridgesOf.computeIfAbsent(g, k -> bridges(board));
        for (int y = 0; y < board.getHeight(); y++) for (int x = 0; x < board.getWidth(); x++) {
            var c = new Coords(x, y);
            Hex h = board.getHex(c);
            if (h.containsTerrain(Terrains.BRIDGE)) {
                int span = -1, type = level(h, Terrains.BRIDGE);
                for (int i = 0; i < bridges.size(); i++) if (bridges.get(i).contains(c)) span = i;
                require(span >= 0 && type <= 4, "bridge at " + c);
                b.append("BLD\t1\t").append(x).append(' ').append(y).append(' ').append(type <= 0 ? 3 : type + 1)
                 .append(" 2 0 ").append(level(h, Terrains.BRIDGE_ELEV)).append(' ').append(span).append(" 0 0\n");
            } else if (h.containsTerrain(Terrains.BUILDING)) {
                int type = level(h, Terrains.BUILDING), marker = CORE_CLASS < 0 ? 0 : level(h, CORE_CLASS);
                boolean wall = type == 5;
                require(wall || type >= 1 && type <= 4 && marker <= 2, "building type " + type + " at " + c);
                // Rulings C12 and C13, as `bldload6.rs` reads a board file.
                int factor = level(h, Terrains.BLDG_CF);
                int named = wall ? factor <= 15 ? 2 : factor <= 40 ? 3 : factor <= 90 ? 4 : 5
                      : marker == 1 ? 1 : marker == 2 ? 6 : type + 1;
                b.append("BLD\t1\t").append(x).append(' ').append(y).append(' ').append(named).append(wall ? " 1 " : " 0 ")
                 .append(level(h, Terrains.BLDG_ELEV)).append(" 0 0 0 0\n");
            }
        }
        for (int i = 0; i < bridges.size(); i++) {
            var gone = bridges.get(i).stream().filter(c -> !board.getHex(c).containsTerrain(Terrains.BRIDGE)).toList();
            b.append("SPAN\t1\t").append(i).append('\t').append(hexes(bridges.get(i))).append('\t').append(hexes(gone)).append('\n');
        }
    }

    /** PAVED x y exits: the sides by which a paved road leaves, 63 for pavement; a dirt road has no row. JUNGLE x y: heavy jungle, which the
     *  HEX row sends as heavy woods. The other grounds have main's rows. */
    private static void ground(StringBuilder b, Board board) {
        for (int y = 0; y < board.getHeight(); y++) for (int x = 0; x < board.getWidth(); x++) {
            Hex h = board.getHex(new Coords(x, y));
            int exits = h.containsTerrain(Terrains.PAVEMENT) ? 63
                  : h.containsTerrain(Terrains.ROAD) && h.hasPavedRoad() ? h.getTerrain(Terrains.ROAD).getExits() & 63 : 0;
            if (exits != 0) b.append("PAVED\t").append(x).append('\t').append(y).append('\t').append(exits).append('\n');
            if (level(h, Terrains.JUNGLE) == 2 && level(h, Terrains.WOODS) < 2) b.append("JUNGLE\t").append(x).append('\t').append(y).append('\n');
        }
    }

    /** Terrain BLDG_CORE_CLASS of v6 0120 (1 civilian, 2 Castle Brian), -1 on a build without it. */
    private static final int CORE_CLASS = coreClass();
    private static int coreClass() {
        try {
            return Terrains.class.getField("BLDG_CORE_CLASS").getInt(null);
        } catch (ReflectiveOperationException e) {
            return -1;
        }
    }

    // ---- declarations of the phase so far (row DECL6, beside DECL) ----

    private static String at(Entity m, Mounted<?> mount) {
        int[] p = X6.place(m, mount);
        require(p != null, "no slot for " + mount.getName());
        return p[0] + ":" + p[1];
    }

    private static int shots(Mounted<?> w) {
        String mode = w.curMode().getName();
        return mode.matches("[2-6]-shot") ? mode.charAt(0) - '0' : 0;
    }

    /** `DeclarationX6::level`: 1 = 8 points, 2 = 12, 3 = 16; 0 = no Bombast laser. */
    private static int level(Mounted<?> w) {
        return switch (w.curMode().getName()) { case "Damage 8" -> 1; case "Damage 12" -> 2; case "Damage 16" -> 3; default -> 0; };
    }

    /** DECL6 id key=...: k rates of rotary guns, l levels, e charges, q turret of unit {@code m}'s declared volley, weapons as loc:slot.
     *  Loads are in main's LOAD row, single shots in DECL, shots at hexes in XHEX. Empty if nothing. */
    static String declared(Game g, Entity m, List<List<String>> retained) {
        if (!on()) return "";
        var parts = new LinkedHashMap<String, StringJoiner>();
        for (var action : Collections.list(g.getActions())) {
            if (action.getEntityId() != m.getId() || !(action instanceof WeaponAttackAction a)) continue;
            var w = m.getEquipment(a.getWeaponId());
            int rate = shots(w), damage = level(w);
            if (rate == 0 && damage == 0) continue;
            if (retained != null && a.getTargetType() != Targetable.TYPE_ENTITY) continue;
            String me = at(m, w);
            if (retained != null && retained.stream().noneMatch(group -> group.contains(me))) continue;
            if (rate != 0) add(parts, "k", me + ":" + rate);
            if (damage != 0) add(parts, "l", me + ":" + damage);
        }
        for (var w : m.getWeaponList()) if (charging(w)) add(parts, "e", at(m, w));
        int turret = turret(m);
        if (turret != 0) add(parts, "q", Integer.toString(turret));
        if (parts.isEmpty()) return "";
        var row = new StringBuilder("DECL6\t").append(m.getId());
        parts.forEach((k, v) -> row.append('\t').append(k).append('=').append(v));
        return row.append('\n').toString();
    }

    private static void add(Map<String, StringJoiner> parts, String key, String value) {
        parts.computeIfAbsent(key, k -> new StringJoiner(",")).add(value);
    }

    /** The load of a bin for main's ROUNDS and LOAD rows. {@code known} is main's own code: LB-X 0 and 1, ATM 0 to 2, MML 0 and 1, others -1.
     *  Every other round is 128 + its number in {@link X6#munition} + 32 x (1 LRM, 2 SRM of a multi-missile launcher, 3 torpedo).
     *  128 explicitly names standard rounds, even among several kinds in the same Mek. */
    static int load(AmmoType type, int known) {
        if (!on() || type.getAmmoType() == AmmoType.AmmoTypeEnum.COOLANT_POD) return known;
        int kind = X6.munition(type), mode = binMode(type);
        require(kind >= 0, "a munition the programs do not know: " + type.getName());
        boolean mains = switch (type.getAmmoType()) {
            case AC_LBX -> kind == 0 || kind == X6.CLUSTER;
            case ATM -> kind == 0 || kind == X6.EXTENDED_RANGE || kind == X6.HIGH_EXPLOSIVE;
            // Core p.186. Even a standard MML bin can change form and capacity in the lobby.
            // Use the v6 reader before UNIT validates remaining rounds.
            default -> false;
        };
        return mains ? known : 128 + kind + 32 * mode;
    }

    /** Core pp.56,72,190. Only the firing side sees the actual slot. One-shots have no external bin. */
    static boolean privateBin(Entity observer, Entity shooter, WeaponAttackAction shot) {
        if (shooter == null || shooter.isEnemyOf(observer) || shot.getAmmoId() < 0) return false;
        if (!on()) return true;
        var gun = shooter.getEquipment(shot.getWeaponId());
        var bin = shooter.getAmmo(shot.getAmmoId());
        return !(gun instanceof WeaponMounted) || bin == null || separateBin(shooter, gun, bin);  // WirePhase reports a missing mount
    }

    /** The same public load for shots at a Mek and at a hex. Never send the linked bin coordinate. */
    static int publicLoad(Entity mek, WeaponAttackAction shot, WeaponMounted gun) {
        var bin = shot.getAmmoId() < 0 ? null : mek.getAmmo(shot.getAmmoId());
        // A named external bin must be real. Only the integral round has no slot.
        if (on() && shot.getAmmoId() >= 0) require(bin != null, "missing ammunition mount");
        if (bin == null) bin = gun.getLinkedAmmo();
        if (!on()) return bin == null ? 0 : BotWire.load(bin.getType());
        if (bin == null || gun.getType().hasFlag(WeaponType.F_B_POD)) return -1;
        if (gun.isOneShot()) return integralLoad(mek, gun, bin);
        separateBin(mek, gun, bin);
        return BotWire.load(bin.getType());
    }

    // Core pp.37,72,182. The sheet and the announced shot name the same
    // integral round on the weapon. There is no private ammunition slot.
    static int integralLoad(Entity mek, WeaponMounted gun, AmmoMounted bin) {
        require(gun.isOneShot() && !separateBin(mek, gun, bin), "wrong integral round");
        return integralLoad(bin.getType());
    }

    static int integralLoad(AmmoType type) {
        int kind = X6.munition(type);
        require(kind >= 0, "unknown integral round");
        return 128 + kind + 32 * binMode(type);
    }

    static String hexLoad(Entity mek, WeaponAttackAction shot) {
        if (!(mek.getEquipment(shot.getWeaponId()) instanceof WeaponMounted gun) || !BotWire.hasLoads(gun)) return "";
        int load = publicLoad(mek, shot, gun);
        return load < 0 ? "" : "LOAD\t" + mek.getId() + '\t' + at(mek, gun) + ":" + load + '\n';
    }

    /** Core pp.78,194,196. Both seats see the weapon attached to this accepted charge. */
    static String chargeOrder(Entity mek, EntityAction action, String row) {
        if (!on() || !(action instanceof megamek.common.actions.ChargeAttackAction charge)) return row;
        return row.substring(0, row.length() - 1) + '\t' + X6.chargeWeapon(mek, charge) + '\n';
    }

    /** With the property on every weapon that uses ammunition names its load, not only main's three kinds. */
    static boolean fed(Mounted<?> gun) {
        return on() && gun instanceof WeaponMounted w && w.getType().getAmmoType() != AmmoType.AmmoTypeEnum.NA;
    }

    // Core pp.72,186. LOAD and OWNBIN must agree. Entity.addOneShotAmmo
    // creates an actual equipment ID, but never a separate critical slot.
    static boolean separateBin(Entity unit, Mounted<?> gun, AmmoMounted bin) {
        if (gun instanceof WeaponMounted weapon && weapon.isOneShot()) {
            require(weapon.getLinkedAmmo() == bin && bin.isOneShotAmmo() && bin.getLocation() == Entity.LOC_NONE,
                  "wrong integral round");
            return false;
        }
        require(!bin.isOneShotAmmo() && BotWire.loc(bin.getLocation()) >= 0 && BotWire.slot(unit, bin) >= 0,
              "missing ammunition slot");
        return true;
    }

    private static int binMode(AmmoType type) {
        // Core pp.127,187. Stock SRT, LRT and NLRT bins normally have M_STANDARD.
        if (type.getAmmoType().isTorpedo() || type.getMunitionType().contains(AmmoType.Munitions.M_TORPEDO)) return 3;
        if (type.getAmmoType() != AmmoType.AmmoTypeEnum.MML) return 0;
        return type.hasFlag(AmmoType.F_MML_LRM) ? 1 : 2;
    }

    // Core pp.62,70,188. The selected bin is linked by BotWire. Let Core judge
    // the indirect shot without installing a spotter or changing any bindings.
    static megamek.common.ToHitData preview(Game game, Mounted<?> mount, WeaponAttackAction shot, int mode) {
        if (!on() || !mount.pendingMode().equals(Mounted.MODE_NONE) || !mount.canInstantSwitch(mode)) return null;
        int before = index(mount);
        if (before < 0) return null;
        try {
            if (!mount.setMode(mode) || !mount.curMode().isIndirect()) return null;
            return shot.toHit(game);
        } finally {
            mount.setMode(before);
        }
    }

    // ---- shots at a hex: main's XHEX with one more field, the kind: 0 any weapon at the hex itself, 1 a building ----

    static boolean atHex(EntityAction action) {
        return on() && action instanceof WeaponAttackAction a && a.getTargetType() != Targetable.TYPE_ENTITY;
    }

    /** XHEX id loc:slot x y secondary twist kind, for a declared shot. */
    static String hexRow(Game g, Entity m, EntityAction action, int twist) {
        var a = (WeaponAttackAction) action;
        var target = a.getTarget(g);
        require(target != null && target.getPosition() != null, "a shot at no hex");
        int kind = a.getTargetType() == Targetable.TYPE_BUILDING || a.getTargetType() == Targetable.TYPE_BLDG_IGNITE ? 1 : 0;
        var second = megamek.common.compute.Compute.getSecondaryTargetMod(g, m, target);
        return "XHEX\t" + m.getId() + '\t' + at(m, m.getEquipment(a.getWeaponId())) + '\t' + target.getPosition().getX() + '\t'
              + target.getPosition().getY() + '\t' + (second != null && second.getValue() > 0 ? 1 : 0) + '\t' + twist + '\t' + kind + '\n' + hexLoad(m, a);
    }

    /** The order eq:x:y:secondary:twist:kind. The weapon has its load and rate already. */
    static WeaponAttackAction hexShot(Game g, Entity actor, String value, int twist, boolean unitShots, java.util.Set<Integer> used, AmmoMounted bin) {
        String[] v = value.split(":", -1);
        require(on() && v.length == 6 && Integer.parseInt(v[4]) == twist && v[3].equals(unitShots ? "1" : "0")
              && v[5].equals("0"), "XHEX fields (no buildings in the equipment release)");
        int eq = Integer.parseInt(v[0]);
        var c = new Coords(Integer.parseInt(v[1]), Integer.parseInt(v[2]));
        var board = g.getBoard(actor);
        require(board.contains(c) && !c.equals(actor.getPosition()) && actor.getEquipment(eq) instanceof WeaponMounted w && BotWire.ready(w)
              && used.add(eq), "XHEX " + value);
        // An igniter attacks the hex to light it; MegaMek takes any other weapon only as clearing it.
        String why = "";
        for (int type : new int[] { Targetable.TYPE_HEX_IGNITE, Targetable.TYPE_HEX_CLEAR }) {
            Targetable target = new HexTarget(c, actor.getBoardId(), type);
            var shot = new WeaponAttackAction(actor.getId(), type, target.getId(), eq);
            BotWire.nameBin(shot, bin);
            var hit = shot.toHit(g);
            if (hit.getValue() <= 12 && hit.getValue() != megamek.common.rolls.TargetRoll.CHECK_FALSE) return shot;
            why = hit.getDesc();
        }
        throw new IllegalArgumentException("XHEX cannot be executed: " + value + ": " + why);
    }

    private static MiscMounted capacitor(WeaponMounted w) {
        return w.getLinkedBy() instanceof MiscMounted c && c.getType().hasFlag(MiscType.F_PPC_CAPACITOR) ? c : null;
    }

    private static boolean charging(WeaponMounted w) {
        var c = capacitor(w);
        return c != null ? c.pendingMode().getName().equals("Charge")
              : w.getChargeState() == megamek.common.enums.ChargeLevel.CHARGING;
    }

    private static int turret(Entity m) {
        for (var w : m.getWeaponList()) if (w.isMekTurretMounted()) return Math.floorMod(w.getFacing(), 6);
        return 0;
    }

    // ---- the program's answers: a last field "V6 key=value;..." of a FIRE, PASS, MOVE or PHYS reply ----

    static final class Answer {
        private final String[] fields;
        private final Map<String, String> six = new LinkedHashMap<>();
        private final Map<Integer, Integer> facings = new HashMap<>();

        Answer(String reply) {
            var f = reply.split("\t", -1);
            if (f.length > 1 && f[f.length - 1].startsWith("V6 ")) {
                require(on(), "V6 field with queen.x6 off");
                for (String part : f[f.length - 1].substring(3).split(";")) {
                    int k = part.indexOf('=');
                    require(k > 0 && six.put(part.substring(0, k), part.substring(k + 1)) == null, "V6 field " + part);
                }
                f = java.util.Arrays.copyOf(f, f.length - 1);
            }
            fields = f;
        }

        String[] fields() { return fields; }

        private void only(String known) {
            for (String k : six.keySet()) require(known.contains(k), "V6 key " + k + " does not belong here");
        }

        private int number(String key) { return Integer.parseInt(six.getOrDefault(key, "0")); }

        private Map<Integer, Integer> perWeapon(String key) {
            var out = new TreeMap<Integer, Integer>();
            if (six.containsKey(key)) for (String v : six.get(key).split(",")) {
                String[] p = v.split(":");
                require(p.length == 2 && out.put(Integer.parseInt(p[0]), Integer.parseInt(p[1])) == null, "V6 " + key);
            }
            return out;
        }

        // -- shots: k rate 2 to 6 of a rotary gun, l level, e charge (equipment numbers), q turret facing. Rate 1 is main's SINGLE. --

        /** Turns the turret on this client; {@link #restore} puts it back. */
        void aimTurret(Entity actor) {
            only("kleq");
            if (!six.containsKey("q")) return;
            for (var w : actor.getWeaponList()) if (w.isMekTurretMounted()) {
                facings.put(actor.getEquipmentNum(w), w.getFacing());
                w.setFacing(number("q"));
            }
            require(!facings.isEmpty(), "V6 turret on a unit without one");
        }

        /** The weapon's mode for this shot; the caller restores it and sends the change of an accepted shot. */
        void setMode(Mounted<?> mount, int eq, Map<Integer, Integer> original, boolean single) {
            if (!on()) return;
            Integer rate = perWeapon("k").get(eq), level = perWeapon("l").get(eq);
            boolean rotary = find(mount, m -> m.matches("[2-6]-shot")) >= 0, bombast = mount.getType().hasFlag(WeaponType.F_BOMBAST_LASER);
            require((rate == null || rotary) && (level == null || bombast), "V6 rate or level of " + mount.getName());
            // Java keeps the last mode of these two, so it is always set. Ultra autocannons are main's own.
            if (!rotary && !bombast) return;
            require(!rotary || (rate == null) == single, "a rotary gun without a rate");
            String want = rotary ? single ? "Single" : rate + "-shot" : "Damage " + (4 + 4 * (level == null ? 1 : level));
            int mode = find(mount, m -> m.equals(want));
            require(mode >= 0 && mount.pendingMode().equals(Mounted.MODE_NONE), "no mode " + want + " on " + mount.getName());
            original.putIfAbsent(eq, index(mount));
            require(mount.setMode(mode) && mount.curMode().getName().equals(want), want + " is not instant");
        }

        void restore(Entity actor) { facings.forEach((eq, f) -> actor.getEquipment(eq).setFacing(f)); }

        /** After the volley is accepted: the turret, and the weapons that charge instead of firing. */
        void send(Princess bot, Entity actor) {
            only("kleq");
            if (six.containsKey("q")) for (var w : actor.getWeaponList())
                if (w.isMekTurretMounted() && w.getFacing() != number("q")) bot.sendMountFacingChange(actor.getId(), actor.getEquipmentNum(w), number("q"));
            if (!six.containsKey("e")) return;
            for (String v : six.get("e").split(",")) {
                int eq = Integer.parseInt(v);
                require(actor.getEquipment(eq) instanceof WeaponMounted, "V6 charge");
                var w = (WeaponMounted) actor.getEquipment(eq);
                var c = capacitor(w);
                if (c != null) {
                    bot.sendModeChange(actor.getId(), actor.getEquipmentNum(c), find(c, m -> m.equals("Charge")));
                } else {
                    require(w.getType().hasFlag(WeaponType.F_BOMBAST_LASER), "V6 charge of " + w.getName());
                    bot.sendChargeLevelChange(actor.getId(), eq, 1);
                }
            }
        }

        // -- a move: u unjam, w weapon of a charge, c careful, f entries failed on purpose (bit = step) --

        void prepare(MovePath path) {
            only("ucfw");
            if (!on()) return;
            chargeWeapon(path, number("w"));
            if (number("u") != 0) path.addStep(MoveStepType.UNJAM_RAC);
            if (number("c") != 0) enter(path, true, false);
        }

        /** `melee6` charge_weapon: 0 none, 1 lance, 2 spikes. Always sent: v6 0327 takes a missing choice for the lance, else the spikes. */
        private static void chargeWeapon(MovePath path, int weapon) {
            for (Method m : MovePath.class.getMethods()) if (m.getName().equals("setChargeWeapon")) {
                try {
                    // Core 0231 uses String. Older v6 trial builds used an enum.
                    require(weapon >= 0 && weapon <= 2, "charge weapon");
                    Class<?> type = m.getParameterTypes()[0];
                    Object value = type == String.class ? List.of("NONE", "LANCE", "SPIKES").get(weapon)
                          : type.getEnumConstants()[weapon];
                    m.invoke(path, value);
                    return;
                } catch (ReflectiveOperationException e) {
                    throw new IllegalArgumentException("setChargeWeapon", e);
                }
            }
            require(weapon == 0, "this Core build has no choice of a charge weapon");
        }

        /** Before step {@code k} of the route. */
        void beforeStep(MovePath path, int k) {
            if (!six.containsKey("f")) return;
            long mask = Long.parseLong(six.get("f"), 16);
            enter(path, false, (mask >> k & 1) != 0);
        }

        private static void enter(MovePath path, boolean careful, boolean failing) {
            call(path, MovePath.class, "declareCoreEntry", new Class<?>[] { boolean.class, boolean.class }, careful, failing);
        }

        /** Nothing but options was declared: a stand-still that unjams. */
        boolean moves() { return number("u") != 0; }

        // -- a physical attack: x blade locations left.right of a punch (`PhysicalX6::key`). The rest is in the name of the attack. --

        String blades() {
            only("x");
            return six.getOrDefault("x", "");
        }
    }

    // ---- physical attacks ----

    /** A quad kicks forward with its front legs, which stand in the arm locations. */
    static int kickFrom(Entity m, boolean left) {
        return m.entityIsQuad() ? left ? Mek.LOC_LEFT_ARM : Mek.LOC_RIGHT_ARM : left ? Mek.LOC_LEFT_LEG : Mek.LOC_RIGHT_LEG;
    }

    static KickAttackAction muleKick(Game g, Entity m, Entity target, boolean left) {
        int leg = left ? KickAttackAction.LEFT_MULE : KickAttackAction.RIGHT_MULE;
        int n = KickAttackAction.toHit(g, m.getId(), target, leg).getValue();
        require(on() && m.entityIsQuad() && !m.weaponFiredFrom(left ? Mek.LOC_LEFT_LEG : Mek.LOC_RIGHT_LEG)
              && n <= 12 && n != megamek.common.rolls.TargetRoll.CHECK_FALSE, "requested mule kick unavailable");
        return new KickAttackAction(m.getId(), target.getId(), leg);
    }

    /** One punch action with the retractable blades extended as declared (v6 0276), {@code blades} = masks "left.right" or empty. */
    static PunchAttackAction punch(int actor, int target, int arm, String blades) {
        if (blades.isEmpty()) return new PunchAttackAction(actor, target, arm);
        String[] mask = blades.split("\\.");
        require(mask.length == 2, "V6 blades " + blades);
        var punch = new PunchAttackAction(actor, Targetable.TYPE_ENTITY, target, arm, !mask[0].equals("0"), !mask[1].equals("0"), false);
        for (int k = 0; k < 2; k++)
            call(punch, PunchAttackAction.class, "setBladeLocations", new Class<?>[] { int.class, int.class },
                  k == 0 ? PunchAttackAction.LEFT : PunchAttackAction.RIGHT, javaMask(Integer.parseInt(mask[k])));
        return punch;
    }

    private static boolean vibroblade(MiscMounted club) {
        return club.getType().hasAnyFlag(MiscTypeFlag.S_VIBRO_SMALL, MiscTypeFlag.S_VIBRO_MEDIUM, MiscTypeFlag.S_VIBRO_LARGE);
    }

    /** "On" behind the name of an attack with an active vibroblade (v6 0278). */
    static String activeSuffix(ClubAttackAction action) {
        return on() && vibroblade(action.getClub())
              && (Boolean) call(action, ClubAttackAction.class, "isVibrobladeActive", new Class<?>[0]) ? "On" : "";
    }

    static void setActive(ClubAttackAction action, boolean active) {
        if (!on()) return;
        require(!active || vibroblade(action.getClub()), "only a vibroblade is active");
        if (vibroblade(action.getClub())) call(action, ClubAttackAction.class, "setVibrobladeActive", new Class<?>[] { boolean.class }, active);
    }

    static Answer answer(String reply) { return new Answer(reply); }
    /** For the paths Java plots itself. */
    static final Answer PLAIN = new Answer("");

    private static int javaMask(int mask) {
        int out = 0;
        for (int l = 0; l < X6.LOC.length; l++) if ((mask >> l & 1) != 0) out |= 1 << X6.LOC[l];
        return out;
    }

    /** The first mode with this name, or -1. */
    private static int find(Mounted<?> m, Predicate<String> name) {
        for (int k = 0; k < m.getModesCount(); k++) if (name.test(m.getMode(k).getName())) return k;
        return -1;
    }

    private static int index(Mounted<?> m) { return find(m, n -> n.equals(m.curMode().getName())); }

    // ---- routes ----

    private static final String ROUTE = "(H|[FBLRQWXZ]+|S[FBLRQWXZ]*|J[FLR]*)?(P|[CD]\\d+)?";

    /** The letters a route may have before its suffix. */
    static String route() { return on() ? ROUTE : "(H|[FBLR]+|S[FBLR]*|J[FLR]*)?(P|[CD]\\d+)?"; }

    static boolean lateral(MoveStepType type) {
        return switch (type) {
            case LATERAL_LEFT, LATERAL_RIGHT, LATERAL_LEFT_BACKWARDS, LATERAL_RIGHT_BACKWARDS -> true;
            default -> false;
        };
    }

    /** A quad's lateral shift by the side it moves to: Q forward left, W forward right (E is main's entry), Z back left, X back right. MegaMek
     *  names the backward shifts after the forward shift they undo. */
    static MoveStepType shift(char c) {
        return switch (c) {
            case 'Q' -> MoveStepType.LATERAL_LEFT;
            case 'W' -> MoveStepType.LATERAL_RIGHT;
            case 'X' -> MoveStepType.LATERAL_LEFT_BACKWARDS;
            case 'Z' -> MoveStepType.LATERAL_RIGHT_BACKWARDS;
            default -> null;
        };
    }

    // ---- requests of this wire's own: STEP, TAG, SIGHT, DISPLACE ----

    // They are called with the seat bound (UnifiedNativeBot.six) and throw; the caller reports the refusal.

    // Core pp.37,224. All four movement fields use this same done flag.
    static boolean waitingDone(boolean waits, boolean movement, boolean done) {
        return !(on() && waits) && (!movement || done);
    }

    static boolean armBarred(Entity m, int loc) {
        return !on() || m.entityIsQuad() ? m.weaponFiredFrom(loc) : m.isBarredByFiring(loc);
    }

    static Entity anchor(Game g, int owner, boolean start) {
        return g.getEntitiesVector().stream().filter(e -> e.getOwnerId() == owner && e instanceof Mek && !e.isOffBoard()
              && !e.isDestroyed() && !e.isDoomed() && !e.getCrew().isDead() && (BotWire.waiting(g, e, start) || e.isDeployed() && e.getPosition() != null))
              .min(Comparator.comparingInt(Entity::getId)).orElse(null);
    }

    /** {@code attacks}: the movement attacks of the turn go along as in main's own requests. Where they no longer matter they are left out:
     *  main's check of them holds in the attack phases only. */
    private static String ask(Princess bot, Entity anchor, String kind, String rows, boolean attacks) throws Exception {
        Game g = bot.getGame();
        if (attacks) LeaguePhysical.forgetCharges(g, false);
        String text = request(g, anchor, kind, BotWire.policyFor(bot), rows, attacks);
        String answer = bot instanceof UnifiedNativeBot nativeBot
              ? nativeBot.askNative(LeagueSeat.executable(), text) : LiveBot.ask(LeagueSeat.executable(), text);
        if (answer.startsWith("UNSUPPORTED\t")) throw new IllegalArgumentException(answer);
        return answer;
    }

    static String request(Game g, Entity anchor, String kind, String policy, String rows, boolean attacks) {
        // Start runs before AbstractClient installs INITIATIVE_REPORT.
        boolean start = kind.equals("STEP") && rows.equals("STEP\tStart\n");
        var b = BotWire.snapshot(g, anchor, kind, policy, start);
        b.append(Sides.seat(g, g.getEntitiesVector().stream().filter(e -> e.getOwnerId() == anchor.getOwnerId() && e instanceof Mek).map(Entity::getId).toList()));
        String text = b.append(rows).append("END\n").toString();
        text = attacks ? LeaguePhysical.withMovementOrders(g, text) : text.replaceAll("(?m)^CHARGE\t.*\n", "");
        return text;
    }

    /** Raised shields (Core p.206) are decided as a phase starts. The order of pod and radical sinks is asked at the report of the Ranged and
     *  again of the Physical Attack Phase: the server waits for its clients there, and not between those and the Heat Phase. */
    static String stepOf(GamePhase phase) {
        return phase == null ? null : switch (phase) {
            case MOVEMENT -> "Movement";
            case FIRING -> "Ranged";
            case PHYSICAL -> "Physical";
            default -> null;
        };
    }

    /** One step of the switches for every unit of the seat. */
    static void step(Princess bot, String name) throws Exception {
        var anchor = anchor(bot.getGame(), bot.getLocalPlayer().getId(), name.equals("Start"));
        if (anchor == null) return;
        String reply = ask(bot, anchor, "STEP", "STEP\t" + name + "\n", name.equals("Ranged") || name.equals("Physical"));
        applyStep(bot, bot.getGame(), bot.getLocalPlayer().getId(), name, reply);
    }

    static void applyStep(Client bot, Game game, int owner, String name, String reply) {
        // STEP then "id:q=v;q=v" for each unit that changes something
        String[] f = reply.split("\t");
        require(f[0].equals("STEP"), reply);
        for (int k = 1; k < f.length; k++) {
            int colon = f[k].indexOf(':');
            Entity m = colon < 1 ? null : game.getEntity(Integer.parseInt(f[k].substring(0, colon)));
            require(m != null && m.getOwnerId() == owner && mek(m), "foreign unit in " + f[k]);
            var pilot = Game.rulesManager.getRulesPilot();
            if (pilot.isEquipmentSwitchBlockedByCrew(m)) continue;
            for (String q : f[k].substring(colon + 1).split(";")) order(bot, name.equals("Start"), m, q);
            if (name.equals("Start") && !pilot.isEquipmentSwitchBlockedByShutdown(m)) bot.sendUpdateEntity(m);
        }
    }

    /** s bit = a system, w place = a weapon's power, k = heat sinks off, c place = a charge, r = raised shield, o = heat order,
     *  g place = the Artemis system of a launcher. */
    static void order(Client bot, boolean initial, Entity m, String text) {
        // Core pp.103–104,117. Recheck the host state at packet time.
        var pilot = Game.rulesManager.getRulesPilot();
        if (text.charAt(0) == 'k' ? pilot.isEquipmentSwitchBlockedByCrew(m) : pilot.isEquipmentModeBlocked(m)) return;
        int eq = text.indexOf('=');
        String what = text.substring(1, eq);
        int v = Integer.parseInt(text.substring(eq + 1));
        switch (text.charAt(0)) {
            case 's' -> system(bot, initial, m, Integer.parseInt(what), v != 0);
            case 'w' -> power(bot, initial, m, weapon(m, what), v != 0);
            case 'k' -> {
                require(m instanceof Mek && v >= 0, "heat sinks");
                Mek mek = (Mek) m;
                int active = Math.max(0, mek.getNumberOfSinks() - v);
                if (initial) {
                    // The Initiative report does not accept the sink packet.
                    // Apply the host's own selection to the Start entity copy.
                    mek.setActiveSinksNextRound(active);
                    for (var sink : mek.getMisc()) if ((X6.is(sink, MiscType.F_HEAT_SINK)
                          || X6.is(sink, MiscType.F_DOUBLE_HEAT_SINK)) && !sink.pendingMode().equals(Mounted.MODE_NONE))
                        sink.setModeImmediately(sink.pendingMode().getName());
                } else if (!pilot.isSinkCountBlocked(m, m.getGame().getPhase())) {
                    bot.sendSinksChange(m.getId(), active);
                }
            }
            case 'c' -> {
                var w = (WeaponMounted) weapon(m, what);
                var c = capacitor(w);
                if (c != null) send(bot, initial, m, c, find(c, n -> n.equals(v == 0 ? "Off" : "Charge")));
                else {
                    // Core pp.37,185. Start sends the complete entity. During play
                    // charging instead of firing is handled in Answer.send.
                    require(w.getType().hasFlag(WeaponType.F_BOMBAST_LASER) && (v == 0 || initial && v == 2), "Bombast charge");
                    if (initial) w.setChargeState(v == 2 ? ChargeLevel.CHARGED : ChargeLevel.CHARGE_NONE);
                    else bot.sendChargeLevelChange(m.getId(), m.getEquipmentNum(w), 0);
                }
            }
            case 'r' -> {
                for (var misc : m.getMisc()) if (X6.is(misc, MiscType.F_SHIELD)) {
                    int arm = misc.getLocation() == Mek.LOC_LEFT_ARM ? 1 : 2;
                    send(bot, initial, m, misc, find(misc, n -> n.equals(arm == v ? MiscType.S_ACTIVE_SHIELD : MiscType.S_NO_SHIELD)));
                }
            }
            case 'o' -> {
                // `cooling6.rs`: 1 a pod, 2 the radical system, 3 both; above them 1 + the pod's location, 0 for the first that works.
                int at = (v >> 4) - 1;
                require(v >= 0 && (v & 12) == 0 && at < X6.LOC.length && (at < 0 || (v & 1) != 0), "heat order " + v);
                var pods = m.getAmmo().stream().filter(a -> a.getType().getAmmoType() == AmmoType.AmmoTypeEnum.COOLANT_POD
                      && !a.isInoperable() && a.getUsableShotsLeft() > 0 && X6.place(m, a) != null)
                      .sorted(Comparator.comparingInt((AmmoMounted a) -> X6.place(m, a)[0]).thenComparingInt(a -> X6.place(m, a)[1])).toList();
                var used = (v & 1) == 0 ? null : pods.stream().filter(a -> at < 0 || X6.place(m, a)[0] == at).findFirst()
                      .orElseThrow(() -> new IllegalArgumentException("no coolant pod for heat order " + v));
                for (var a : pods) send(bot, initial, m, a, find(a, n -> n.equals(a == used ? "dump" : "off")));
                for (var misc : m.getMisc()) if (X6.is(misc, MiscType.F_RADICAL_HEATSINK)) power(bot, initial, m, misc, (v & 2) != 0);
            }
            case 'p' -> {
                var w = (WeaponMounted) weapon(m, what);
                require(X6.pointDefence(w) != 0 && !w.isInoperable(), "point defence mount");
                power(bot, initial, m, w, v != 0);
            }
            case 'g' -> {
                var fcs = weapon(m, what).getLinkedBy();
                require(X6.is(fcs, MiscType.F_ARTEMIS) || X6.is(fcs, MiscType.F_ARTEMIS_V), "no Artemis at " + what);
                power(bot, initial, m, fcs, v != 0);
            }
            default -> throw new IllegalArgumentException("step order " + text);
        }
    }

    private static void system(Client bot, boolean initial, Entity m, int bit, boolean on) {
        int sent = 0;
        for (var misc : m.getMisc()) {
            boolean it = switch (bit) {
                case X6.STEALTH -> X6.is(misc, MiscType.F_STEALTH);
                case X6.NULL -> X6.is(misc, MiscType.F_NULL_SIG);
                case X6.VOID -> X6.is(misc, MiscType.F_VOID_SIG);
                case X6.CHAMELEON -> X6.is(misc, MiscType.F_CHAMELEON_SHIELD);
                case X6.BLUE_SHIELD -> X6.is(misc, MiscType.F_BLUE_SHIELD);
                case X6.ECM -> X6.is(misc, MiscType.F_ECM);
                case X6.PROBE -> X6.is(misc, MiscType.F_BAP) && !X6.is(misc, MiscType.F_ECM);
                default -> false;
            };
            if (it && !misc.isInoperable()) { power(bot, initial, m, misc, on); sent++; }
        }
        if (bit == X6.POINT_DEFENCE) for (var w : m.getWeaponList()) {
            if (X6.pointDefence(w) != 0 && !w.isInoperable()) { power(bot, initial, m, w, on); sent++; }
        }
        require(sent > 0, "no system " + bit + " on unit " + m.getId());
    }

    /** On = the first mode that is not an off mode. */
    private static void power(Client bot, boolean initial, Entity m, Mounted<?> mount, boolean on) {
        Predicate<String> off = n -> n.equalsIgnoreCase("Off") || n.equals("Powered Down");
        send(bot, initial, m, mount, find(mount, on ? off.negate() : off));
    }

    private static void send(Client bot, boolean initial, Entity m, Mounted<?> mount, int mode) {
        require(mode >= 0, "no such mode on " + mount.getName());
        // setMode(current) cancels a delayed change locally and on the server.
        if (!initial && mount.modeNextRound().equals(mount.getMode(mode))) return;
        if (mode == index(mount) && mount.pendingMode().equals(Mounted.MODE_NONE)) return;
        if (initial) {
            // Before play only. A normal mode change can be delayed until turn 2.
            require(mount.setModeImmediately(mount.getMode(mode).getName()) == mode, "initial equipment mode");
        } else {
            mount.setMode(mode);
            bot.sendModeChange(m.getId(), m.getEquipmentNum(mount), mode);
        }
    }

    private static Mounted<?> weapon(Entity m, String place) {
        String[] p = place.split("\\.");
        CriticalSlot s = m.getCritical(X6.LOC[Integer.parseInt(p[0])], Integer.parseInt(p[1]));
        require(s != null && s.getMount() instanceof WeaponMounted, "no weapon at " + place);
        return s.getMount();
    }

    // ---- TAG (Core p.53): the off-board phase, one unit at a time ----

    record Order(int actor, Vector<EntityAction> actions) {}

    /** The order of this TAG turn. */
    static Order tag(Princess bot) throws Exception {
        Game g = bot.getGame();
        var turn = g.getTurn();
        var pool = bot.getEntitiesOwned().stream().filter(e -> turn != null && turn.isValid(e.getOwnerId(), e, g) && !e.isDone()
              && e instanceof Mek && e.isDeployed() && !e.isOffBoard()).sorted(Comparator.comparingInt(Entity::getId)).toList();
        require(!pool.isEmpty(), "empty TAG pool");
        var rows = new StringBuilder("POOL");
        for (var e : pool) rows.append('\t').append(e.getId());
        rows.append('\n').append(tags(g));
        String reply = ask(bot, pool.getFirst(), "TAG", rows.toString(), true);
        require(g.getTurn() == turn, "stale TAG turn");
        String[] f = reply.split("\t");
        Entity m = pool.stream().filter(e -> f.length > 1 && f[1].equals(Integer.toString(e.getId()))).findFirst()
              .orElseThrow(() -> new IllegalArgumentException("actor not in the TAG pool"));
        var actions = new Vector<EntityAction>();
        if (!f[0].equals("PASS")) {
            // TAG id twist flipped loc:slot[,loc:slot] target
            require(f[0].equals("TAG") && f.length == 6, "TAG reply");
            int twist = Integer.parseInt(f[2]);
            if (f[3].equals("1")) actions.add(new FlipArmsAction(m.getId(), true));
            else if (twist != 0) actions.add(new TorsoTwistAction(m.getId(), Math.floorMod(m.getFacing() + twist, 6)));
            if (!f[4].equals("-")) for (String place : f[4].split(",")) {
                var w = (WeaponMounted) weapon(m, place.replace(':', '.'));
                require(w.getType().hasFlag(WeaponType.F_TAG) && BotWire.ready(w), "no TAG at " + place);
                actions.add(new WeaponAttackAction(m.getId(), Integer.parseInt(f[5]), m.getEquipmentNum(w)));
            }
        }
        return new Order(m.getId(), actions);
    }

    /** TAGD id twist flipped places target: the TAG turns declared so far, in order. */
    private static String tags(Game g) {
        var twist = new LinkedHashMap<Integer, Integer>();
        var flip = new HashMap<Integer, Boolean>();
        var places = new HashMap<Integer, StringJoiner>();
        var target = new HashMap<Integer, Integer>();
        for (var action : Collections.list(g.getActions())) {
            Entity m = g.getEntity(action.getEntityId());
            if (!(m instanceof Mek)) continue;
            int id = m.getId();
            twist.putIfAbsent(id, 0);
            if (action instanceof TorsoTwistAction t) twist.put(id, Math.floorMod(t.getFacing() - m.getFacing() + 3, 6) - 3);
            else if (action instanceof FlipArmsAction t) flip.put(id, t.getIsFlipped());
            else if (action instanceof WeaponAttackAction t) {
                places.computeIfAbsent(id, k -> new StringJoiner(",")).add(at(m, m.getEquipment(t.getWeaponId())));
                target.put(id, t.getTargetId());
            }
        }
        var out = new StringBuilder();
        twist.forEach((id, t) -> out.append("TAGD\t").append(id).append('\t').append(t).append('\t')
              .append(flip.getOrDefault(id, false) ? 1 : 0).append('\t').append(places.containsKey(id) ? places.get(id).toString() : "-")
              .append('\t').append(target.getOrDefault(id, -1)).append('\n'));
        return out.toString();
    }

    // ---- questions of the server ----

    /** The server waits 30 seconds (v6 0157, 0162); the bot must have answered well before. */
    private static final int ANSWER_SECONDS = 20;

    private static String inTime(UnifiedNativeBot bot, String kind, String rows) throws Exception {
        var anchor = anchor(bot.getGame(), bot.getLocalPlayer().getId(), false);
        require(anchor != null, "no unit on the board");
        var question = new FutureTask<>(() -> {
            // The seat is bound to a thread.
            try (var ignored = LeagueSeat.bind(bot)) {
                return ask(bot, anchor, kind, rows, kind.equals("SIGHT"));
            }
        });
        Thread.startVirtualThread(question);
        try {
            return question.get(ANSWER_SECONDS, TimeUnit.SECONDS);
        } finally {
            question.cancel(true);
        }
    }

    private static List<Coords> chosen(String reply, String kind, List<List<Coords>> options) {
        String[] f = reply.split("\t");
        require(f.length == options.size() + 1 && f[0].equals(kind), reply);
        var out = new ArrayList<Coords>();
        for (int k = 0; k < options.size(); k++) {
            int at = Integer.parseInt(f[k + 1]);
            require(at >= 0 && at < options.get(k).size(), reply);
            out.add(options.get(k).get(at));
        }
        return out;
    }

    private static String hexes(List<Coords> list) {
        var s = new StringJoiner(";");
        for (Coords c : list) s.add(c.getX() + "," + c.getY());
        return s.toString();
    }

    /** One hex of each border of a sight line along hex sides (v6 0156). Empty = the automatic side. */
    static List<Coords> sightLine(UnifiedNativeBot bot, int attacker, int target, List<List<Coords>> borders) throws Exception {
        var row = new StringBuilder("SIGHT\t").append(attacker).append('\t').append(target);
        for (var border : borders) row.append('\t').append(hexes(border));
        String reply = inTime(bot, "SIGHT", row.append('\n').toString());
        return reply.equals("SIGHT") ? List.of() : chosen(reply, "SIGHT", borders); // alone: every line is alike
    }

    /** The hex a unit is displaced to after a death from above (v6 0162). */
    static Coords displacement(UnifiedNativeBot bot, int unit, List<Coords> options) throws Exception {
        require(!options.isEmpty(), "no hex to go to");
        return chosen(inTime(bot, "DISPLACE", "DISPLACE\t" + unit + '\t' + hexes(options) + '\n'), "DISPLACE", List.of(options)).getFirst();
    }
}
