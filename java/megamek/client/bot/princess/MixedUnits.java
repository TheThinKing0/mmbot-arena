package megamek.client.bot.princess;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Vector;
import java.util.WeakHashMap;

import megamek.client.bot.PhysicalOption;
import megamek.common.actions.BrushOffAttackAction;
import megamek.common.actions.EntityAction;
import megamek.common.actions.KickAttackAction;
import megamek.common.actions.PunchAttackAction;
import megamek.common.actions.WeaponAttackAction;
import megamek.common.compute.Compute;
import megamek.common.game.Game;
import megamek.common.game.GameTurn;
import megamek.common.turns.SpecificEntityTurn;
import megamek.common.units.EjectedCrew;
import megamek.common.units.Entity;
import megamek.common.units.EntityClassTurn;
import megamek.common.units.Mek;

/** Project a mixed game onto the existing Mek search. Never change Game, the real turn vector or entity.done. */
final class MixedUnits {
    private MixedUnits() {}

    /** On for everyone. `false` hands a game with other units to PrincessFixed as release 0.1.4 did, for its old replays. */
    static boolean active(Game game) {
        return !"false".equals(System.getProperty("megamek.bots.mixedUnits")) && mixedRoster(game);
    }

    static boolean mixedRoster(Game game) {
        return game != null && (game.getEntitiesVector().stream().anyMatch(MixedUnits::noMek)
              || game.getOutOfGameEntitiesVector().stream().anyMatch(MixedUnits::noMek) || Guests.any(game));
    }

    private static boolean noMek(Entity unit) {
        return !(unit instanceof Mek || unit instanceof EjectedCrew);
    }

    /** A Mek that the bot programs command. Princess Fixed plays every other unit of theirs. */
    static boolean commanded(Entity unit) {
        return unit instanceof Mek && !Guests.is(unit);
    }

    /** A unit that the bot programs are told of as a Mek at present. */
    static boolean roster(Entity unit) {
        return unit instanceof Mek && (!Guests.is(unit) || Guests.described(unit));
    }

    static boolean otherUnit(Entity unit) {
        return !roster(unit) && !(unit instanceof EjectedCrew);
    }

    static List<Entity> actors(UnifiedNativeBot bot, GameTurn turn) {
        if (turn == null) return List.of();
        var game = bot.getGame();
        return bot.getEntitiesOwned().stream()
              .filter(unit -> commanded(unit) && live(unit) && MixedTurns.available(game, unit) && !bot.isRefusedThisPhase(unit)
                    && turn.isValid(unit.getOwnerId(), unit, game))
              .sorted(java.util.Comparator.comparingInt(Entity::getId)).toList();
    }

    static boolean live(Entity e) {
        return !e.isOffBoard() && !e.isDestroyed() && !e.isDoomed() && !e.isTransported()
              && (e.getCrew() == null || !e.getCrew().isDead());
    }

    static boolean liveMek(Game game, int player) {
        return game.getEntitiesVector().stream().anyMatch(unit -> commanded(unit) && unit.getOwnerId() == player && live(unit));
    }

    static boolean onMap(Game g, Entity e, Entity actor) {
        return live(e) && e.isDeployed() && e.getBoardId() == actor.getBoardId()
              && e.getPosition() != null && g.getBoard(actor).contains(e.getPosition());
    }

    static boolean enemyMek(Game g, Entity actor) {
        return g.getEntitiesVector().stream().anyMatch(e -> roster(e) && e.isEnemyOf(actor) && onMap(g, e, actor));
    }

    static boolean visible(Game game, Entity unit, Entity actor) {
        return !unit.isHidden() && !unit.isTransported() && unit.isDeployed() && unit.getPosition() != null
              && unit.getBoardId() == actor.getBoardId() && !unit.isOffBoard() && game.getBoard(actor).contains(unit.getPosition())
              && !game.getOptions().booleanOption(megamek.common.options.OptionsConstants.ADVANCED_DOUBLE_BLIND);
    }

    static boolean publicMek(Game game, Entity unit, Entity actor) {
        return roster(unit) && (!active(game) || !unit.isEnemyOf(actor) || visible(game, unit, actor));
    }

    static void contacts(StringBuilder out, Game g, Entity actor, String kind, List<Entity> units) {
        contacts(out, g, actor, kind, units, false);
    }

