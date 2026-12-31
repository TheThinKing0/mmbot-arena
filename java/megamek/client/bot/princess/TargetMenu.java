package megamek.client.bot.princess;

import java.util.List;
import megamek.common.ToHitData;
import megamek.common.actions.BrushOffAttackAction;
import megamek.common.actions.KickAttackAction;
import megamek.common.actions.PunchAttackAction;
import megamek.common.actions.WeaponAttackAction;
import megamek.common.equipment.WeaponMounted;
import megamek.common.game.Game;
import megamek.common.rolls.TargetRoll;
import megamek.common.units.Entity;
import megamek.common.units.Mek;
import megamek.common.units.ConvInfantry;
import megamek.common.battleArmor.BattleArmor;
import megamek.common.compute.Compute;
import megamek.common.weapons.infantry.InfantryWeapon;
import megamek.common.options.OptionsConstants;

/** The client owns legality, including arcs, sight, turn eligibility and the current ammo link. */
final class TargetMenu {
    private TargetMenu() {}

    /** Mixed play brings the full sheets with it. `otherTargets=false` keeps the older contact rows, for comparisons. */
    static boolean selected(Game g) {
        return !"false".equals(System.getProperty("megamek.bots.otherTargets")) && MixedUnits.active(g);
    }

    // Players who fire simultaneously need the frozen view of BlindFire. Without it another
    // player's declarations of this phase would be visible.
    static boolean excluded(Game g) {
        return g.getPhase().isFiring() && !BlindFire.active(g)
              && g.getOptions().booleanOption(OptionsConstants.INIT_SIMULTANEOUS_FIRING);
    }

    static boolean visible(Game g, Entity e, Entity actor) {
        if (!MixedUnits.live(e) || !MixedUnits.visible(g, e, actor)) return false;
        // A removed or hidden host cannot be named in an A1 row. Do not
        // describe its rider as a free squad or send an orphan return profile.
        if (e.getSwarmTargetId() == Entity.NONE) return true;
        var host = g.getEntity(e.getSwarmTargetId());
        return host != null && MixedUnits.live(host) && MixedUnits.visible(g, host, actor);
    }

    /** The most units, Meks and others, that the bot programs take in one request (MOST_UNITS). */
    private static final int MOST_UNITS = 48;

    /** Only the older protocol requires an all-or-nothing set of sheets. */
    static boolean enabled(Game g, Entity actor) {
        return described(g, actor) && g.getEntitiesVector().stream()
              .anyMatch(e -> MixedUnits.otherUnit(e) && visible(g, e, actor) && e.isEnemyOf(actor));
    }

    /** Whether the other units of either side go to the bot program with full sheets. */
    static boolean described(Game g, Entity actor) {
        if (!selected(g) || excluded(g)) return false;
        var others = g.getEntitiesVector().stream()
              .filter(e -> MixedUnits.otherUnit(e) && visible(g, e, actor)).toList();
        if (FieldOrders.enabled()) return others.stream().anyMatch(TargetMenu::hasSheet);
        long meks = java.util.stream.Stream.concat(g.getEntitiesVector().stream(), g.getOutOfGameEntitiesVector().stream())
              .filter(MixedUnits::roster).count();
        return !others.isEmpty() && others.size() + meks <= MOST_UNITS && others.stream().allMatch(TargetMenu::hasSheet);
    }

    static boolean hasSheet(Entity e) {
        // A link has to resolve in the same snapshot.
        if (FieldOrders.enabled() && e.getSwarmTargetId() != Entity.NONE) {
            var host = e.getGame().getEntity(e.getSwarmTargetId());
            if (host == null || !MixedUnits.roster(host) && !representable(host)) return false;
        }
        return representable(e);
    }

    private static boolean representable(Entity e) {
        // A sheet has signed 16-bit coordinates. The attack menu itself uses
        // full server IDs and distances even on boards longer than that.
        if (FieldOrders.enabled() && (e.getPosition().getX() > Short.MAX_VALUE
              || e.getPosition().getY() > Short.MAX_VALUE)) return false;
        try {
            TargetSheets.append(new StringBuilder(), e, false, false);
            return true;
        } catch (IllegalArgumentException | ArithmeticException unsupported) {
            return false;
        }
    }

    static void requireCapability() {
        try {
            if (!"UNITS\t1\tTARGETS".equals(LiveBot.ask(LeagueSeat.executable(), "UNITS?\n")))
                throw new IllegalArgumentException("target sheets not supported");
        } catch (Exception ex) {
            if (ex instanceof InterruptedException) Thread.currentThread().interrupt();
            throw new IllegalArgumentException("target capability", ex);
        }
    }

