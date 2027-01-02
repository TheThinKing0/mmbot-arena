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
import megamek.common.game.GameTurn;
import megamek.common.moves.MovePath;
import megamek.common.units.BipedMek;
import megamek.common.units.BuildingTarget;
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

    private static final boolean BRIDGES = KitCapabilities.enabled("BOT_BRIDGES");

    static boolean bridgesOn() {
        return BRIDGES && structuresOn();
    }

    static boolean structuresOn() {
        if (!on() || CORE_CLASS < 0) return false;
        if (BigMeks.group("BOT_BUILDINGS")) return true;  // equipment_switches.rs asks the same
        try {
            return (Integer.parseUnsignedInt(System.getenv("BOT_EQUIPMENT_RULES")) & 1024) != 0;
        } catch (NumberFormatException missingOrInvalid) {
            return false;
        }
    }

    private static void require(boolean ok, String reason) { if (!ok) throw new IllegalArgumentException(reason); }

    /** Cooling: the radical system adds to it only when it is ordered (`cooling6`). */
    static int cooling(Entity m) { return on() && m instanceof Mek mek ? mek.getHeatCapacity(true, false) : m.getHeatCapacity(); }

    static boolean mek(Entity m) { return m instanceof BipedMek || on() && m instanceof QuadMek || m != null && BigMeks.enabled() && m.isTripodMek(); }

    // ---- Core fixes that main does not have ----
    static Object call(Object on, Class<?> type, String name, Class<?>[] kinds, Object... values) {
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
    static void state(StringBuilder b, Game g, Entity actor, List<Entity> alive, List<Entity> roster, String kind) {
        if (!on()) return;
        b.append("WIRE6\t2\n");
        if (structuresOn()) structures(b, g, g.getBoard(actor));
        ground(b, g.getBoard(actor));
        for (Entity m : alive) b.append(X6.row(g, m));
        if (X6.c3(g)) {
            var network = new ArrayList<>(alive);
            for (Entity e : g.getEntitiesVector()) {
                if (groundComputer(e) && MixedUnits.onMap(g, e, actor) && MixedUnits.visible(g, e, actor)) network.add(e);
            }
            c3Rows(b, network, actor);
        }
        if (X6.mines(g)) mineRows(b, g, actor, alive, kind.equals("LOG"));
        CoreRows.state(b, g, actor, alive);
        sides(b, g, alive);
        // A heat step can arrive before the local phase changes. Already
        // fired guns no longer have a legal declaration TN (Core p.182).
        if (artilleryEnabled() && (kind.equals("FIRE") || kind.equals("MOVE")
              || kind.equals("ACT") || kind.equals("TAG"))) {
            // GONE rows still carry the design and its critical slots.
            // Only a launcher absent from the entire snapshot needs gone1.
            arrows(b, g, actor, roster);
        }
        // POSE id twist flipped: a posture taken with TAG, which holds in the Ranged Attack Phase (Core p.53).
        if (g.getPhase().isFiring()) for (Entity m : alive) {
            int twist = Math.floorMod(m.getSecondaryFacing() - m.getFacing() + 3, 6) - 3;
            if (BigMeks.enabled() && m.isTripodMek() && twist == -3) twist = 3;
            if (twist != 0 || m.getArmsFlipped())
                b.append("POSE\t").append(m.getId()).append('\t').append(twist).append('\t').append(m.getArmsFlipped() ? 1 : 0).append('\n');
        }
    }

    // Game may hold a larger set than the decision maker's. Intersect with
    // the player's knowledge even for a server-side snapshot.
    static boolean knownMine(megamek.common.Player player, megamek.common.equipment.Minefield f) {
        return f.getDensity() > 0 && (player != null && (f.getPlayerId() == player.getId() || player.containsMinefield(f))
              || (boolean) call(f, f.getClass(), "corePublic", new Class<?>[0]));
    }

    static void mineRows(StringBuilder out, Game g, Entity actor, List<Entity> alive) {
        mineRows(out, g, actor, alive, false);
    }

    private static void mineRows(StringBuilder out, Game g, Entity actor, List<Entity> alive, boolean recording) {
        // A reconnected entity can still refer to the previous player copy.
        var player = g.getPlayer(actor.getOwnerId());
        if (player == null) player = actor.getOwner();
        for (Entity m : alive) {
            out.append("MINER\t").append(m.getId()).append('\t').append(m.getOwnerId()).append('\n');
        }
        var known = new ArrayList<megamek.common.equipment.Minefield>();
        for (var it = g.getMinedCoords(); it.hasMoreElements();) {
            for (var f : g.getMinefields(it.nextElement())) {
                if (recording && !(boolean) call(f, f.getClass(), "corePublic", new Class<?>[0])) continue;
                if (!knownMine(player, f)) continue;
                require(switch (f.getType()) {
                    case megamek.common.equipment.Minefield.TYPE_CONVENTIONAL, megamek.common.equipment.Minefield.TYPE_ACTIVE,
                         megamek.common.equipment.Minefield.TYPE_INFERNO, megamek.common.equipment.Minefield.TYPE_VIBRABOMB -> true;
                    default -> false;
                }, "unsupported mine type");
                known.add(f);
            }
        }
        // Stable sort by hex. Within a hex retain the server selection order
        // used for Thunder reinforcement. A random identity is not a priority.
        known.sort(Comparator.comparingInt((megamek.common.equipment.Minefield f) -> f.getCoords().getY())
              .thenComparingInt(f -> f.getCoords().getX()));
        long local = 0;
        for (var f : known) {
            var owner = g.getPlayer(f.getPlayerId());
            require(owner != null && f.getDensity() <= 30, "minefield controller or strength");
            if (f.getType() != megamek.common.equipment.Minefield.TYPE_CONVENTIONAL || f.getDensity() % 5 != 0
                  || (boolean) call(f, f.getClass(), "coreAugmented", new Class<?>[0])) {
                // Old stock fields have no persistent coreId. Use an ordinal in
                // this view, never a count from the server's private list.
                out.append("MINE\t2\t").append(Long.MAX_VALUE - local++).append('\t')
                      .append(f.getCoords().getX()).append('\t').append(f.getCoords().getY()).append('\t')
                      .append(f.getPlayerId()).append('\t').append(player.isEnemyOf(owner) ? 1 : 0).append('\t')
                      .append(f.getType()).append('\t').append(f.getDensity()).append('\t')
                      .append(f.getType() == megamek.common.equipment.Minefield.TYPE_VIBRABOMB ? f.getSetting() : 0)
                      .append('\t').append((boolean) call(f, f.getClass(), "corePublic", new Class<?>[0]) ? 1 : 0).append('\n');
                continue;
            }
            var c = f.getCoords();
            out.append("MINE\t1\t").append(call(f, f.getClass(), "coreId", new Class<?>[0]))
                  .append('\t').append(c.getX()).append('\t').append(c.getY()).append('\t').append(f.getPlayerId())
                  .append('\t').append(player.isEnemyOf(owner) ? 1 : 0)
                  .append('\t').append(call(f, f.getClass(), "coreTrigger", new Class<?>[0]))
                  .append('\t').append(f.getDensity() / 5)
                  .append('\t').append((boolean) call(f, f.getClass(), "corePublic", new Class<?>[0]) ? 1 : 0).append('\n');
        }
    }

    private static int computer(Mounted<?> mount) {
        if (mount instanceof WeaponMounted w) {
            if (w.getType().hasFlag(WeaponType.F_C3MBS)) return 5;
            if (w.getType().hasFlag(WeaponType.F_C3M)) return 2;
        } else if (mount instanceof MiscMounted m) {
            if (m.getType().hasFlag(MiscType.F_C3I)) return 3;
            if (m.getType().hasFlag(MiscType.F_C3SBS)) return 4;
            if (m.getType().hasFlag(MiscType.F_C3S)) return 1;
        }
        return 0;
    }

    private static boolean groundComputer(Entity e) {
        return e instanceof megamek.common.units.Tank || e instanceof megamek.common.battleArmor.BattleArmor;
    }

    static void c3Rows(StringBuilder out, List<Entity> alive) {
        if (!alive.isEmpty()) c3Rows(out, alive, alive.getFirst());
    }

    // Core pp.198–199. Use the host's frozen mount order and the projection's IDs.
    static void c3Rows(StringBuilder out, List<Entity> alive, Entity actor) {
        Map<String, Integer> networks = new LinkedHashMap<>();
        Map<Integer, List<Mounted<?>>> chips = new TreeMap<>();
        Map<Integer, Integer> parents = new TreeMap<>();
        for (Entity m : alive) {
            if (!(m instanceof Mek) && !groundComputer(m)) continue;
            List<Mounted<?>> all = new ArrayList<>();
            for (int port = 0; port <= 4; port++) {
                var chip = m.designatedComputer(port);
                if (chip == null) break;
                require(port < 4 && computer(chip) != 0, "invalid C3 mount");
                all.add(chip);
            }
            if (all.isEmpty()) continue;
            chips.put(m.getId(), all);
            int parent = m.designatedC3Master();
            parents.put(m.getId(), computer(all.getFirst()) == 3 || parent == m.getId() ? Entity.NONE : parent);
        }
        // A missing company master leaves separate lances. A slave whose own
        // controller is gone cannot relay. Never send a dangling foreign ID.
        var cutOff = new java.util.HashSet<Integer>();
        for (Entity m : alive) {
            int parent = parents.getOrDefault(m.getId(), Entity.NONE);
            if (parent == Entity.NONE || chips.containsKey(parent)) continue;
            Entity absent = m.getGame().getEntity(parent);
            // Existing GONE Mek rows retain the original edge in saved requests.
            if (absent == null && m.getGame().getEntityFromAllSources(parent) instanceof Mek) continue;
            if (absent != null && !absent.isDestroyed()) cutOff.add(m.getId());
            parents.put(m.getId(), Entity.NONE);
        }
        boolean mixed = false;
        for (Entity m : alive) {
            int id = m.getId();
            List<Mounted<?>> all = chips.get(id);
            if (all == null) continue;
            int kind = computer(all.getFirst());
            int parent = parents.get(id);
            int root = id;
            for (int depth = 0; depth < 2 && parents.getOrDefault(root, Entity.NONE) != Entity.NONE; depth++) {
                root = parents.get(root);
            }
            String key = kind == 3 ? "i:" + java.util.Objects.requireNonNullElse(m.getC3NetId(), "solo:" + id) : "m:" + root;
            boolean grouped = parent != Entity.NONE || parents.containsValue(id)
                  || kind == 3 && m.getC3NetId() != null && alive.stream().anyMatch(other -> other != m
                        && !m.isEnemyOf(other) && chips.containsKey(other.getId())
                        && computer(chips.get(other.getId()).getFirst()) == 3
                        && m.getC3NetId().equals(other.getC3NetId()));
            if (!grouped && (!(m instanceof Mek) || kind != 2 && kind != 5)) continue;
            int net = grouped ? networks.computeIfAbsent(key, k -> networks.size() + 1) : 0;
            int port = parent == Entity.NONE ? 0 : m.designatedC3Port();
            boolean cut = cutOff.contains(id) || m.c3StealthCut();
            if (!(m instanceof Mek)) {
                mixed = true;
                out.append("C3V1\t").append(id).append('\t').append(m.isEnemyOf(actor) ? 1 : 0)
                      .append('\t').append(net).append('\t').append(parent).append('\t').append(port)
                      .append('\t').append(m.getPosition().getX()).append('\t').append(m.getPosition().getY())
                      .append('\t').append(m.getElevation()).append('\t').append(m.height())
                      .append('\t').append(m.isShutDown() ? 1 : 0).append('\t').append(cut ? 1 : 0);
                for (var chip : all) {
                    boolean wet = chip.getLocation() >= 0 && m.getLocationStatus(chip.getLocation())
                          == megamek.common.interfaces.ILocationExposureStatus.WET;
                    int flags = (chip.isModeTurnedOff() ? 1 : 0) | (chip.isInoperable() ? 2 : 0)
                          | (chip.isDestroyed() ? 4 : 0) | (wet ? 8 : 0);
                    out.append('\t').append(m.getEquipmentNum(chip)).append(':').append(computer(chip)).append(':').append(flags);
                }
                out.append('\n');
                continue;
            }
            for (int n = 0; n < all.size(); n++) {
                Mounted<?> chip = all.get(n);
                int[] at = X6.at(m, chip);
                require(at != null, "missing C3 slot");
                out.append("C3\t").append(id).append('\t').append(net).append('\t')
                      .append(n == 0 && parent != Entity.NONE ? Integer.toString(parent) : "-").append('\t')
                      .append(n == 0 ? port : 0).append('\t').append(computer(chip)).append('\t')
                      .append(at[0]).append(':').append(at[1]).append('\t').append(chip.isModeTurnedOff() ? 1 : 0)
                      .append('\t').append(cut ? 1 : 0).append('\t').append(n == 0 ? 0 : 1)
                      .append('\t').append(chip.isRearMounted() ? 1 : 0).append('\n');
            }
        }
        if (mixed) for (Entity e : alive) {
            if (!groundComputer(e)) continue;
            var field = e.getECMInfo();
            if (field == null || !field.isECM() && !field.isAngelECM()) continue;
            out.append("C3E1\t").append(e.getId()).append('\t').append(e.isEnemyOf(actor) ? 1 : 0)
                  .append('\t').append(field.getPos().getX()).append('\t').append(field.getPos().getY())
                  .append('\t').append(field.getRange()).append('\t').append(field.isAngelECM() ? 1 : 0)
                  .append('\t').append(field.isSubmerged() ? 1 : 0).append('\n');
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

    static boolean deck(Hex h) {
        return h.containsTerrain(Terrains.BRIDGE) && (level(h, Terrains.BRIDGE_ELEV) > 0
              || level(h, Terrains.WATER) > 0 || h.containsTerrain(Terrains.ICE));
    }

    static boolean flush(Hex h) {
        return on() && h.containsTerrain(Terrains.BRIDGE) && !deck(h);
    }

    /** Core pp.53, 132. A unit above a second unit need not vacate its hex. */
    static boolean apart(Game game, Entity a, Entity b) {
        if (!on()) return false;
        Hex h = game.getBoard(a).getHex(a.getPosition());
        if (h == null) return false;
        if (deck(h)) {
            int deck = level(h, Terrains.BRIDGE_ELEV);
            return (a.getElevation() >= deck) != (b.getElevation() >= deck);
        }
        int roof = level(h, Terrains.BLDG_ELEV);
        return roof > 1 && (a.getElevation() >= roof) != (b.getElevation() >= roof);
    }

    private static List<List<Coords>> bridges(Board board) {
        var out = new ArrayList<List<Coords>>();
        var seen = new java.util.HashSet<Coords>();
        for (int y = 0; y < board.getHeight(); y++) for (int x = 0; x < board.getWidth(); x++) {
            var c = new Coords(x, y);
            if (!deck(board.getHex(c)) || seen.contains(c)) continue;
            var span = board.getBuildingAt(c);
            require(span != null, "bridge without a structure at " + c);
            var hexes = new ArrayList<Coords>(span.getCoordsList());
            if (bridgesOn()) {
                // Core p.131 counts the original span. BuildingTerrain drops the board mapping
                // for a lost hex, but serializes the original cube offsets even for late joiners.
                var origin = span.getBoardOrigin().toCube();
                hexes.clear();
                for (var relative : span.getInternalBuilding().getOriginalCoordsList()) {
                    hexes.add(origin.add(relative).toOffset());
                }
                require(hexes.containsAll(span.getCoordsList()), "inconsistent bridge at " + c);
            }
            // Flush road segments remain roads (p.53). A missing section, in
            // contrast, counts in both the original span and the losses.
            hexes.removeIf(p -> board.getHex(p).containsTerrain(Terrains.BRIDGE) && !deck(board.getHex(p)));
            hexes.sort(Comparator.comparingInt(Coords::getY).thenComparingInt(Coords::getX));
            seen.addAll(hexes);
            out.add(hexes);
        }
        return out;
    }

    /** BLD 1 "x y class kind levels deck span doomed heat"; SPAN 1 id hexes destroyed (`bldwire6.rs`). A client does not know
     *  the heat a hex has taken this phase, nor which structures fall at its end: both are sent as 0. */
    private static void structures(StringBuilder b, Game g, Board board) {
        int start = b.length();
        var bridges = bridgesOn() ? bridges(board) : bridgesOf.computeIfAbsent(g, k -> bridges(board));
        for (int y = 0; y < board.getHeight(); y++) for (int x = 0; x < board.getWidth(); x++) {
            var c = new Coords(x, y);
            Hex h = board.getHex(c);
            if (deck(h)) {
                int span = -1, type = level(h, Terrains.BRIDGE);
                for (int i = 0; i < bridges.size(); i++) if (bridges.get(i).contains(c)) span = i;
                require(span >= 0, "bridge at " + c);
                b.append("BLD\t1\t").append(x).append(' ').append(y).append(' ').append(bridgeClass(type))
                 .append(" 2 0 ").append(level(h, Terrains.BRIDGE_ELEV)).append(' ').append(span).append(" 0 0 ")
                 .append(h.getTerrain(Terrains.BRIDGE).getExits() & 63).append('\n');
            } else if (h.containsTerrain(Terrains.BUILDING)) {
                int type = level(h, Terrains.BUILDING), marker = CORE_CLASS < 0 ? 0 : level(h, CORE_CLASS);
                int shape = level(h, Terrains.BLDG_CLASS);
                require(shape >= 0 && shape <= 3, "building shape " + shape);
                boolean wall = type == 5 || shape == 3;
                require(type == 5 || type >= 1 && type <= 4 && marker <= 2, "building type " + type + " at " + c);
                // Rulings C12 and C13, as `bldload6.rs` reads a board file.
                int factor = level(h, Terrains.BLDG_CF);
                int named = type == 5 ? factor <= 15 ? 2 : factor <= 40 ? 3 : factor <= 90 ? 4 : 5
                      : marker == 1 ? 1 : marker == 2 ? 6 : type + 1;
                b.append("BLD\t1\t").append(x).append(' ').append(y).append(' ').append(named).append(wall ? " 1 " : " 0 ")
                 .append(level(h, Terrains.BLDG_ELEV)).append(" 0 0 0 0\n");
            }
        }
        for (int i = 0; i < bridges.size(); i++) {
            var gone = bridges.get(i).stream().filter(c -> !board.getHex(c).containsTerrain(Terrains.BRIDGE)).toList();
            b.append("SPAN\t1\t").append(i).append('\t').append(hexes(bridges.get(i))).append('\t').append(hexes(gone)).append('\n');
        }
        if (b.length() != start) {
            b.append("BSIGHT\t1\t").append(g.getRoundCount() ^ (int) call(g, Game.class, "getBuildingSightSeed", new Class<?>[0]))
                  .append('\t').append(board.getBoardId()).append('\n');
        }
    }

    /** PAVED x y exits: the sides by which a paved road leaves, 63 for pavement; a dirt road has no row. JUNGLE x y: heavy jungle, which the
     *  HEX row sends as heavy woods. The other grounds have main's rows. */
    private static void ground(StringBuilder b, Board board) {
        for (int y = 0; y < board.getHeight(); y++) for (int x = 0; x < board.getWidth(); x++) {
            Hex h = board.getHex(new Coords(x, y));
            int exits = flush(h) ? h.getTerrain(Terrains.BRIDGE).getExits() & 63
                  : h.containsTerrain(Terrains.PAVEMENT) ? 63
                  : h.containsTerrain(Terrains.ROAD) && h.hasPavedRoad() ? h.getTerrain(Terrains.ROAD).getExits() & 63 : 0;
            if (exits != 0) b.append("PAVED\t").append(x).append('\t').append(y).append('\t').append(exits).append('\n');
            if (level(h, Terrains.JUNGLE) == 2 && level(h, Terrains.WOODS) < 2) b.append("JUNGLE\t").append(x).append('\t').append(y).append('\n');
        }
    }

    /** Core p.53. The wire reserves 1 for Civilian. Undefined bridge types are Medium. */
    static int bridgeClass(int type) { return type >= 1 && type <= 4 ? type + 1 : 3; }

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

    /** `DeclarationX6::level`: 1 = 8 points, 2 = 12, 3 = 16 of a Bombast laser; 1 beam, 2 pulses of a laser with a RISC module; else 0. */
    private static int level(Mounted<?> w) {
        if (X6.pulseModule(w) != null) {
            String mode = w.curMode().getName();
            return mode.equals("Pulse") || KitCapabilities.stability() && mode.startsWith("Pulse Damage ") ? 2 : 1;
        }
        // TacOps variable damage names ordinary lasers' modes "Damage 8" too.
        if (KitCapabilities.stability() && !w.getType().hasFlag(WeaponType.F_BOMBAST_LASER)) return 0;
        return switch (w.curMode().getName()) { case "Damage 8" -> 1; case "Damage 12" -> 2; case "Damage 16" -> 3; default -> 0; };
    }

    /** DECL6 id key=...: k rates of rotary guns, l levels, e charges, q turret of unit {@code m}'s declared volley, weapons as loc:slot.
     *  Loads are in main's LOAD row, single shots in DECL, shots at hexes in XHEX. Empty if nothing. */
    static boolean artilleryEnabled() {
        return on() && BigMeks.group("BOT_ARTILLERY");
    }

    static boolean onlyKnownFires(Board board) {
        for (int x = 0; x < board.getWidth(); x++) {
            for (int y = 0; y < board.getHeight(); y++) {
                Hex hex = board.getHex(x, y);
                if (hex == null) continue;
                int fire = hex.terrainLevel(Terrains.FIRE);
                if (fire > 2 && fire != Terrains.FIRE_LVL_INFERNO_IV) return false;
            }
        }
        return true;
    }

    static boolean payloads() { return artilleryEnabled() && KitCapabilities.enabled("BOT_ARROW_SMOKE"); }

    // A structure can bring down the units in or on it. Empty structures have no kill value.
    static int buildingLock(Game g, megamek.common.units.Targetable target, megamek.common.Player viewer) {
        int worth = 0;
        for (Entity u : g.getEntitiesVector(target.getPosition(), target.getBoardId())) {
            if (u.getBoardId() != target.getBoardId()) continue;
            worth += (viewer.isEnemyOf(u.getOwner()) ? 1 : -2) * BotWire.battleValue(u);
        }
        return Math.max(0, worth);
    }

    static int[] arrowTerrain(Hex h) {
        int smoke = (int) call(h, h.getClass(), "getCoreSmokeIV", new Class<?>[0]);
        int fire = (int) call(h, h.getClass(), "getCoreInfernoIV", new Class<?>[0]);
        int base = (int) call(h, h.getClass(), "getCoreBaseSmoke", new Class<?>[0]);
        return new int[] {smoke,fire,base};
    }

    private static void payloadRows(StringBuilder b, Game g, Entity viewer) {
        if (!payloads()) return;
        var board = g.getBoard(viewer);
        for (var tag : g.getTagInfo()) {
            var from = g.getEntityFromAllSources(tag.attackerId);
            if (tag.missed || tag.target == null || from == null || viewer.isEnemyOf(from)
                  || tag.target.getBoardId() != viewer.getBoardId()) continue;
            var c = tag.target.getPosition();
            int value = tag.target instanceof Entity u ? (viewer.isEnemyOf(u) ? 1875 : 0)
                  : Math.min(1875, buildingLock(g, tag.target, viewer.getOwner()) * 2);
            if (value > 0) b.append("IVLOCK1\t").append(c.getX()).append('\t').append(c.getY()).append('\t').append(value).append('\n');
        }
        for (int x = 0; x < board.getWidth(); x++) for (int y = 0; y < board.getHeight(); y++) {
            var h = board.getHex(x,y);
            if (h == null || !h.containsTerrain(megamek.common.units.Terrains.SMOKE)
                  && !h.containsTerrain(megamek.common.units.Terrains.FIRE)) continue;
            int[] ages = arrowTerrain(h);
            int smoke = ages[0], fire = ages[1], base = ages[2];
            if (smoke == 0 && fire == 0) continue;
            b.append("IVHEX1\t").append(x).append('\t').append(y).append('\t').append(smoke)
                  .append('\t').append(fire).append('\t').append(base).append('\n');
        }
    }

    static boolean hasArrow(Entity m) {
        // To the programs a guest has no launcher (stand_in.rs), so that they expect no missile from it.
        return artilleryEnabled() && m.getWeaponList().stream().anyMatch(w -> w.getType() instanceof megamek.common.weapons.artillery.ArrowIV) && !Guests.is(m);
    }

    /** With an Arrow IV launcher in the game the program takes the TAG step too; the launcher may be gone and its missile still in the air. */
    static boolean arrowGame(Game g) {
        return g.getEntitiesVector().stream().anyMatch(Wire6::hasArrow) || g.getOutOfGameEntitiesVector().stream().anyMatch(Wire6::hasArrow);
    }

    // Keep the optional flight API behind the launcher gate on the equipment build.
    static Object flight(Object a, String member) {
        return call(a, a.getClass(), member, new Class<?>[0]);
    }

    /** The launch as the programs number it: a turret's facing can pass 5, and MegaMek counts the right side first. */
    private static String solution(Game g, megamek.common.actions.ArtilleryAttackAction a) {
        String[] f = ((String) call(a, a.getClass(), "coreSolution", new Class<?>[] {Game.class}, g)).split("\t");
        f[4] = Integer.toString(Math.floorMod(Integer.parseInt(f[4]), 6));
        f[6] = Integer.toString(arcLocation(g.getEntityFromAllSources(a.getEntityId()), Integer.parseInt(f[6])));
        return String.join("\t", f);
    }

    private static int arcLocation(Entity m, int location) {
        if (m != null && m.locationIsLeg(location)) return 6;
        for (int l = 0; l < 8; l++) if (X6.LOC[l] == location) return l;
        throw new IllegalArgumentException("launch location " + location);
    }

    // An orphaned guest flight has no unit to identify its unsupported ammunition.
    private static boolean nativeArrowLoad(Game g, Object load) {
        return "standard".equals(load) || "homing".equals(load)
              || X6.mines(g) && "thunder".equals(load)
              || payloads() && ("smoke-iv".equals(load) || "inferno-iv".equals(load));
    }

    private static boolean guest(Game g, int id) {
        var unit = g.getEntityFromAllSources(id);
        return unit != null && Guests.is(unit);
    }

    private static void arrows(StringBuilder b, Game g, Entity viewer) {
        arrows(b, g, viewer, g.getEntitiesVector());
    }

    private static void arrows(StringBuilder b, Game g, Entity viewer, List<Entity> roster) {
        payloadRows(b, g, viewer);
        for (var a : Collections.list(g.getArtilleryAttacks())) {
            var actor = roster.stream().filter(m -> m instanceof Mek && m.getId() == a.getEntityId()).findFirst().orElse(null);
            if (guest(g, a.getEntityId()) || !nativeArrowLoad(g, flight(a, "coreLoad"))) continue;
            int due = (int) flight(a, "coreDue");
            if (due != g.getCurrentRound()) continue;
            var owner = g.getPlayer(a.getPlayerId());
            require(owner != null && !owner.isEnemyOf(viewer.getOwner()), "unredacted enemy flight");
            b.append("IV6\t").append(due).append('\t').append(a.getEntityId()).append('\t')
                  .append(actor != null ? at(actor, actor.getEquipment(a.getWeaponId())) : "gone1:own:" + a.getWeaponId()
                        + ("thunder".equals(flight(a, "coreLoad")) ? ":" + a.getPlayerId() : "")).append('\t').append(flight(a, "coreLoad"))
                  .append('\t').append(solution(g, a)).append('\n');
        }
        for (var a : g.getEnemyArtilleryInbound()) {
            if (guest(g, a.firingEntityId()) || !nativeArrowLoad(g, flight(a, "payload"))) continue;
            var actor = roster.stream().filter(m -> m instanceof Mek && m.getId() == a.firingEntityId()).findFirst().orElse(null);
            if ((int) flight(a, "due") != g.getCurrentRound()) continue;
            int mount = (int) flight(a, "mount");
            b.append("IV6\t").append(g.getCurrentRound()).append('\t').append(a.firingEntityId()).append('\t')
                  .append(actor != null ? at(actor, actor.getEquipment(mount)) : "gone1:enemy:" + mount).append('\t').append(flight(a, "payload")).append('\n');
        }
        // Blind fire freezes the position at phase start. Its own declarations
        // must come from the current action list on every subsequent request.
        if (g.getPhase().isFiring() && !BlindFire.active(g)) currentArrows(b, g, viewer);
    }

    /** A spotter of ours for the hex of an Arrow IV, by our own order. */
    private record HexSpot(int round, int shooter, int spotter, int type, int hex) {}
    private static final Map<Game, List<HexSpot>> hexSpots = new java.util.WeakHashMap<>();

    /** The server sends nobody the hex that a unit spots for an Arrow IV (Core p.182), so our client keeps it from its own order. */
    static void remember(Game g, Entity shooter, List<EntityAction> orders) {
        synchronized (hexSpots) {
            var kept = hexSpots.computeIfAbsent(g, unused -> new ArrayList<>());
            kept.removeIf(k -> k.round() != g.getCurrentRound());
            for (var a : orders) {
                if (a instanceof megamek.common.actions.SpotAction s && s.getTargetType() == Targetable.TYPE_HEX_ARTILLERY)
                    kept.add(new HexSpot(g.getCurrentRound(), shooter.getId(), s.getEntityId(), s.getTargetType(), s.getTargetId()));
            }
        }
    }

    /** Puts the remembered hexes back on the units, which every update from the server replaces. Only a unit that the server shows as
     *  spotting has had its order accepted. */
    static void recall(Game g) {
        // The server turns a torso only when the phase ends. Its update of a unit that was named as a spotter after its own turn undoes
        // the twist and the arms on this client, and with them the arc of a missile already announced.
        if (artilleryEnabled() && g.getPhase().isFiring() && arrowGame(g)) for (var a : Collections.list(g.getActions())) {
            var unit = g.getEntity(a.getEntityId());
            if (unit == null || !unit.isDone()) continue;
            if (a instanceof TorsoTwistAction turn && unit.getSecondaryFacing() != turn.getFacing()) unit.setSecondaryFacing(turn.getFacing(), false);
            if (a instanceof FlipArmsAction flip && unit.getArmsFlipped() != flip.getIsFlipped()) unit.setArmsFlipped(flip.getIsFlipped(), false);
        }
        synchronized (hexSpots) {
            for (var k : hexSpots.getOrDefault(g, List.of())) {
                var spotter = g.getEntity(k.spotter());
                if (k.round() != g.getCurrentRound() || spotter == null || !spotter.isSpotting()) continue;
                if (spotter.getSpotTarget(g) == null) spotter.setSpotTarget(k.type(), k.hex());
                var shooter = g.getEntity(k.shooter());
                var hex = g.getTarget(k.type(), k.hex());
                if (shooter != null && hex != null && Targetable.isSameTarget(spotter.getSpotTarget(g), hex)) BotWire.setNamedSpotter(shooter, hex, k.spotter());
            }
        }
    }

    /** IVSPOT id [x y]: the units of our side that spot such a hex. Without the hex when this client does not know it: a friend's order,
     *  or our own from before a lost connection. The programs give that unit no other target. */
    private static void boundSpotters(StringBuilder b, Game g, Entity viewer) {
        if (!arrowGame(g)) return;
        recall(g);
        for (var e : g.getEntitiesVector()) {
            if (!MixedUnits.roster(e) || !e.isSpotting() || e.isEnemyOf(viewer) || BlindFire.active(g) && e.getOwnerId() != viewer.getOwnerId()) continue;
            var t = e.getSpotTarget(g);
            if (t != null && t.getTargetType() != Targetable.TYPE_HEX_ARTILLERY) continue;
            b.append("IVSPOT\t").append(e.getId());
            if (t != null) b.append('\t').append(t.getPosition().getX()).append('\t').append(t.getPosition().getY());
            b.append('\n');
        }
    }

    static void currentArrows(StringBuilder b, Game g, Entity viewer) {
        if (!artilleryEnabled()) return;
        boundSpotters(b, g, viewer);
        for (var a : BlindFire.actions(g, viewer)) {
            var actor = g.getEntity(a.getEntityId());
            if (actor == null || !hasArrow(actor)) continue;
            if (a instanceof megamek.common.actions.ArtilleryAttackAction shot) {
                if (shot.getTargetType() != Targetable.TYPE_HEX_ARTILLERY) continue;
                var gun = actor.getWeapon(shot.getWeaponId());
                var pos = shot.getTarget(g).getPosition();
                var load = (payloads() || X6.mines(g)) && shot.getAmmoId() >= 0 && actor.getEquipment(shot.getAmmoId()) instanceof megamek.common.equipment.AmmoMounted selected
                      ? selected : gun.getLinkedAmmo();
                String kind = load.isHomingAmmoInHomingMode() ? "homing" : "standard";
                if (X6.mines(g) && X6.number(load.getType()) == 25) kind = "thunder";
                if (payloads() && X6.munition(load.getType()) == 23) kind = "inferno-iv";
                if (payloads() && X6.munition(load.getType()) == 24) kind = "smoke-iv";
                boolean secret = actor.getPosition().distance(pos) >= 18 && actor.isEnemyOf(viewer);
                b.append("IVNOW\t").append(g.getCurrentRound()).append('\t').append(actor.getId()).append('\t')
                      .append(at(actor, gun)).append('\t').append(kind);
                if (!secret) b.append('\t').append(pos.getX()).append('\t').append(pos.getY());
                if (!actor.isEnemyOf(viewer)) {
                    int n = kind.equals("homing") ? 4 : shot.toHit(g).getValue();
                    b.append('\t').append(actor.getPosition().getX()).append('\t').append(actor.getPosition().getY())
                          .append('\t').append(Math.floorMod(megamek.common.compute.TurretFacing.weaponFacing(actor, shot.getWeaponId()), 6))
                          .append("\t0\t").append(arcLocation(actor, gun.getLocation())).append('\t')
                          .append(gun.isRearMounted() || actor.getArmsFlipped() && !actor.entityIsQuad()
                                && (gun.getLocation() == Mek.LOC_LEFT_ARM || gun.getLocation() == Mek.LOC_RIGHT_ARM) ? 1 : 0)
                          .append('\t').append(n > 100 ? 13 : n);
                }
                b.append('\n');
            } else if (a.getClass().getName().endsWith("ArtilleryAttackAction$Notice")) {
                if (!nativeArrowLoad(g, flight(a, "payload"))) continue;
                b.append("IVNOW\t").append(g.getCurrentRound()).append('\t').append(actor.getId()).append('\t')
                      .append(at(actor, actor.getEquipment((int) flight(a, "mount")))).append('\t').append(flight(a, "payload")).append('\n');
            }
        }
    }

    static boolean cannon(Mounted<?> w) {
        return w != null && w.getType() instanceof megamek.common.weapons.artillery.ArtilleryCannonWeapon;
    }

    static boolean artillery(Entity actor) {
        return artilleryEnabled() && actor.getWeaponList().stream().anyMatch(Wire6::cannon) && !Guests.is(actor);
    }

    static String declared(Game g, Entity m, List<List<String>> retained, boolean keepHex) {
        if (!on()) return "";
        var parts = new LinkedHashMap<String, StringJoiner>();
        var order = new ArrayList<String>();
        boolean extended = artillery(m);
        for (var action : Collections.list(g.getActions())) {
            if (action.getEntityId() != m.getId() || !(action instanceof WeaponAttackAction a)) continue;
            if (a instanceof megamek.common.actions.ArtilleryAttackAction) continue;
            var w = m.getEquipment(a.getWeaponId());
            int rate = shots(w), damage = level(w);
            if (!extended && rate == 0 && damage == 0) continue;
            // The retained groups describe unit targets. M1Actions sends
            // hex attacks separately, in the same original firing order.
            String me = at(m, w);
            if (retained != null && (atHex(a) ? !keepHex
                  : retained.stream().noneMatch(group -> group.contains(me)))) continue;
            if (extended) order.add(me);
            if (rate != 0) add(parts, "k", me + ":" + rate);
            if (damage != 0) add(parts, "l", me + ":" + damage);
        }
        for (String slot : order) add(parts, "o", slot);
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
        if (type.getAmmoType() == AmmoType.AmmoTypeEnum.IATM && BigMeks.group("BOT_MEKS_C")) {
            return switch (kind) {
                case 0 -> 0;
                case X6.EXTENDED_RANGE -> 1;
                case X6.HIGH_EXPLOSIVE -> 2;
                default -> throw new IllegalArgumentException("unsupported improved ATM load");
            };
        }
        boolean mains = switch (type.getAmmoType()) {
            case AC_LBX -> kind == 0 || kind == X6.CLUSTER;
            case ATM -> kind == 0 || kind == X6.EXTENDED_RANGE || kind == X6.HIGH_EXPLOSIVE;
            // Core p.186. Even a standard MML bin can change form and capacity in the lobby.
            // Use the v6 reader before UNIT validates remaining rounds.
            default -> false;
        };
        if (kind >= 32) {
            require(mode == 0, "unsupported Thunder form");
            return 256 + kind - 32;
        }
        return mains ? known : 128 + kind + 32 * mode;
    }

    /** Core pp.56,72,190. Only the firing side sees the actual slot. One-shots have no external bin. */
    static boolean privateBin(Entity observer, Entity shooter, WeaponAttackAction shot) {
        if (shooter == null || shooter.isEnemyOf(observer) || shot.getAmmoId() < 0
              || shot instanceof megamek.common.actions.ArtilleryAttackAction) return false;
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
        if (bin == null || gun.getType().hasAnyFlag(WeaponType.F_B_POD, WeaponType.F_VGL)) return -1;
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

    // ---- Hex identity. 0 clear, 2 ignite. Buildings and other target kinds remain outside admission. ----

    static String spotRow(Game g, Entity actor, megamek.common.actions.SpotAction spot) {
        var t = spot.getTarget(g);
        String base = "XSPOT\t" + spot.getEntityId() + "\t";
        if (structuresOn() && t instanceof BuildingTarget) {
            return base + "H\tstructure\t" + t.getPosition().getX() + "\t" + t.getPosition().getY() + "\n";
        }
        if (t instanceof HexTarget && (actor == null || g.getEntitiesVector().stream().anyMatch(Wire6::artillery))
              && (t.getTargetType() == Targetable.TYPE_HEX_CLEAR
              || t.getTargetType() == Targetable.TYPE_HEX_IGNITE)) {
            require(t.getBoardId() == 0, "multi-board spot");
            return base + "H\t" + (t.getTargetType() == Targetable.TYPE_HEX_CLEAR ? "clear" : "ignite")
                  + "\t" + t.getPosition().getX() + "\t" + t.getPosition().getY() + "\n";
        }
        return base + (t instanceof Mek seen && MixedUnits.publicMek(g, seen, actor) && !Sides.among(actor, g.getEntity(spot.getEntityId()), seen) ? t.getId() : -1) + "\n";
    }

    static void bindHex(Map<Integer, Targetable> spots, int id, Targetable t) {
        for (var e : spots.entrySet()) {
            var previous = e.getValue();
            boolean same = previous.getTargetType() == t.getTargetType() && previous.getId() == t.getId();
            require((e.getKey() == id) == same, "conflicting shooter, target or spotter");
        }
        spots.put(id, t);
    }

    private record HexKey(Coords at, int kind) {
        static HexKey of(String[] v) {
            return new HexKey(new Coords(Integer.parseInt(v[1]), Integer.parseInt(v[2])),
                  v.length > 5 ? Integer.parseInt(v[5]) : 0);
        }
    }

    static List<String> groupHexes(List<String> rows) {
        var groups = new LinkedHashMap<HexKey, List<String>>();
        for (String row : rows) {
            groups.computeIfAbsent(HexKey.of(row.split(":", -1)), k -> new ArrayList<>()).add(row);
        }
        return groups.values().stream().flatMap(List::stream).toList();
    }

    private static int side(Game g, Entity viewer, Targetable t) {
        return (int) call(null, megamek.common.LosEffects.class, "anonymousSide",
              new Class<?>[] { Game.class, int.class, int.class, Coords.class, Coords.class },
              g, viewer.getId(), t.getBoardId(), viewer.getPosition(), t.getPosition());
    }

    static boolean atHex(EntityAction action) {
        return on() && action instanceof WeaponAttackAction a && a.getTargetType() != Targetable.TYPE_ENTITY
              && !(a instanceof megamek.common.actions.ArtilleryAttackAction);
    }

    // An accepted secondary shot cannot be promoted when its primary is
    // outside this seat's view. Retain the activation, but none of that
    // volley's mounts, loads or private bins. Never change a host modifier.
    static java.util.Set<Integer> missingPrimaries(Game g, Entity viewer, List<EntityAction> actions) {
        if (!KitCapabilities.stability()) return java.util.Set.of();
        var missing = new java.util.HashSet<Integer>();
        for (var a : actions) {
            if (!atHex(a) || a.getEntityId() == viewer.getId()) continue;
            var shooter = g.getEntity(a.getEntityId());
            if (MixedUnits.publicMek(g, shooter, viewer) && !Guests.is(shooter)) missing.add(a.getEntityId());
        }
        if (missing.isEmpty()) return missing;
        for (var a : actions) {
            if (!(a instanceof WeaponAttackAction shot) || !missing.contains(a.getEntityId())
                  || shot instanceof megamek.common.actions.ArtilleryAttackAction) continue;
            var shooter = g.getEntity(a.getEntityId());
            var target = shot.getTarget(g);
            if (shooter == null || target == null) continue;
            if (target instanceof Entity unit && (Sides.among(viewer, shooter, unit)
                  || MixedUnits.active(g) && !MixedUnits.publicMek(g, unit, viewer))) continue;
            if (!secondaryTarget(g, shooter, target)) missing.remove(a.getEntityId());
        }
        return missing;
    }

    private static boolean equipmentHex(Entity shooter, int type) {
        return !artillery(shooter) || type == Targetable.TYPE_MINEFIELD_CLEAR || type == Targetable.TYPE_MINEFIELD_DELIVER
              || type == Targetable.TYPE_BUILDING || type == Targetable.TYPE_BLDG_IGNITE;
    }

    private static boolean secondaryTarget(Game g, Entity shooter, Targetable target) {
        if (!(target instanceof Entity) && shooter.getCrew().hasDedicatedGunner()
              && equipmentHex(shooter, target.getTargetType())) return behindAnother(g, shooter, target.getPosition());
        var mod = megamek.common.compute.Compute.getSecondaryTargetMod(g, shooter, target);
        return mod != null && mod.getValue() > 0;
    }

    /** XHEX id slot x y secondary chassis-twist kind mode spotter line spotLine.
     * The binding belongs to the target, even after the server consumed SpotAction. */
    static String hexRow(Game g, Entity m, EntityAction action, int twist) {
        var a = (WeaponAttackAction) action;
        if (equipmentHex(m, a.getTargetType())) {
            return equipmentHexRow(g, m, action, twist);
        }
        var target = a.getTarget(g);
        require(target != null && target.getPosition() != null, "a shot at no hex");
        require(target.getBoardId() == 0, "multi-board hex");
        int kind = switch (a.getTargetType()) {
            // Preserve the public mount, location and turn even with an artillery cannon.
            // The server resolves the actual saturation damage.
            case Targetable.TYPE_HEX_CLEAR -> 0;
            case Targetable.TYPE_SATURATION -> 3;
            case Targetable.TYPE_HEX_IGNITE -> 2;
            default -> throw new IllegalArgumentException("unsupported hex kind");
        };
        var mount = m.getEquipment(a.getWeaponId());
        String binding = "\tD\t-1";
        int spotSide = 0;
        if (mount.getType() instanceof megamek.common.weapons.artillery.ArtilleryCannonWeapon) {
            if (mount.curMode().isIndirect()) {
                int id = BotWire.namedSpotter(m, target);
                Entity s = g.getEntity(id);
                require(s != null && !s.isHidden() && !s.isEnemyOf(m) && s.isSpotting()
                      && (boolean) call(null, megamek.common.compute.Compute.class, "sameSpotTarget",
                            new Class<?>[] { Entity.class, Targetable.class, Targetable.class },
                            m, s.getSpotTarget(g), target), "missing indirect hex spotter");
                binding = "\tI\t" + id;
                spotSide = side(g, s, target);
            }
        }
        binding += "\t" + side(g, m, target) + "\t" + spotSide;
        return "XHEX\t" + m.getId() + '\t' + at(m, mount) + '\t' + target.getPosition().getX() + '\t'
              + target.getPosition().getY() + '\t' + (secondaryTarget(g, m, target) ? 1 : 0) + '\t'
              + twist + '\t' + kind + binding + '\n' + hexLoad(m, a);
    }

    /** Distinct entities and coordinates share one primary. The primary goes
     * first in the actual action list, not just in the preview (Core p.64). */
    static boolean primaryHex(Game g, Entity actor, List<String> hexes, List<Entity> targets) {
        if (hexes.isEmpty()) return false;
        if (!artillery(actor)) {
            // A forward hex leads when every unit target is outside the front arc (Core p.64).
            if ("0".equals(System.getenv("BOT_CORE_MULTI")) || targets.isEmpty()
                  || actor.getCrew().hasDedicatedGunner() || targets.stream().anyMatch(t ->
                        t != null && megamek.common.compute.ComputeArc.isInPrimaryArc(actor, t))) return false;
            return hexes.stream().map(row -> HexKey.of(row.split(":", -1)).at()).anyMatch(at ->
                  megamek.common.compute.ComputeArc.isInPrimaryArc(actor,
                        new HexTarget(at, actor.getBoardId(), Targetable.TYPE_HEX_CLEAR)));
        }
        var roles = new HashMap<HexKey, Boolean>();
        HexKey primary = null;
        boolean front = targets.stream().anyMatch(t -> t != null && megamek.common.compute.ComputeArc.isInPrimaryArc(actor, t));
        boolean primaryFront = false;
        for (String row : hexes) {
            String[] v = row.split(":", -1);
            require(v.length >= 5 && (v[3].equals("0") || v[3].equals("1")), "XHEX role");
            var key = HexKey.of(v);
            var p = key.at();
            boolean first = v[3].equals("0");
            require(roles.computeIfAbsent(key, k -> first) == first, "two roles for one hex");
            boolean inside = megamek.common.compute.ComputeArc.isInPrimaryArc(actor,
                  new HexTarget(p, actor.getBoardId(), Targetable.TYPE_HEX_CLEAR));
            front |= inside;
            if (first) {
                require(primary == null || primary.equals(key), "two primary hexes");
                primary = key;
                primaryFront = inside;
            }
        }
        if (primary != null) require(!front || primaryFront, "primary hex outside forward arc");
        else require(!targets.isEmpty() && (!front || targets.stream().anyMatch(
              t -> t != null && megamek.common.compute.ComputeArc.isInPrimaryArc(actor, t))), "no eligible primary unit");
        return primary != null;
    }

    static int secondary(Entity a, Targetable target, int n) {
        var rules = Game.rulesManager.getRulesTarget();
        return Math.addExact(n, megamek.common.compute.ComputeArc.isInPrimaryArc(a, target)
              ? rules.getSecondaryTargetModifier() : rules.getSecondaryArcModifier());
    }

    record HexOrder(WeaponAttackAction action, int number, Entity spotter, boolean primary) { }

    static HexOrder hexShot(Game g, Entity actor, String value, int twist, java.util.Set<Integer> used, AmmoMounted bin,
          Map<Integer, Integer> originalModes, boolean unitShots, List<EntityAction> commands) {
        String[] v = value.split(":", -1);
        // A shot at a structure has one form, whoever fires it.
        if (!artillery(actor) || v.length > 5 && (v[5].equals("1") || v[5].equals("5") || v[5].equals("4"))) {
            try (var spotting = new Spotting(g, actor, value)) {
                // Core p.70: a structure out of sight is shot at in the launcher's indirect mode, any other in the direct one.
                int id = Integer.parseInt(v[0]);
                var gun = (WeaponMounted) actor.getEquipment(id);
                int launch = BotWire.modeIndex(gun, spotting.named());
                if (launch >= 0 && gun.curMode().isIndirect() != spotting.named()) {
                    require(gun.pendingMode().equals(Mounted.MODE_NONE), "launcher mode change pending");
                    originalModes.putIfAbsent(id, BotWire.modeNumber(gun));
                    require(gun.setMode(launch) && gun.curMode().isIndirect() == spotting.named(), "launcher mode");
                }
                require(!spotting.named() || gun.curMode().isIndirect(), "no indirect fire from " + gun.getName());
                boolean secondary = unitShots;
                if (!"0".equals(System.getenv("BOT_CORE_MULTI"))) {
                    // A second distinct hex can follow a primary hex even with no unit shots.
                    var at = HexKey.of(v).at();
                    var prior = commands.stream().filter(WeaponAttackAction.class::isInstance)
                          .map(WeaponAttackAction.class::cast).map(w -> w.getTarget(g)).filter(java.util.Objects::nonNull).toList();
                    if (!unitShots) secondary = !prior.isEmpty() && !at.equals(prior.getFirst().getPosition());
                    else if (v[3].equals("0")) {
                        var hex = new HexTarget(at, actor.getBoardId(), Targetable.TYPE_HEX_CLEAR);
                        secondary = !megamek.common.compute.ComputeArc.isInPrimaryArc(actor, hex)
                              || prior.stream().anyMatch(t -> megamek.common.compute.ComputeArc.isInPrimaryArc(actor, t)
                                    && (t instanceof Entity || !at.equals(t.getPosition())));
                    }
                }
                var shot = equipmentHexShot(g, actor, value, twist, secondary, used, bin);
                int n = WirePhase.hexNumber(g, actor, shot, commands);
                require(n <= 12 && n != megamek.common.rolls.TargetRoll.CHECK_FALSE, "XHEX cannot be executed: " + n);
                return new HexOrder(shot, n, spotting.spotter, false);
            }
        }
        require(on() && (v.length == 6 || v.length == 8) && Integer.parseInt(v[4]) == twist
              && (v[5].equals("0") || v[5].equals("2")), "XHEX fields");
        int eq = Integer.parseInt(v[0]);
        var c = new Coords(Integer.parseInt(v[1]), Integer.parseInt(v[2]));
        var board = g.getBoard(actor);
        require(board.contains(c) && !c.equals(actor.getPosition()) && actor.getEquipment(eq) instanceof WeaponMounted w
              && BotWire.ready(w) && used.add(eq), "XHEX " + value);
        var mount = (WeaponMounted) actor.getEquipment(eq);
        boolean cannon = mount.getType() instanceof megamek.common.weapons.artillery.ArtilleryCannonWeapon;
        boolean indirect = v.length == 8 && v[6].equals("I");
        require(v.length == 6 || cannon && (indirect || v[6].equals("D") && v[7].equals("-1")), "hex mode");
        Entity spotter = indirect ? g.getEntity(Integer.parseInt(v[7])) : null;
        require(!indirect || spotter != null && spotter.getOwnerId() == actor.getOwnerId()
              && spotter.getId() != actor.getId(), "invalid hex spotter");
        int mode = -1;
        if (cannon) {
            mode = BotWire.modeIndex(mount, indirect);
            require(!indirect || mode >= 0, "no indirect cannon mode");
            if (mount.curMode().isIndirect() != indirect) {
                require(mode >= 0 && mount.pendingMode().equals(Mounted.MODE_NONE) && mount.canInstantSwitch(mode), "cannon mode");
                originalModes.putIfAbsent(eq, BotWire.modeNumber(mount));
                require(mount.setMode(mode) && mount.curMode().isIndirect() == indirect, "cannon mode refused");
            }
        }
        String why = "";
        int[] kinds = { v[5].equals("2") ? Targetable.TYPE_HEX_IGNITE : Targetable.TYPE_HEX_CLEAR };
        for (int type : kinds) {
            Targetable target = new HexTarget(c, actor.getBoardId(), type);
            var shot = new WeaponAttackAction(actor.getId(), type, target.getId(), eq);
            BotWire.nameBin(shot, bin);
            var hit = indirect ? BotWire.previewIndirect(g, actor, target, spotter, shot, mode) : shot.toHit(g);
            require(hit != null, "invalid indirect hex preview");
            int n = hit.getValue();
            if (n != megamek.common.rolls.TargetRoll.IMPOSSIBLE && n != megamek.common.rolls.TargetRoll.CHECK_FALSE
                  && (cannon || n <= 12)) {
                boolean first = v[3].equals("0");
                return new HexOrder(shot, first ? n : secondary(actor, target, n), spotter, first);
            }
            why = hit.getDesc();
        }
        throw new IllegalArgumentException("XHEX cannot be executed: " + value + ": " + why);
    }

    /** Core p.236: a second target costs a tripod's gunner nothing, but it is one: a hex after a unit, or after another hex. */
    private static boolean behindAnother(Game g, Entity m, Coords hex) {
        Coords first = null;
        for (var action : java.util.Collections.list(g.getActions())) {
            if (!(action instanceof WeaponAttackAction shot) || shot.getEntityId() != m.getId()) continue;
            if (shot.getTargetType() == Targetable.TYPE_ENTITY) return true;
            if (first == null && shot.getTarget(g) != null) first = shot.getTarget(g).getPosition();
        }
        return first != null && !first.equals(hex);
    }

    /** XHEX id loc:slot x y secondary twist kind, for a declared shot. */
    static String equipmentHexRow(Game g, Entity m, EntityAction action, int twist) {
        var a = (WeaponAttackAction) action;
        // A grenade falls on three hexes of its own; its smoke and fire stand in the HEX rows of the next phase.
        if (m.getEquipment(a.getWeaponId()).getType().hasFlag(WeaponType.F_VGL)) return "";
        var target = a.getTarget(g);
        require(target != null && target.getPosition() != null, "a shot at no hex");
        int kind = switch (a.getTargetType()) {
            case Targetable.TYPE_BUILDING, Targetable.TYPE_BLDG_IGNITE -> 1;
            case Targetable.TYPE_MINEFIELD_CLEAR -> 4;
            case Targetable.TYPE_MINEFIELD_DELIVER -> 5;
            case Targetable.TYPE_SATURATION -> 3;
            default -> 0;
        };
        require(kind < 4 || X6.mines(g), "minefields disabled");
        int spotter = Entity.NONE;
        if (kind >= 4 && m.getEquipment(a.getWeaponId()).curMode().isIndirect()) {
            Entity eye = megamek.common.compute.Compute.findSpotter(g, m, target);
            require(eye != null, "indirect mine shot without a spotter");
            spotter = eye.getId();
        }
        boolean later = secondaryTarget(g, m, target);
        if (kind == 1 && m.getEquipment(a.getWeaponId()).curMode().isIndirect()) spotter = m.getNamedSpotter(target);
        return "XHEX\t" + m.getId() + '\t' + at(m, m.getEquipment(a.getWeaponId())) + '\t' + target.getPosition().getX() + '\t'
              + target.getPosition().getY() + '\t' + (later ? 1 : 0) + '\t' + twist + '\t' + kind
              + (spotter == Entity.NONE ? "" : "\t" + spotter) + '\n' + hexLoad(m, a);
    }

    /** The spotter that an order at a structure names as its seventh part (Core pp.62, 70), tentatively as the server takes it, until closed. */
    static final class Spotting implements AutoCloseable {
        private final Entity actor, spotter;
        private final BuildingTarget target;
        private final boolean before;
        private final int bound;

        private Spotting(Game g, Entity actor, String value) {
            String[] v = value.split(":", -1);
            this.actor = actor;
            if (v.length != 7) {
                spotter = null;
                target = null;
                before = false;
                bound = Entity.NONE;
                return;
            }
            spotter = g.getEntity(Integer.parseInt(v[6]));
            target = structureAt(g, actor, v);
            require(spotter != null && !actor.isEnemyOf(spotter), "XHEX spotter " + value);
            before = spotter.isSpotting();
            bound = actor.getNamedSpotter(target);
            require((bound == Entity.NONE || bound == spotter.getId()) && megamek.common.compute.Compute.canBeNamedSpotter(g, actor, spotter, target),
                  "XHEX spotter may not spot: " + value);
            if (!before) {
                spotter.setSpotting(true);
                spotter.setSpotTarget(target.getTargetType(), target.getId());
            }
            actor.setNamedSpotter(target, spotter.getId());
        }

        boolean named() {
            return spotter != null;
        }

        @Override public void close() {
            if (spotter == null) return;
            actor.setNamedSpotter(target, bound);
            if (!before) {
                spotter.setSpotTargetId(Entity.NONE);
                spotter.setSpotting(false);
            }
        }
    }

    private static BuildingTarget structureAt(Game g, Entity actor, String[] v) {
        return new BuildingTarget(new Coords(Integer.parseInt(v[1]), Integer.parseInt(v[2])), g.getBoard(actor), Targetable.TYPE_BUILDING);
    }

    /** The order eq:x:y:secondary:twist:kind[:spotter]. The weapon has its load, rate and mode already. */
    static WeaponAttackAction equipmentHexShot(Game g, Entity actor, String value, int twist, boolean unitShots, java.util.Set<Integer> used, AmmoMounted bin) {
        String[] v = value.split(":", -1);
        require(on() && (v.length == 6 || v.length == 7 && v[5].equals("1")) && Integer.parseInt(v[4]) == twist
              && v[3].equals(unitShots ? "1" : "0")
              && (v[5].equals("0") || v[5].equals("1") || X6.mines(g) && (v[5].equals("5") || v[5].equals("4"))), "XHEX fields");
        int eq = Integer.parseInt(v[0]);
        var c = new Coords(Integer.parseInt(v[1]), Integer.parseInt(v[2]));
        var board = g.getBoard(actor);
        require(board.contains(c) && !c.equals(actor.getPosition()) && actor.getEquipment(eq) instanceof WeaponMounted w && BotWire.ready(w)
              && used.add(eq), "XHEX " + value);
        // An igniter attacks the hex to light it; MegaMek takes any other weapon only as clearing it.
        String why = "";
        boolean structure = v[5].equals("1");
        if (structure) {
            Hex h = board.getHex(c);
            require(board.getBuildingAt(c) != null && (h.containsTerrain(Terrains.BUILDING) || deck(h)),
                  "no structure for XHEX");
        }
        // A heat-only shot is not an ignition attempt (Core pp.56, 123).
        boolean clear = CoreRows.enabled() && !((WeaponMounted) actor.getEquipment(eq)).getType().hasFlag(WeaponType.F_FLAMER);
        int[] targets = switch (v[5]) {
            case "4" -> new int[]{Targetable.TYPE_MINEFIELD_CLEAR};
            case "5" -> new int[]{Targetable.TYPE_MINEFIELD_DELIVER};
            case "1" -> new int[]{Targetable.TYPE_BUILDING};
            default -> clear ? new int[]{Targetable.TYPE_HEX_CLEAR} : new int[]{Targetable.TYPE_HEX_IGNITE, Targetable.TYPE_HEX_CLEAR};
        };
        for (int type : targets) {
            Targetable target = type == Targetable.TYPE_MINEFIELD_CLEAR
                  ? new megamek.common.equipment.MinefieldTarget(c) : structure ? new BuildingTarget(c, board, type) : new HexTarget(c, actor.getBoardId(), type);
            var shot = new WeaponAttackAction(actor.getId(), type, target.getId(), eq);
            BotWire.nameBin(shot, bin);
            if (type == Targetable.TYPE_MINEFIELD_DELIVER && bin != null && X6.number(bin.getType()) == 35) {
                shot.setOtherAttackInfo(ConventionalMines.sensitivity(g,actor,c));
            }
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
        if (X6.localTurrets(m)) return 0;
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

        /** An Arrow IV's hex is the primary target, so every gun fires at a secondary one (Core pp.56, 64). */
        boolean arrowLeads() {
            return java.util.Arrays.stream(six.getOrDefault("a", "").split(",")).anyMatch(row -> row.endsWith(":0"));
        }

        /** The launches a=eq:x:y:spotter:second. MegaMek takes the first target in the forward arc for the primary one: those at
         *  a secondary target go behind the guns, in a second call. */
        int launches(Game game, Entity actor, List<EntityAction> commands, List<Integer> tn,
              java.util.Set<Integer> used, Map<Integer,AmmoMounted> bins, Map<Integer,AmmoMounted> links, boolean second) {
            if (!six.containsKey("a")) return 0;
            require(artilleryEnabled(), "artillery disabled");
            recall(game);
            int heat = 0;
            for (String row : six.get("a").split(",")) {
                var f = row.split(":", -1);
                require(f.length == 5 && (f[4].equals("0") || f[4].equals("1")), "Arrow order");
                if (f[4].equals("1") != second) continue;
                int eq = Integer.parseInt(f[0]), sid = Integer.parseInt(f[3]);
                var gun = actor.getWeapon(eq);
                require(gun != null && gun.getType() instanceof megamek.common.weapons.artillery.ArrowIV
                      && used.add(eq) && BotWire.ready(gun), "unusable Arrow mount");
                var pos = new Coords(Integer.parseInt(f[1]), Integer.parseInt(f[2]));
                require(game.getBoard(actor).contains(pos) && actor.getPosition().distance(pos) >= 7, "Arrow grid");
                var target = new HexTarget(pos, actor.getBoardId(), Targetable.TYPE_HEX_ARTILLERY);
                var bin = bins.get(eq);
                require(bin != null, "Arrow needs a bin");
                links.put(eq, gun.getLinkedAmmo());
                require(actor.loadWeapon(gun, bin), "invalid Arrow bin");
                var shot = new megamek.common.actions.ArtilleryAttackAction(actor.getId(), target.getTargetType(), target.getId(), eq, game);
                BotWire.nameBin(shot, bin);
                var spotter = game.getEntity(sid);
                int prior = BotWire.namedSpotter(actor, target);
                try {
                    if (sid >= 0) {
                        require(spotter != null && megamek.common.compute.Compute.canBeNamedSpotter(game, actor, spotter, target), "invalid Arrow spotter");
                        BotWire.setNamedSpotter(actor, target, sid);
                        commands.add(new megamek.common.actions.SpotAction(sid, target));
                    }
                    int n = shot.toHit(game).getValue();
                    require(n != megamek.common.rolls.TargetRoll.IMPOSSIBLE, "impossible Arrow");
                    if (second && !commands.isEmpty() && !actor.getCrew().hasDedicatedGunner() && !bin.isHomingAmmoInHomingMode()) n = secondary(actor, target, n);
                    commands.add(shot);
                    tn.add(n);
                    heat += gun.getCurrentHeat();
                } finally {
                    if (sid >= 0) BotWire.setNamedSpotter(actor, target, prior);
                }
            }
            return heat;
        }

        private final Map<Integer, Integer> turns = new LinkedHashMap<>();

        /** Turns the turret on this client; {@link #restore} puts it back. */
        void aimTurret(Entity actor) {
            only("kleqta");
            if (six.containsKey("t")) {
                require(X6.localTurrets(actor) && !six.containsKey("q"), "independent turret order");
                var locations = new HashMap<Integer, Integer>();
                for (var turn : perWeapon("t").entrySet()) {
                    int eq = turn.getKey(), offset = turn.getValue();
                    require(actor.getEquipment(eq) instanceof WeaponMounted, "invalid turret weapon");
                    var gun = (WeaponMounted) actor.getEquipment(eq);
                    require(gun.isMekTurretMounted() && offset >= 0 && offset < 6 && !X6.turretLocked(actor, gun),
                          "invalid or locked turret");
                    var previous = locations.put(gun.getLocation(), offset);
                    require(previous == null || previous == offset, "two facings for one turret");
                }
                // As in TurretFacingDialog, move all weapons in this mount, including an idle gun.
                for (var w : actor.getWeaponList()) {
                    var offset = locations.get(w.getLocation());
                    if (!w.isMekTurretMounted() || offset == null) continue;
                    int eq = actor.getEquipmentNum(w);
                    facings.put(eq, w.getFacing());
                    turns.put(eq, offset);
                    w.setFacing(offset);
                }
                return;
            }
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
            boolean rotary = find(mount, m -> m.matches("[2-6]-shot")) >= 0, bombast = mount.getType().hasFlag(WeaponType.F_BOMBAST_LASER),
                  pulses = X6.pulseModule(mount) != null;
            require((rate == null || rotary) && (level == null || bombast || pulses && level <= 2), "V6 rate or level of " + mount.getName());
            // Java keeps the last mode of these three, so it is always set. Ultra autocannons are main's own.
            if (!rotary && !bombast && !pulses) return;
            require(!rotary || (rate == null) == single, "a rotary gun without a rate");
            String want = pulses ? level != null && level == 2 ? "Pulse" : "" : rotary ? single ? "Single" : rate + "-shot" : "Damage " + (4 + 4 * (level == null ? 1 : level));
            int mode = find(mount, want::equals);
            if (pulses && mode < 0 && KitCapabilities.stability()) {
                // TacOps adjustable energy damage replaces both labels.
                // EnergyWeapon lists full power first, then lower settings.
                String prefix = want.isEmpty() ? "Damage " : "Pulse Damage ";
                mode = find(mount, name -> name.startsWith(prefix));
                if (mode >= 0) want = mount.getMode(mode).getName();
            }
            require(mode >= 0 && mount.pendingMode().equals(Mounted.MODE_NONE), "no mode " + want + " on " + mount.getName());
            original.putIfAbsent(eq, index(mount));
            require(mount.setMode(mode) && mount.curMode().getName().equals(want), want + " is not instant");
        }

        void restore(Entity actor) { facings.forEach((eq, f) -> actor.getEquipment(eq).setFacing(f)); }

        /** After the volley is accepted: the turret, and the weapons that charge instead of firing. */
        void send(Princess bot, Entity actor) {
            only("kleqta");
            for (var turn : turns.entrySet()) {
                if (actor.getEquipment(turn.getKey()).getFacing() != turn.getValue())
                    bot.sendMountFacingChange(actor.getId(), turn.getKey(), turn.getValue());
            }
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
            only("ucfwgeaj");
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

        // Core pp.53, 132–134. Climb mode selects the deck or the way
        // underneath. Toggle only when needed. The extra actions cost no
        // MP and do not consume letters of the deliberate-entry mask.
        private static void climb(MovePath path, int stand) {
            require(stand >= 0 && stand <= 4, "unknown surface");
            // 0525 selects ground entry regardless of climb mode and 0500
            // requires careful entry to consist of the single forward step.
            if (stand == 0 || stand == 1) return;
            boolean up = stand == 2 || stand == 3;
            if (path.getFinalClimbMode() != up) {
                path.addStep(up ? MoveStepType.CLIMB_MODE_ON : MoveStepType.CLIMB_MODE_OFF);
                require(path.getFinalClimbMode() == up, "climb mode rejected");
            }
        }

        void start(MovePath path, boolean entry, boolean jumping) {
            prepare(path);
            // A jump through the edge chooses the landing deck, not the
            // structure it flies over in the entry hex (pp.132, 224).
            if (jumping) {
                climb(path, number("j"));
            } else if (entry) {
                climb(path, number("e"));
                if (number("a") != 0) enter(path, false, true);
            }
        }

        // A walk-on DEPLOY step starts at the chosen surface. Climb mode
        // alone cannot put a Mek on a deck above its normal step height.
        int entryLevel(Entity actor, Hex hex) {
            if (KitCapabilities.stability() && number("e")==3 && hex.containsTerrain(Terrains.BRIDGE))
                return level(hex, Terrains.BRIDGE_ELEV);
            return actor.elevationOccupied(hex)-hex.getLevel();
        }

        void checkEntry(MovePath path) { checkFloor(path, number("e")); }

        void floor(MovePath path, int step) {
            String floors = six.get("g");
            if (floors != null) {
                require(step < floors.length(), "missing step surface");
                climb(path, floors.charAt(step) - '0');
            }
        }

        /** The same x,y can name two legal places. Never accept the wrong one. */
        void checkFloor(MovePath path, int stand) {
            if (stand == 0) return;
            Hex h = path.getGame().getBoard(path.getEntity()).getHex(path.getFinalCoords());
            int elevation = path.getFinalElevation();
            require(h != null && switch (stand) {
                case 1 -> h.containsTerrain(Terrains.BUILDING) && elevation == 0;
                case 2 -> h.containsTerrain(Terrains.BUILDING) && elevation == level(h, Terrains.BLDG_ELEV);
                case 3 -> h.containsTerrain(Terrains.BRIDGE) && elevation == level(h, Terrains.BRIDGE_ELEV);
                case 4 -> h.containsTerrain(Terrains.BRIDGE) && elevation < level(h, Terrains.BRIDGE_ELEV);
                default -> false;
            }, "route reached a different level");
        }

        // A raised span and the bottom of the water next to it can look
        // reachable on the flat search board but fail MoveStep's elevation check.
        boolean deckToWater(Game game, Entity actor, int x, int y) {
            var board = game.getBoard(actor);
            var end = board.getHex(x,y);
            if (end == null || !end.containsTerrain(Terrains.WATER) || end.containsTerrain(Terrains.ICE)) return false;
            var start = board.getHex(actor.getPosition());
            var floors = six.getOrDefault("g", "");
            return floors.contains("30") || floors.startsWith("0") && deck(start)
                  && actor.getElevation() == level(start, Terrains.BRIDGE_ELEV);
        }

        void checkStep(MovePath path, int step) {
            if (six.containsKey("g")) checkFloor(path, six.get("g").charAt(step) - '0');
        }

        void checkLanding(MovePath path) { checkFloor(path, number("j")); }

        /** Before step {@code k} of the route. */
        void beforeStep(MovePath path, int k) {
            if (!six.containsKey("f") && !six.containsKey("a")) return;
            long mask = Long.parseUnsignedLong(six.getOrDefault("f", "0"), 16);
            enter(path, false, k < Long.SIZE && (mask >>> k & 1) != 0);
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

    /** Core pp.77, 135. Name the hex, retain the limb, and have MegaMek
     * check reach and limb availability even for an automatic hit. */
    static megamek.common.actions.AbstractAttackAction structureBlow(Game game, Entity unit, String hex, String name) {
        require(on() && mek(unit) && hex.matches("[0-9]+,[0-9]+"), "building coordinates");
        var xy = hex.split(",");
        var at = new Coords(Integer.parseInt(xy[0]), Integer.parseInt(xy[1]));
        var board = game.getBoard(unit);
        require(unit.getPosition().distance(at) == 1 && board.contains(at) && board.getBuildingAt(at) != null
              && (board.getHex(at).containsTerrain(Terrains.BUILDING) || deck(board.getHex(at))),
              "no adjacent structure");
        var target = new BuildingTarget(at, board, Targetable.TYPE_BUILDING);
        int id = unit.getId(), type = target.getTargetType(), to = target.getId();
        var action = switch (name) {
            case "PunchLeft", "PunchRight", "PunchBoth" -> new PunchAttackAction(id, type, to,
                  name.equals("PunchLeft") ? PunchAttackAction.LEFT : name.equals("PunchRight") ? PunchAttackAction.RIGHT
                  : PunchAttackAction.BOTH);
            case "KickLeft", "KickRight", "MuleLeft", "MuleRight" -> new KickAttackAction(id, type, to, switch (name) {
                case "KickLeft" -> KickAttackAction.LEFT;
                case "KickRight" -> KickAttackAction.RIGHT;
                case "MuleLeft" -> KickAttackAction.LEFT_MULE;
                default -> KickAttackAction.RIGHT_MULE;
            });
            case "FoundClub", "WeaponLeft", "WeaponRight", "WeaponLeftOn", "WeaponRightOn" -> {
                boolean found = name.equals("FoundClub");
                int arm = name.startsWith("WeaponLeft") ? Mek.LOC_LEFT_ARM : Mek.LOC_RIGHT_ARM;
                var mount = unit.getClubs().stream().filter(c -> !c.isInoperable() && LeagueTreeClub.found(c) == found
                      && (found || c.getLocation() == arm)).findFirst().orElseThrow();
                var club = new ClubAttackAction(id, type, to, mount, megamek.common.ToHitData.HIT_NORMAL, false);
                setActive(club, name.endsWith("On"));
                yield club;
            }
            default -> throw new IllegalArgumentException("unsupported structure attack");
        };
        int tn;
        if (action instanceof PunchAttackAction punch) {
            tn = PunchAttackAction.toHit(game, id, target, punch.getArm() == PunchAttackAction.BOTH
                  ? PunchAttackAction.LEFT : punch.getArm(), false).getValue();
            if (punch.getArm() == PunchAttackAction.BOTH)
                require(validBlow(PunchAttackAction.toHit(game, id, target, PunchAttackAction.RIGHT, false).getValue()), "right arm");
        } else if (action instanceof KickAttackAction kick) {
            tn = KickAttackAction.toHit(game, id, target, kick.getLeg()).getValue();
        } else {
            tn = ((ClubAttackAction) action).toHit(game).getValue();
        }
        require(validBlow(tn), "building out of reach");
        return action;
    }

    private static boolean validBlow(int tn) {
        return tn <= 12 && tn != megamek.common.rolls.TargetRoll.CHECK_FALSE;
    }

    static String structureKind(megamek.common.actions.AbstractAttackAction hit) {
        if (hit instanceof PunchAttackAction punch) return switch (punch.getArm()) {
            case PunchAttackAction.LEFT -> "PunchLeft";
            case PunchAttackAction.RIGHT -> "PunchRight";
            case PunchAttackAction.BOTH -> "PunchBoth";
            default -> throw new IllegalArgumentException("building punch");
        };
        if (hit instanceof KickAttackAction kick) return switch (kick.getLeg()) {
            case KickAttackAction.LEFT -> "KickLeft";
            case KickAttackAction.RIGHT -> "KickRight";
            case KickAttackAction.LEFT_MULE -> "MuleLeft";
            case KickAttackAction.RIGHT_MULE -> "MuleRight";
            default -> throw new IllegalArgumentException("building kick");
        };
        if (hit instanceof ClubAttackAction club) {
            if (LeagueTreeClub.found(club.getClub())) return "FoundClub";
            return (club.getClub().getLocation() == Mek.LOC_LEFT_ARM ? "WeaponLeft" : "WeaponRight") + activeSuffix(club);
        }
        throw new IllegalArgumentException("building attack");
    }

    /** A quad kicks forward with its front legs, which stand in the arm locations. */
    static int kickFrom(Entity m, boolean left) {
        return m.entityIsQuad() ? left ? Mek.LOC_LEFT_ARM : Mek.LOC_RIGHT_ARM : left ? Mek.LOC_LEFT_LEG : Mek.LOC_RIGHT_LEG;
    }

    static KickAttackAction muleKick(Game g, Entity m, Entity target, boolean left) {
        int leg = left ? KickAttackAction.LEFT_MULE : KickAttackAction.RIGHT_MULE;
        int n = KickAttackAction.toHit(g, m.getId(), target, leg).getValue();
        require(on() && m.entityIsQuad() && !limbBarred(m, left ? Mek.LOC_LEFT_LEG : Mek.LOC_RIGHT_LEG)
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

    private static final String ROUTE = "(H|[FBLRQWXZ]+|S[FBLRQWXZ]*|J[FLR]*|JK[FBQWXZ]+)?(P|[CD]\\d+)?";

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
            case 'K' -> MoveStepType.JUMP_MEK_MECHANICAL_BOOSTER;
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

    static boolean limbBarred(Entity m, int loc) {
        // Core p.200 leaves the limb free when only TAG fired, including a quad's front leg.
        return on() ? m.isBarredByFiring(loc) : m.weaponFiredFrom(loc);
    }

    static Entity anchor(Game g, int owner, boolean start) {
        return g.getEntitiesVector().stream().filter(e -> e.getOwnerId() == owner && MixedUnits.commanded(e) && !e.isOffBoard()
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
        b.append(Sides.seat(g, g.getEntitiesVector().stream().filter(e -> e.getOwnerId() == anchor.getOwnerId() && MixedUnits.commanded(e)).map(Entity::getId).toList()));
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
        if (FieldOrders.large(bot.getGame())) {
            WindowOrders.step(bot,name);
            return;
        }
        if (WindowOrders.reservesOnly(bot.getGame())) return;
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
            if (Guests.is(m)) continue;
            var pilot = Game.rulesManager.getRulesPilot();
            if (pilot.isEquipmentSwitchBlockedByCrew(m)) continue;
            for (String q : f[k].substring(colon + 1).split(";")) {
                if (q.equals("swap1=0") || q.equals("swap1=1")) {
                    // As in PilotPanel, queue before END preparation consumes the request.
                    require(CoreRows.enabled() && name.equals("Heat"), "console exchange timing");
                    if (CoreRows.schedule(m, q.endsWith("1"))) bot.sendUpdateEntity(m);
                } else {
                    order(bot, name.equals("Start"), m, q);
                }
            }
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
            case 'n' -> {
                require(X6.c3(m.getGame()) && (v == 0 || v == 1), "C3 power");
                String[] p = what.split("[.]");
                var slot = m.getCritical(X6.LOC[Integer.parseInt(p[0])], Integer.parseInt(p[1]));
                require(slot != null && slot.getMount() != null && computer(slot.getMount()) != 0, "C3 slot");
                power(bot, initial, m, slot.getMount(), v != 0);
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

    /** Compare the native Mek order with direct TAG opportunities outside its roster.
     * The server validates each arc and target type. Keep the native posture on a tie. */
    private static Order otherTag(Game g, Entity m, Vector<EntityAction> original, boolean field) {
        if (!field && (!payloads() || !arrowGame(g))) return new Order(m.getId(), original);
        boolean homing = g.getEntitiesVector().stream().anyMatch(u -> !m.isEnemyOf(u) && hasArrow(u)
              && u.getAmmo().stream().anyMatch(bin -> bin.getUsableShotsLeft() > 0 && bin.isHomingAmmoInHomingMode()))
              || Collections.list(g.getArtilleryAttacks()).stream().anyMatch(a -> "homing".equals(flight(a, "coreLoad")));
        if (!field && !homing) return new Order(m.getId(), original);
        var options = new ArrayList<Targetable>();
        var board = g.getBoard(m);
        for (var u : g.getEntitiesVector()) {
            if (!m.isEnemyOf(u) || u.isOffBoard() || !u.isDeployed() || u.getPosition() == null
                  || u.getBoardId() != m.getBoardId()) continue;
            if (field || !(u instanceof Mek)) options.add(u);
            if (board.getBuildingAt(u.getPosition()) != null) {
                options.add(new BuildingTarget(u.getPosition(), board, Targetable.TYPE_BLDG_TAG));
            }
        }
        if (options.isEmpty()) return new Order(m.getId(), original);
        // Even setting the original facing stamps OFFBOARD as the twist phase.
        // A previously committed targeting posture must remain locked.
        boolean locked = m.getAlreadyTwisted();
        int facing = m.getSecondaryFacing();
        double best = 0;
        var chosen = original;
        try {
            for (var action : original) {
                if (action instanceof FlipArmsAction) return new Order(m.getId(), original);
                if (action instanceof TorsoTwistAction twist) m.setSecondaryFacing(twist.getFacing(), false);
                if (action instanceof WeaponAttackAction shot) best += tagValue(g,m,shot);
            }
            for (int offset : new int[] {0, -1, 1}) {
                int next = Math.floorMod(m.getFacing() + offset, 6);
                if (offset != 0 && !m.isValidSecondaryFacing(next)) continue;
                m.setSecondaryFacing(next, false);
                for (var gun : m.getWeaponList()) {
                    if (!gun.getType().hasFlag(WeaponType.F_TAG) || !BotWire.ready(gun)) continue;
                    for (var t : options) {
                        var shot = new WeaponAttackAction(m.getId(),t.getTargetType(),t.getId(),m.getEquipmentNum(gun));
                        double value = tagValue(g,m,shot);
                        if (value > best) {
                            best = value;
                            chosen = new Vector<>();
                            if (offset != 0) chosen.add(new TorsoTwistAction(m.getId(), next));
                            chosen.add(shot);
                        }
                    }
                }
            }
        } finally {
            if (!locked) {
                m.setSecondaryFacing(facing, false);
                m.setAlreadyTwisted(false);
            }
        }
        return new Order(m.getId(), chosen);
    }

    private static double tagValue(Game g, Entity m, WeaponAttackAction shot) {
        int tn = shot.toHit(g).getValue();
        if (tn > 12 || tn == megamek.common.rolls.TargetRoll.CHECK_FALSE) return 0;
        var t = shot.getTarget(g);
        int ways = 0;
        for (int roll = Math.max(2,tn); roll <= 12; roll++) ways += 6 - Math.abs(7-roll);
        double strength = t instanceof Entity u ? (1.0 + BotWire.battleValue(u)) / (20 + Math.max(0,u.getTotalArmor()))
              : buildingLock(g,t,m.getOwner()) / 120.0;
        return ways * strength;
    }

    // During simultaneous targeting another player may finish first.
    // Both selection and validation belong to this seat's OFFBOARD turn.
    private static GameTurn tagTurn(Princess bot) {
        return KitCapabilities.stability() ? bot.getMyTurn() : bot.getGame().getTurn();
    }

    /** The order of this TAG turn. */
    static Order tag(Princess bot) throws Exception {
        Game g = bot.getGame();
        var turn = tagTurn(bot);
        var pool = bot.getEntitiesOwned().stream().filter(e -> turn != null && turn.isValid(e.getOwnerId(), e, g) && !e.isDone()
              && MixedUnits.commanded(e) && e.isDeployed() && !e.isOffBoard()).sorted(Comparator.comparingInt(Entity::getId)).toList();
        if (pool.isEmpty() && MixedUnits.active(g)) return null;  // the turn of another unit
        require(!pool.isEmpty(), "empty TAG pool");
        // TAG's compact request needs a live enemy Mek. The live scorer
        // can still designate a vehicle or a building after the last one falls.
        if (FieldOrders.large(g) || KitCapabilities.stability() && !MixedUnits.enemyMek(g,pool.getFirst())) {
            var actor = pool.stream().filter(e -> e.getWeaponList().stream().anyMatch(w ->
                  w.getType().hasFlag(WeaponType.F_TAG) && BotWire.ready(w))).findFirst().orElse(pool.getFirst());
            var order = otherTag(g, actor, new Vector<>(), true);
            require(tagTurn(bot) == turn && g.getEntity(actor.getId()) == actor && turn.isValid(actor.getOwnerId(), actor, g),
                  "stale TAG turn");
            return order;
        }
        var rows = new StringBuilder("POOL");
        for (var e : pool) rows.append('\t').append(e.getId());
        rows.append('\n').append(tags(g, pool.getFirst()));
        String reply = ask(bot, pool.getFirst(), "TAG", rows.toString(), true);
        require(tagTurn(bot) == turn, "stale TAG turn");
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
        return otherTag(g,m,actions,false);
    }

    /** TAGD id twist flipped places target: the TAG turns declared so far, in order. */
    private static String tags(Game g, Entity actor) {
        var twist = new LinkedHashMap<Integer, Integer>();
        var flip = new HashMap<Integer, Boolean>();
        var places = new HashMap<Integer, StringJoiner>();
        var target = new HashMap<Integer, Integer>();
        for (var action : Collections.list(g.getActions())) {
            Entity m = g.getEntity(action.getEntityId());
            if (Guests.is(m) || !MixedUnits.publicMek(g, m, actor)) continue;
            if (payloads() && action instanceof WeaponAttackAction prior && prior.getTargetType() != Targetable.TYPE_ENTITY) continue;
            if (MixedUnits.active(g) && action instanceof WeaponAttackAction shot
                  && !MixedUnits.publicMek(g, g.getEntity(shot.getTargetId()), actor)) continue;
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