    static void contacts(StringBuilder out, Game g, Entity actor, String kind, List<Entity> units, boolean recording) {
        // The fitted graph score has no contact terms. Keep the snapshot to its Mek roster.
        if (kind.equals("SCORE") || !active(g)) return;
        out.append("MIXED_GAME\t1\n");
        // A blast harms whoever stands in it, so the program sees the others when one of our Meks has artillery.
        if (kind.equals("FIRE") && TargetMenu.described(g, actor) && units.stream().anyMatch(e -> !e.isEnemyOf(actor)
              && (Wire6.artillery(e) || Wire6.hasArrow(e) || Wire6.bridgesOn() && g.getBoard(actor).containsBridges()))) {
            if (!recording) TargetMenu.requireCapability();
            out.append(TargetMenu.sheets(g, actor, recording));
        }
        // The negotiated ground snapshot already has these units in UNITS, outside its Mek projection.
        if (kind.equals("FIRE") || kind.equals("PHYS") || kind.equals("GROUND")) return;
        boolean sheets = (kind.equals("MOVE") || kind.equals("ACT")) && TargetMenu.described(g, actor);
        if (sheets) {
            if (!recording) TargetMenu.requireCapability();
            out.append(TargetMenu.sheets(g, actor, recording));
            TargetMenu.threats(out, g, actor);
            if (SquadOrders.beside(g, actor.getOwnerId())) out.append("BAESCORT1\n");
            if (!FieldOrders.enabled()) return;
        }
        for (var e : units) {
            if (sheets && otherUnit(e) && visible(g, e, actor) && TargetMenu.hasSheet(e)) continue;
            if (!otherUnit(e) || !live(e) || g.getEntity(e.getId()) != e || !visible(g, e, actor)
                  || e.getSwarmTargetId() != Entity.NONE) continue;
            var at = e.getPosition();
            // One level up a helicopter still stands in the way of a Mek, which is two levels tall. An AirMek does at any height: no two
            // Meks share a hex (Compute.stackingViolation).
            boolean blocks = !e.isAirborne() && (e instanceof Mek || !e.isAirborneVTOLorWIGE() || e.getElevation() < 2);
            out.append("CONTACT\t3\t").append(e.isEnemyOf(actor) ? 1 : 0).append('\t')
                  .append(at.getX()).append('\t').append(at.getY()).append('\t').append(blocks ? 1 : 0)
                  .append('\t').append(e.isEnemyOf(actor) ? MixedFire.battery(e) : "-")
                  .append('\t').append(Math.max(0, e.getTotalArmor()) + Math.max(0, e.getTotalInternal())).append('\n');
        }
    }

    static ArrayList<EntityAction> ordinaryActions(Game game) {
        var actions = java.util.Collections.list(game.getActions());
        if (active(game)) actions.removeIf(MixedUnits::reaction);
        return actions;
    }

    static boolean reaction(EntityAction action) {
        return action instanceof megamek.common.actions.TriggerAPPodAction
              || action instanceof megamek.common.actions.TriggerBPodAction;
    }

    // Non-empty public volleys identify the actor exactly. Empty enemy turns are anonymous.
    private record Echoes(int round, Object reports, HashMap<Integer, Boolean> meks) {}
    private static final WeakHashMap<Game, Echoes> firing = new WeakHashMap<>();

    static synchronized void release(Game game) {
        firing.remove(game);
    }

    static synchronized void observe(Game g, List<? extends EntityAction> batch) {
        if (batch.isEmpty() || MixedTurns.special(g.getTurn())) return;
        var actor = g.getEntity(batch.getFirst().getEntityId());
        if (actor == null || g.getTurn() == null || g.getTurn().playerId() != actor.getOwnerId()) return;
        var echoes = firing.get(g);
        if (echoes == null || echoes.round() != g.getCurrentRound() || echoes.reports() != g.getAllReports()) {
            echoes = new Echoes(g.getCurrentRound(), g.getAllReports(), new HashMap<>());
            firing.put(g, echoes);
        }
        echoes.meks().put(g.getTurnIndex(), roster(actor));
    }

    private static synchronized Boolean observed(Game g, int index) {
        var echoes = firing.get(g);
        return echoes != null && echoes.round() == g.getCurrentRound() && echoes.reports() == g.getAllReports() ? echoes.meks().get(index) : null;
    }

    /** Keep only as many slots per player as there are Meks. A named slot belongs to that unit.
     * Future free choices are estimates (Meks first). Make a fresh projection on every server turn. */
    static Sides.Turns turns(Game g) {
        var turn = g.getTurn();
        Entity actor = turn == null ? null : g.getEntitiesVector().stream()
              .filter(e -> roster(e) && !e.isDone() && turn.isValid(e.getOwnerId(), e, g)
                    && MixedTurns.available(g, e)).findFirst().orElse(null);
        return turns(g, actor);
    }