    static String sheets(Game g, Entity actor) {
        return sheets(g, actor, false);
    }

    static String sheets(Game g, Entity actor, boolean recording) {
        var out = new StringBuilder(TargetSheets.header(actor));
        for (var e : g.getEntitiesVector()) {
            if (MixedUnits.otherUnit(e) && visible(g, e, actor) && (!FieldOrders.enabled() || hasSheet(e)))
                TargetSheets.append(out, e, e.isEnemyOf(actor), !recording && e.getOwnerId() == actor.getOwnerId());
        }
        return out.toString();
    }

    /** Core p.121: at night conventional infantry has no attacks at long range, unless its gear sees in the dark. Battle armor sees as a Mek. */
    static boolean nightBlind(Game g, ConvInfantry p) {
        return Game.rulesManager.getRulesEnvironment().isNightWithoutEffect()
              && g.getPlanetaryConditions().getLight().isFullMoonOrMoonlessOrPitchBack()
              && !p.hasAbility(OptionsConstants.MD_CYBER_IMP_VISUAL);
    }

    /** Visible weapon profiles not shared with the Mek equipment reader. Single platoon attack,
     * or one group per BA mount. Range modifiers come from the game's own infantry table. */
    static void threats(StringBuilder out, Game g, Entity actor) {
        for (var e : g.getEntitiesVector()) {
            if (!MixedUnits.otherUnit(e) || !visible(g, e, actor) || FieldOrders.enabled() && !hasSheet(e)) continue;
            if (e instanceof ConvInfantry p) {
                var primary = p.getSecondaryWeaponsPerSquad() >= 2 && p.getSecondaryWeapon() != null
                      ? p.getSecondaryWeapon() : p.getPrimaryWeapon();
                if (primary == null) continue;
                out.append("RT1\t").append(e.getId()).append("\t-1\t")
                      .append(Math.round(1000 * p.getDamagePerTrooper())).append("\t0\t0\t");
                for (int d = 0; d <= (nightBlind(g, p) ? 2 : 3) * primary.getInfantryRange(); d++) {
                    if (d > 0) out.append(',');
                    out.append(Compute.getInfantryRangeMods(d, primary, p.getSecondaryWeapon(), null, false).getValue());
                }
                out.append('\n');
            } else if (e instanceof BattleArmor ba) {
                int leg = 4 + ba.getVibroClaws() + (ba.hasMyomerBooster() ? ba.getSquadSize() * 2 : 0);
                out.append("RT1\t").append(e.getId()).append("\t-2\t0\t").append(leg)
                      .append('\t').append(ba.calculateSwarmDamage()).append("\t0\n");
                for (var w : ba.getWeaponList()) {
                    var type = w.getType();
                    if (!w.isReady() || java.util.Set.of("SwarmMek","SwarmWeaponMek","LegAttack","StopSwarm")
                          .contains(type.getInternalName())) continue;
                    int points = type instanceof InfantryWeapon gun ? (int) Math.round(gun.getInfantryDamage()*1000)
                          : Math.max(0, type.getDamage()) * 1000;
                    int reach = type instanceof InfantryWeapon gun ? 3 * gun.getInfantryRange() : type.getLongRange();
                    if (points <= 0 || reach < 0 || reach > 80) continue;
                    out.append("RT1\t").append(e.getId()).append('\t').append(e.getEquipmentNum(w))
                          .append('\t').append(points).append("\t0\t0\t");
                    for (int d = 0; d <= reach; d++) {
                        if (d > 0) out.append(',');
                        out.append(type instanceof InfantryWeapon gun
                              ? Compute.getInfantryRangeMods(d, gun, null, null, false).getValue()
                              : (d <= type.getShortRange() ? 0 : d <= type.getMediumRange() ? 2 : 4));
                    }
                    out.append('\n');
                }
            }
        }
    }