    private static Sides.Turns turns(Game g, Entity actor) {
        var past = new HashMap<Integer, Integer>();
        var phase = g.getPhase();
        for (var e : g.getEntitiesVector()) {
            if (!roster(e) || !live(e) || actor != null && !publicMek(g, e, actor)) continue;
            boolean takes = phase.isDeployment() ? DeployWire.placing(g, e)
                  : phase.isMovement() ? !e.isImmobile() && (BotWire.waiting(g, e) || e.isDeployed() && e.getPosition() != null)
                  : e.isEligibleFor(phase) && !e.isShutDown() && !e.getCrew().isUnconscious();
            if (takes && e.isDone()) past.merge(e.getOwnerId(), 1, Integer::sum);
        }
        var turns = g.getTurnsList();
        int current = g.getTurnIndex();
        var keep = new boolean[turns.size()];
        MixedTurns.future(g, actor, keep);
        // Resolve known earlier turns before assigning anonymous empty declarations.
        for (boolean named : new boolean[] {true, false}) {
            for (int i = 0; i < current; i++) {
                var t = turns.get(i);
                if (MixedTurns.special(t)) continue;
                if (t instanceof EntityClassTurn byClass && !byClass.isValidClass(EntityClassTurn.CLASS_MEK)) continue;
                Boolean echo = phase.isFiring() && i < current ? observed(g, i) : null;
                if (Boolean.FALSE.equals(echo) || (echo != null || t instanceof SpecificEntityTurn) != named) continue;
                if (t instanceof SpecificEntityTurn one && !roster(g.getEntity(one.getEntityNum()))) continue;
                if (past.getOrDefault(t.playerId(), 0) <= 0) continue;
                keep[i] = true;
                past.merge(t.playerId(), -1, Integer::sum);
            }
        }
        var ids = new ArrayList<Integer>();
        int index = 0;
        for (int i = 0; i < turns.size(); i++) {
            if (keep[i]) {
                if (i < current) index++;
                ids.add(turns.get(i).playerId());
            }
        }
        if (current < 0 || current >= keep.length || !keep[current]) throw new IllegalArgumentException("no current Mek slot");
        return new Sides.Turns(ids, index);
    }

    static String slots(Game g, Entity actor) {
        var turns = turns(g, actor);
        var row = new StringBuilder("SLOTS");
        for (int p : turns.players().subList(turns.index() + 1, turns.players().size())) row.append('\t').append(Sides.of(g, p, actor));
        return row.length() == 5 ? "" : row.append('\n').toString();
    }

    /** The row that lets the bot program give this turn to `other`, a unit of ours that is no Mek: the sides of the Meks' later turns
     *  with our Meks next, and with our Meks last. Empty if there is no such choice. */
    static String waits(Game g, Entity mek, Entity other) {
        if (!active(g) || other == null || commanded(other) || !enemyMek(g, mek) || !MixedTurns.available(g, other)) return "";
        // A guest on its legs takes a Mek's turn: only who goes first is open. An immobile one has no part in the programs' order.
        if (roster(other)) return other.isImmobile() || !other.isDeployed() ? "" : "WAITS\t" + other.getId() + "\n";
        if (!TargetMenu.described(g, mek)) return "";
        String now = later(g, mek, mek, MixedTurns.When.EARLY);
        String next = later(g, mek, other, MixedTurns.When.EARLY), last = later(g, mek, other, MixedTurns.When.LATE);
        // Never at the price of a Mek's turn. The present one is not in `now`.
        long meks = now.chars().filter(c -> c == '0').count() + 1;
        for (String way : List.of(next, last)) if (way.chars().filter(c -> c == '0').count() != meks) return "";
        return "WAITS\t" + other.getId() + "\t" + next + "\t" + last + "\n";
    }

    private static String later(Game g, Entity mek, Entity actor, MixedTurns.When own) {
        var keep = new boolean[g.getTurnsList().size()];
        MixedTurns.future(g, actor, mek, own, keep);
        var out = new StringBuilder();
        for (int i = g.getTurnIndex() + 1; i < keep.length; i++) {
            if (keep[i]) out.append(Sides.of(g, g.getTurnsList().get(i).playerId(), mek));
        }
        return out.toString();
    }

    /** Whether the Physical Attack Phase is planned turn by turn from the position, without the history that a game of Meks keeps.
     *  An echo of a unit that is no Mek has no place in that history, and whether one will act can change within the phase. */
    static boolean physicalMenu(Game g) {
        return active(g) || FieldOrders.attackMenu(g) || WindowOrders.reservesOnly(g);
    }

    // Ask the normal physical planner about the actors with a legal Mek opponent.
    // A Mek whose only target is a vehicle must not enter the Mek-only actor pool.
    static boolean mekOpponent(Game game, Entity actor) {
        return game.getEntitiesVector().stream().anyMatch(target -> roster(target)
              && actor.isEnemyOf(target) && onMap(game, target, actor) && target.isTargetable()
              && actor.getPosition().distance(target.getPosition()) == 1
              && Compute.canPhysicalTarget(game, actor.getId(), target));
    }