    static void brushOff(List<MixedUnits.Offer> out, Entity a, Entity t) {
        int start = out.size();
        for (int arm : new int[]{BrushOffAttackAction.LEFT, BrushOffAttackAction.RIGHT}) {
            var action = new BrushOffAttackAction(a.getId(), t.getTargetType(), t.getId(), arm);
            int tn = action.toHit(a.getGame()).getValue();
            if (tn <= 12 && tn != TargetRoll.CHECK_FALSE)
                out.add(new MixedUnits.Offer(t.getId(), 100 * BrushOffAttackAction.getDamageFor(a, arm),
                      Math.max(2, tn), 0, Entity.NONE, 0, 0, action));
        }
        // BOTH is a declaration only. Calling toHit(BOTH) throws. The server rolls each arm separately.
        if (out.size() == start + 2) {
            out.add(new MixedUnits.Offer(t.getId(), 0, 2, 0, Entity.NONE, 0, 0,
                  new BrushOffAttackAction(a.getId(), t.getTargetType(), t.getId(), BrushOffAttackAction.BOTH)));
        }
    }

    static int side(Entity t, Entity a) {
        return switch (t.sideTable(a.getPosition())) {
            case ToHitData.SIDE_FRONT -> 1;
            case ToHitData.SIDE_RIGHT -> 2;
            case ToHitData.SIDE_LEFT -> 3;
            case ToHitData.SIDE_REAR -> 4;
            default -> 0;
        };
    }

    static String request(Entity a, boolean physical, int heat, List<MixedUnits.Offer> offers) {
        var g = a.getGame();
        var out = new StringBuilder(GroundVehicles.commands(a) ? "TARGETS\t2\t" : "TARGETS\t1\t").append(a.getId()).append(physical ? "\tPHYS\t" : "\tFIRE\t")
              .append(heat).append('\t').append(a.isProne() ? 1 : 0).append('\n');
        for (var m : g.getEntitiesVector()) {
            if (!visible(g, m, a)) continue;
            if (FieldOrders.enabled() && MixedUnits.otherUnit(m) && !hasSheet(m))
                out.append("R1\t").append(m.getId()).append('\t').append(m.isEnemyOf(a) ? 1 : 0).append('\n');
            if (MixedUnits.roster(m))
                out.append("M1\t").append(m.getId()).append('\t').append(m.isEnemyOf(a) ? 1 : 0).append('\n');
        }
        out.append("PRICE1\t").append(GroundVehicles.commands(a) ? 0 : Math.max(0, a.getHeatCapacity() - a.getHeat() - a.heatBuildup))
              .append('\t').append(a.getCrew().getPiloting()).append('\t').append((int)Math.ceil(a.getWeight()/10.)).append('\n');
        out.append(sheets(g, a));
        if (!physical && GroundVehicles.canClear(a)) out.append("J1\t").append(a.getId()).append('\n');
        for (var o : offers) {
            Entity t = g.getEntity(o.target());
            int bin = -1, rounds = 0, spend = 0;
            String action;
            if (o.action() instanceof WeaponAttackAction shot) {
                var w = (WeaponMounted) a.getEquipment(shot.getWeaponId());
                String constraint = w.getType().hasFlag(megamek.common.equipment.WeaponType.F_SOLO_ATTACK) ? "S"
                      : switch (MixedFire.supportArm(a, w)) { case 1 -> "L"; case 2 -> "R"; default -> "W"; };
                action = constraint + shot.getWeaponId();
                var ammo = MixedFire.load(shot, w);
                if (ammo != null) {
                    bin = a.getEquipmentNum(ammo);
                    rounds = ammo.getUsableShotsLeft();
                    spend = Math.max(1, w.getCurrentShots() * w.getNWeapons());
                }
            } else if (o.action() instanceof BrushOffAttackAction brush) action = "B" + brush.getArm();
            else if (o.action() instanceof megamek.common.actions.ClubAttackAction club) action = "C" + Math.max(0,club.getClub().getEquipmentNum());
            else if (o.action() instanceof megamek.common.actions.PushAttackAction) action = "U0";
            else if (o.action() instanceof KickAttackAction kick) action = "K" + kick.getLeg();
            else if (o.action() instanceof PunchAttackAction punch) action = "P" + punch.getArm();
            else throw new IllegalArgumentException("unknown choice");
            out.append("O1\t").append(o.target()).append('\t').append(o.damage()).append('\t').append(o.tn())
                  .append('\t').append(o.heat()).append('\t').append(action).append('\t').append(side(t, a))
                  .append('\t').append(a.getPosition().distance(t.getPosition())).append('\t').append(bin)
                  .append('\t').append(rounds).append('\t').append(spend);
            if (o.twist() != 0 || o.special() != 0) out.append('\t').append(o.twist());
            if (o.special() != 0) out.append('\t').append(o.special());
            out.append('\n');
        }
        return out.append("END\n").toString();
    }
}