    /** One posture per volley. Value 4 means arm reversal, never four hexsides. */
    record Offer(int target, int damage, int tn, int heat, int ammo, int used, int stock, EntityAction action, int twist,
          int special) {
        Offer(int target, int damage, int tn, int heat, int ammo, int used, int stock, EntityAction action) {
            this(target, damage, tn, heat, ammo, used, stock, action, 0, 0);
        }

        String row() {
            return target + "\t" + damage + "\t" + tn + "\t" + heat + "\t" + ammo + "\t" + used + "\t" + stock + "\n";
        }
    }
    static void add(List<Offer> options, Entity t, double damage, int tn, int heat, EntityAction action) {
        if (tn <= 12 && tn != megamek.common.rolls.TargetRoll.CHECK_FALSE && damage > 0) {
            options.add(new Offer(t.getId(), (int) Math.round(100 * damage), Math.max(2, tn), Math.max(0, heat),
                  Entity.NONE, 0, 0, action));
        }
    }

    private static String identity(Offer offer) {
        if (offer.action() instanceof WeaponAttackAction w) return "W" + w.getWeaponId() + "/" + w.getAmmoId() + "/" + offer.twist() + "/" + w.getTargetType() + "/" + w.getTargetId();
        if (offer.action() instanceof megamek.common.actions.ClubAttackAction club) return "C" + club.getClub().getEquipmentNum();
        if (offer.action() instanceof megamek.common.actions.PushAttackAction) return "U0";
        if (offer.action() instanceof KickAttackAction kick) return "K" + kick.getLeg();
        if (offer.action() instanceof BrushOffAttackAction brush) return "B" + brush.getArm();
        return "P" + ((PunchAttackAction)offer.action()).getArm();
    }

    private static String row(Game view, Entity actor, Offer offer) {
        if (!(offer.action() instanceof WeaponAttackAction shot)) return offer.row();
        var target = view.getEntity(offer.target());
        var gun = (megamek.common.equipment.WeaponMounted)actor.getEquipment(shot.getWeaponId());
        int strength = target.getWeaponList().stream().mapToInt(MixedFire::designDamage).sum();
        int hp = Math.max(1, target.getTotalInternal() + Math.max(0, target.getTotalArmor()));
        return offer.row().stripTrailing() + "\t" + MixedFire.supportArm(actor, gun) + "\t" + hp + "\t" + strength
              + (offer.twist() == LeagueArmReversal.WIRE_VALUE ? "\t4" : "") + "\n";
    }

    static int kickDamage(Entity actor, int leg, Entity target) {
        return KickAttackAction.getDamageFor(actor, leg, target);
    }

    static int punchDamage(Entity actor, int arm, Entity target) {
        return PunchAttackAction.getDamageFor(actor, arm, target, false);
    }

    static List<Offer> options(Game g, Entity a, boolean physical) {
        return options(g, a, physical, ignored -> {});
    }

    private static List<Offer> options(Game g, Entity a, boolean physical, java.util.function.Consumer<String> note) {
        return options(g, a, physical, note, false);
    }

    // A window may name a second bin of the same round, or a legal turn
    // omitted by the short menu. Reopen the full set only on demand.
    static List<Offer> windowLoads(Game g, Entity a) {
        return options(g, a, false, ignored -> {}, true);
    }

    private static List<Offer> options(Game g, Entity a, boolean physical, java.util.function.Consumer<String> note,
                                       boolean allBins) {
        var out = new ArrayList<Offer>();
        if (a instanceof megamek.common.units.Tank tank && (tank.getStunnedTurns() > 0 || tank.hasCrashedThisTurn()
              || tank.isShutDown() || !tank.getCrew().isActive() || tank.isCharging())) return out;
        int bearing = GroundVehicles.commands(a) ? a.getSecondaryFacing() : a.getFacing();
        boolean targets = !WindowOrders.fighter(a) && (TargetMenu.enabled(g, a) || GroundVehicles.commands(a) && TargetMenu.described(g, a));
        boolean meks = enemyMek(g, a);
        int id = a.getId();
        for (var t : g.getEntitiesVector()) {
            if (!t.isEnemyOf(a) || !visible(g, t, a) || !onMap(g, t, a)) continue;
            // Check the rider in this phase's view. MegaMek's same-hex building
            // exemption returns before its normal ban on shooting a swarmer.
            // A leg attack or a declared swarm alone does not create a link.
            if (t.getSwarmTargetId() != Entity.NONE) {
                if (physical && t.getSwarmTargetId() == id && a.getSwarmAttackerId() == t.getId()) {
                    TargetMenu.brushOff(out, a, t);
                } else {
                    note.accept("skipped attached target " + t.getId());
                }
                continue;
            }
            if (!t.isTargetable() || targets && t instanceof EjectedCrew) continue;
            if (targets && TargetMenu.side(t, a) == 0
                  && !(FieldOrders.enabled() && otherUnit(t) && !TargetMenu.hasSheet(t))) {
                note.accept("skipped unsupported side for target " + t.getId());
                continue;
            }
            if (physical) {
                if (a.getPosition().distance(t.getPosition()) > 1) continue;
                if (WindowOrders.enabled(g) && FieldOrders.attackMenu(g)) WindowOrders.strikes(g,a,t,out);
                for (int leg : new int[] {KickAttackAction.LEFT, KickAttackAction.RIGHT}) {
                    int tn = KickAttackAction.toHit(g, id, t, leg).getValue();
                    if (tn <= 12) add(out, t, kickDamage(a, leg, t), tn, 0,
                          new KickAttackAction(id, t.getId(), leg));
                }
                for (int arm : new int[] {PunchAttackAction.LEFT, PunchAttackAction.RIGHT}) {
                    int tn = PunchAttackAction.toHit(g, id, t, arm, false).getValue();
                    if (tn <= 12) add(out, t, punchDamage(a, arm, t), tn, 0,
                          new PunchAttackAction(id, t.getId(), arm));
                }
            } else for (int twist : twists(a, targets || allBins)) {
                boolean flip = twist == LeagueArmReversal.WIRE_VALUE;
                if (!flip && twist != 0) a.setSecondaryFacing(Math.floorMod(bearing + twist, 6), false);
                try (var preview = flip ? reverse(a, new ArrayList<>()) : null) {
                // With an enemy Mek about, the program's own planner of volleys orders the missiles, at the others' hexes too.
                if (targets && !meks || GroundVehicles.fires(a)) launches(out, g, a, t, twist);
                for (var w : a.getWeaponList()) {
                    if (GroundVehicles.fires(a) && GroundVehicles.piece(w)) continue;
                    if (!BotWire.ready(w) || !BotWire.declarable(w) || w.curMode().isIndirect()) continue;
                    var linked = w.getLinkedAmmo();
                    try {
                        for (var bin : targets || allBins ? loads(a, w, allBins) : java.util.Collections.singletonList(linked)) {
                            // The number to hit and the range follow the load in the gun.
                            if (bin != linked && !a.loadWeapon(w, bin)) continue;
                            var shot = new WeaponAttackAction(id, t.getId(), a.getEquipmentNum(w));
                            if (bin != null) BotWire.nameBin(shot, bin);
                            int tn = shot.toHit(g).getValue();
                            if (tn > 12 || tn == megamek.common.rolls.TargetRoll.CHECK_FALSE) continue;
                            double damage = MixedFire.expected(g, shot, w, t);
                            int used = bin == null ? 0 : w.getCurrentShots() * w.getNWeapons();
                            int stock = bin == null ? 0 : bin.getUsableShotsLeft();
                            if (damage > 0 && stock >= used) {
                                out.add(new Offer(t.getId(), (int) Math.round(100 * damage), Math.max(2, tn), GroundVehicles.commands(a) ? 0 : Math.max(0, w.getCurrentHeat()),
                                      shot.getAmmoId(), used, stock, shot, twist, MixedFire.special(shot, w, t)));
                            }
                        }
                    } finally {
                        if (linked != null && w.getLinkedAmmo() != linked) w.setLinked(linked);
                    }
                }
                } finally {
                    if (!flip && twist != 0) a.setSecondaryFacing(bearing, false);
                }
            }
        }
        return out;
    }

    /** A standard full-size piece uses MegaMek's direct-fire band (7 to 17). Core has no separate rule for a piece on a unit.
     *  Standard Arrow IV missiles at the hex of `t`, in sight and seven hexes away or more (Core pp.190-191). From eighteen hexes on they land
     *  after the target has moved: only for one that cannot. A successful friendly TAG can guide a homing missile. */
    private static void launches(List<Offer> out, Game g, Entity a, Entity t, int twist) {
        int away = a.getPosition().distance(t.getPosition());
        boolean carrier = GroundVehicles.fires(a);
        boolean arrow = !carrier && Wire6.hasArrow(a) && !otherUnit(a);
        if (!arrow && !carrier || away < 7 || away >= 18 && (carrier || !t.isImmobile() && t.getWalkMP() + t.getJumpMP() > 0)) return;
        var hex = new megamek.common.HexTarget(t.getPosition(), a.getBoardId(), megamek.common.units.Targetable.TYPE_HEX_ARTILLERY);
        for (var w : a.getWeaponList()) {
            if (!BotWire.ready(w) || !(carrier ? GroundVehicles.piece(w)
                  : w.getType() instanceof megamek.common.weapons.artillery.ArrowIV)) continue;
            var linked = w.getLinkedAmmo();
            try {
                for (var bin : loads(a, w, false)) {
                    if (bin == null || bin.getUsableShotsLeft() < 1) continue;
                    boolean home = Wire6.payloads() && bin.isHomingAmmoInHomingMode() && g.getTagInfo().stream().anyMatch(tag ->
                          !tag.missed && tag.target instanceof Entity u && u.getId() == t.getId()
                          && g.getEntityFromAllSources(tag.attackerId) != null && !a.isEnemyOf(g.getEntityFromAllSources(tag.attackerId)));
                    if (!home && !bin.getType().getMunitionType().contains(megamek.common.equipment.AmmoType.Munitions.M_STANDARD)
                          || bin != linked && !a.loadWeapon(w, bin)) continue;
                    // Keep the ground hex available too. A legal flak declaration
                    // bursts at the VTOL's level and has its own number to hit.
                    if (carrier && t instanceof megamek.common.units.VTOL && Compute.isFlakAttack(a,t)
                          && bin.getType().countsAsFlak() && bin.getType().getMunitionType().contains(
                                megamek.common.equipment.AmmoType.Munitions.M_STANDARD)) {
                        var flak = new megamek.common.actions.ArtilleryAttackAction(a.getId(), t.getTargetType(),
                              t.getId(), a.getEquipmentNum(w), g);
                        BotWire.nameBin(flak, bin);
                        int roll = flak.toHit(g).getValue();
                        if (roll <= 12 && roll != megamek.common.rolls.TargetRoll.CHECK_FALSE) {
                            double worth = MixedFire.blast(g, w, t.getPosition(), t.getElevation(), true);
                            if (worth > 0) out.add(new Offer(t.getId(), (int) Math.round(100 * worth), Math.max(2, roll),
                                  GroundVehicles.commands(a) ? 0 : Math.max(0, w.getCurrentHeat()),
                                  flak.getAmmoId(), 1, bin.getUsableShotsLeft(), flak, twist, 0));
                        }
                    }
                    var shot = new megamek.common.actions.ArtilleryAttackAction(a.getId(), hex.getTargetType(), hex.getId(), a.getEquipmentNum(w), g);
                    BotWire.nameBin(shot, bin);
                    int tn = shot.toHit(g).getValue();
                    if (tn > 12 || tn == megamek.common.rolls.TargetRoll.CHECK_FALSE) continue;
                    double damage = home ? 20.0 : MixedFire.blast(g, w, t.getPosition());
                    if (damage > 0) out.add(new Offer(t.getId(), (int) Math.round(100 * damage), Math.max(2, tn), GroundVehicles.commands(a) ? 0 : Math.max(0, w.getCurrentHeat()),
                          shot.getAmmoId(), 1, bin.getUsableShotsLeft(), shot, twist, 0));
                }
            } finally {
                if (linked != null && w.getLinkedAmmo() != linked) w.setLinked(linked);
            }
        }
    }

    /** One bin for each kind of round the gun can fire now, the one in the gun first. A one-shot launcher keeps its own. */
    private static List<megamek.common.equipment.AmmoMounted> loads(Entity a, megamek.common.equipment.WeaponMounted w, boolean allBins) {
        var linked = w.getLinkedAmmo();
        var out = new ArrayList<megamek.common.equipment.AmmoMounted>();
        out.add(linked);
        if (linked == null || w.getType().hasFlag(megamek.common.equipment.WeaponType.F_ONE_SHOT)) return out;
        for (var bin : a.getAmmo()) {
            if (megamek.common.equipment.AmmoType.isAmmoValid(bin, w.getType()) && bin.getUsableShotsLeft() > 0
                  && bin != linked && (allBins || out.stream().noneMatch(b -> b.getType().getMunitionType().equals(bin.getType().getMunitionType())
                        && b.getType().getDamagePerShot() == bin.getType().getDamagePerShot()))) out.add(bin);
        }
        return out;
    }

    /** The torso facings a unit may still choose. Call it with a detached copy of the unit, or with one whose turn it is. */
    // Core pp.53,62. A posture taken with TAG remains in force. A split
    // arm/torso mount prevents reversal even on an otherwise eligible chassis.
    static boolean canReverse(Entity a) {
        if (!KitCapabilities.mixedFlip() || !commanded(a) || a.isProne() || a.isHidden()
              || a.isShutDown() || !a.getCrew().isActive() || !a.canFlipArms()
              || a.getSecondaryFacing() != a.getFacing() || a.getAlreadyTwisted()) return false;
        return a.getWeaponList().stream().noneMatch(w -> w.isSplit()
              && (arm(w.getLocation()) || arm(w.getSecondLocation())));
    }

    private static boolean arm(int loc) { return loc == Mek.LOC_LEFT_ARM || loc == Mek.LOC_RIGHT_ARM; }

    static LeagueArmReversal reverse(Entity a, List<EntityAction> actions) {
        if (a.getArmsFlipped()) return null;
        if (!canReverse(a)) throw new IllegalArgumentException("arm reversal unavailable");
        return LeagueArmReversal.preview(a, actions);
    }

    static int[] twists(Entity a, boolean turns) {
        if (a.getArmsFlipped()) return new int[] {KitCapabilities.mixedFlip() && commanded(a)
              ? LeagueArmReversal.WIRE_VALUE : 0};
        var choices = java.util.stream.IntStream.of(0);
        if (turns && !a.isProne() && a.canChangeSecondaryFacing() && !a.getAlreadyTwisted()
              && (GroundVehicles.commands(a) || a.getSecondaryFacing() == a.getFacing())) {
            int bearing = GroundVehicles.commands(a) ? a.getSecondaryFacing() : a.getFacing();
            choices = java.util.stream.IntStream.of(0, 1, -1, 2, -2, 3)
                  .filter(t -> t == 0 || a.isValidSecondaryFacing(Math.floorMod(bearing + t, 6)));
        }
        if (canReverse(a)) choices = java.util.stream.IntStream.concat(choices,
              java.util.stream.IntStream.of(LeagueArmReversal.WIRE_VALUE));
        return choices.toArray();
    }

    private static int heat(Entity actor, boolean physical) {
        return physical || GroundVehicles.commands(actor) ? 0 : Math.max(0, actor.getHeatCapacity() + 4 - actor.getHeat() - actor.heatBuildup);
    }

    record Order(Entity actor, Vector<EntityAction> actions) {
        boolean atOther(Game game) {
            return actions.stream().anyMatch(a -> a instanceof megamek.common.actions.AbstractAttackAction attack
                  && otherUnit(game.getEntity(attack.getTargetId())));
        }

        PhysicalOption physical() {
            return new PhysicalOption(actor) {
                @Override public Vector<EntityAction> getVector() { return new Vector<>(actions); }
            };
        }
    }

    /** Simultaneous fire asks for one fresh start when the own turn moved on. */
    private static RuntimeException stale(Game game, boolean physical, String what) {
        return !physical && BlindFire.active(game) ? new BlindFire.Stale() : new IllegalArgumentException(what);
    }

    /** The server fires from the bin in the gun. Send each change of load just before the order, as the Mek planner does. */
    static void load(UnifiedNativeBot bot, Order order) {
        var actor = order.actor();
        for (var action : order.actions()) {
            if (!(action instanceof WeaponAttackAction shot) || shot.getAmmoId() < 0) continue;
            var gun = (megamek.common.equipment.WeaponMounted) actor.getEquipment(shot.getWeaponId());
            var bin = (megamek.common.equipment.AmmoMounted) actor.getEquipment(shot.getAmmoId());
            if (gun.getLinkedAmmo() == bin) continue;
            if (!actor.loadWeapon(gun, bin)) throw new IllegalArgumentException("could not load the named bin");
            bot.sendAmmoChange(actor.getId(), shot.getWeaponId(), shot.getAmmoId(), shot.getAmmoCarrier(), bin.getSwitchedReason());
        }
    }

    /** Keep primary and alternate targets in a single native choice. */
    static Order choose(UnifiedNativeBot bot, List<Entity> pool, boolean physical) throws Exception {
        return choose(bot, pool, physical, false);
    }

    /** `always`: also if every target is a Mek. MegaMek has checked each attack offered here one by one. */
    static Order choose(UnifiedNativeBot bot, List<Entity> pool, boolean physical, boolean always) throws Exception {
        var game = bot.getGame();
        var turn = game.getTurn();
        int turnIndex = game.getTurnIndex();
        var ticket = physical ? null : MixedFire.ticket(game, pool);
        var view = physical ? game : BlindFire.active(game) ? BlindFire.mixedView(game, pool.getFirst())
              : MixedFire.copy(game, pool.getFirst().getOwnerId());
        var offered = new HashMap<Integer, List<Offer>>();
        var menu = new StringBuilder(physical ? "MIXED\t1\t" : "MIXED\t2\t").append(bot.nativeRole())
              .append(physical ? "\tPHYS\n" : "\tFIRE\n");
        for (var candidate : pool) {
            var actor = view.getEntity(candidate.getId());
            if (actor == null) throw new IllegalArgumentException("shooter absent from phase start");
            var options = options(view, actor, physical, bot::mixedSkip);
            offered.put(actor.getId(), options);
            menu.append("ACTOR\t").append(actor.getId()).append('\t').append(heat(actor, physical)).append('\n');
            for (var option : options) menu.append(row(view, actor, option));
        }
        // If the other units are out of arc or range, retain the complete Mek planner.
        if (!physical && !always && enemyMek(view, view.getEntity(pool.getFirst().getId()))
              && offered.values().stream().flatMap(List::stream).noneMatch(o -> otherUnit(view.getEntity(o.target())))) {
            return null;
        }
        var first = view.getEntity(pool.getFirst().getId());
        if (!WindowOrders.fighter(first) && (TargetMenu.enabled(view, first) || pool.stream().anyMatch(GroundVehicles::commands) && TargetMenu.described(view, first))) {
            TargetMenu.requireCapability();
            menu.setLength(0);
            for (var candidate : pool) {
                var actor = view.getEntity(candidate.getId());
                menu.append(TargetMenu.request(actor, physical, heat(actor, physical), offered.get(actor.getId())));
            }
        }
        var answer = LiveBot.ask(LeagueSeat.executable(), menu.toString()).split("\t", -1);
        if (answer.length != 3 || !answer[0].equals("PICK")) throw new IllegalArgumentException("mixed attack answer");
        int id = Integer.parseInt(answer[1]);
        var actor = game.getEntity(id);
        if (!offered.containsKey(id) || actor == null || (physical
              ? turn == null || game.getTurn() != turn || game.getTurnIndex() != turnIndex || !turn.isValid(actor.getOwnerId(), actor, game)
              : !ticket.current(actor))) throw stale(game, physical, "stale mixed attack");
        var freshView = physical || BlindFire.active(game) ? view : MixedFire.copy(game, actor.getOwnerId());
        var shooter = freshView.getEntity(id);
        int originalCount = offered.get(id).size();
        if (physical) answer[2] = WindowOrders.physical(bot,game,shooter,offered.get(id),answer[2]);
        else if (!answer[2].equals("J1")) answer[2] = WindowOrders.volley(bot,freshView,shooter,offered.get(id),answer[2]);
        if (!physical && answer[2].equals("J1")) {
            if (!GroundVehicles.canClear(shooter) || !GroundVehicles.canClear(actor)
                  || !live(actor) || !ticket.current(actor)) throw stale(game, false, "stale turret repair");
            var clear = new Vector<EntityAction>();
            clear.add(new megamek.common.actions.UnjamTurretAction(id));
            return new Order(actor, clear);
        }
        var fresh = offered.get(id).size() > originalCount ? windowLoads(freshView, shooter)
              : options(freshView, shooter, physical);
        var chosen = new Vector<EntityAction>();
        var seen = new HashSet<Integer>();
        int target = Entity.NONE;
        int left = heat(shooter, physical), twist = 0;
        if (!answer[2].equals("-")) for (String index : answer[2].split(",", -1)) {
            int i = Integer.parseInt(index);
            var old = offered.get(id).get(i);
            // A disappearing offer can shift every later index. Match by the
            // original target and action, never by the new occupant of its slot.
            var option = fresh.stream().filter(o -> o.target() == old.target() && o.tn() == old.tn()
                  && identity(o).equals(identity(old))).findFirst().orElse(null);
            if (option == null) {
                bot.mixedSkip("skipped stale offer for target " + old.target());
                continue;
            }
            if (!seen.add(i) || physical && !chosen.isEmpty()
                  || target != Entity.NONE && (target != option.target() || twist != option.twist()) || (left -= option.heat()) < 0)
                throw new IllegalArgumentException("invalid mixed attack");
            target = option.target();
            twist = option.twist();
            chosen.add(option.action());
        }
        if (!physical) {
            int bearing = GroundVehicles.commands(shooter) ? shooter.getSecondaryFacing() : shooter.getFacing();
            boolean flip = twist == LeagueArmReversal.WIRE_VALUE;
            if (flip && (actor.getArmsFlipped() != shooter.getArmsFlipped()
                  || !actor.getArmsFlipped() && !canReverse(actor))) throw stale(game, false, "stale arm reversal");
            int facing = flip ? bearing : Math.floorMod(bearing + twist, 6);
            var posture = new ArrayList<EntityAction>();
            if (!flip && twist != 0) shooter.setSecondaryFacing(facing, false);
            try (var preview = flip ? reverse(shooter, posture) : null) {
                if (!MixedFire.legal(freshView, shooter, chosen)) {
                    // Individually legal shots may conflict in a declaration.
                    var subset = new Vector<EntityAction>();
                    for (var shot : chosen) {
                        subset.add(shot);
                        if (!MixedFire.legal(freshView, shooter, subset)) {
                            subset.removeLast();
                            bot.mixedSkip("skipped conflicting shot at target " + target);
                        }
                    }
                    chosen = subset;
                }
                if (!ticket.current(actor) || !MixedFire.present(game, actor, chosen))
                    throw stale(game, false, "stale mixed volley");
            } finally {
                if (!flip && twist != 0) shooter.setSecondaryFacing(bearing, false);
            }
            if (!chosen.isEmpty()) {
                if (flip) chosen.addAll(0, posture);
                else if (twist != 0) chosen.add(0, new megamek.common.actions.TorsoTwistAction(id, facing));
            }
        }
        return new Order(actor, chosen);
    }
}
