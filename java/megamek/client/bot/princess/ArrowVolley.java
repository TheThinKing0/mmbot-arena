package megamek.client.bot.princess;

import java.util.Arrays;
import java.util.Collections;
import java.util.Map;
import java.util.Vector;

import megamek.common.ToHitData;
import megamek.common.actions.ArtilleryAttackAction;
import megamek.common.actions.EntityAction;
import megamek.common.actions.SpotAction;
import megamek.common.compute.Compute;
import megamek.common.compute.ComputeArc;
import megamek.common.equipment.AmmoMounted;
import megamek.common.equipment.WeaponMounted;
import megamek.common.equipment.WeaponType;
import megamek.common.game.Game;
import megamek.common.rules.core.CoreRulesManager;
import megamek.common.units.Entity;
import megamek.common.units.Mek;
import megamek.common.units.Targetable;
import megamek.common.weapons.artillery.ArrowIV;

/** Score ordinary guns with the chosen tubes already committed, without publishing a trial order. */
final class ArrowVolley extends FireControl {
    private final FiringPlan launches;
    private final Vector<EntityAction> bindings = new Vector<>();
    private final Vector<EntityAction> declarations;
    private final int reservedHeat;
    FiringPlan guns = new FiringPlan();

    private ArrowVolley(PrincessFixed bot, FiringPlan launches) {
        super(bot);
        this.launches = launches;
        declarations = launches.getEntityActionVector();
        reservedHeat = launches.stream().mapToInt(s -> s.getWeapon().getCurrentHeat()).sum();
    }

    /** Null leaves the complete ordinary firing path alone, including aimed shots and spotting. */
    static ArrowVolley choose(PrincessFixed bot, Entity shooter, FiringPlan ordinary, Map<WeaponMounted, Double> ammo) {
        if (!(shooter instanceof Mek) || shooter.isOffBoard() || !(Game.rulesManager instanceof CoreRulesManager)
              || shooter.getWeaponList().stream().noneMatch(w -> w.getType() instanceof ArrowIV && w.canFire())) return null;
        var control = new ArtilleryTargetingControl();
        control.initializeForTargetingPhase();
        int facing = shooter.getSecondaryFacing();
        boolean flipped = shooter.getArmsFlipped();
        try {
            var mission = control.calculateIndirectArtilleryPlan(shooter, bot.getGame(), bot);
            if (mission.isEmpty()) return null;
            double best = ordinary == null || ordinary.isEmpty() ? 0 : ordinary.getUtility();
            ArrowVolley winner = null;
            // A second tube can cost more than the guns it displaces. Preserve the mission's order.
            var choices = new java.util.ArrayList<FiringPlan>();
            choices.add(new FiringPlan());
            for (var shot : mission) {
                for (int i = choices.size() - 1; i >= 0; i--) {
                    var choice = choices.get(i).clone();
                    choice.add(shot);
                    choice.setTwist(mission.getTwist());
                    choice.setUtility(choice.getUtility() + control.arrowValues.get(shot));
                    choices.add(choice);
                }
            }
            for (var choice : choices) {
                if (choice.isEmpty()) continue;
                var candidate = new ArrowVolley(bot, choice);
                if (candidate.calcHeatTolerance(shooter, true) < 0 || !candidate.bind(shooter)) continue;
                var guns = candidate.getBestFiringPlan(shooter, bot.getHonorUtil(), bot.getGame(), ammo);
                double value = choice.getUtility();
                if (guns != null && guns.getExpectedDamage() > 0 && guns.getUtility() > 0) {
                    candidate.guns = guns;
                    value += guns.getUtility();
                }
                if (value > best) {
                    best = value;
                    winner = candidate;
                }
            }
            return winner;
        } finally {
            shooter.setSecondaryFacing(facing, false);
            shooter.setArmsFlipped(flipped, false);
        }
    }

    private boolean bind(Entity shooter) {
        var game = owner.getGame();
        // A prone biped must leave a usable arm free to prop itself up.
        var arms = proppingArms(shooter, shooter.isProne());
        if (!arms.isEmpty() && arms.stream().allMatch(arm ->
              launches.stream().anyMatch(s -> isInArm(s.getWeapon(), arm)))) return false;
        for (var shot : launches) {
            var aim = shot.getTarget();
            var bin = shot.getAmmo();
            // The server reserves by munition, even if the tubes share their preferred bin.
            long wanted = launches.stream().filter(s -> bin.getType().isSameMunition(s.getAmmo().getType())).count();
            int left = shooter.getAmmo().stream().filter(b -> b.isAmmoUsable() && bin.getType().isSameMunition(b.getType()))
                  .mapToInt(AmmoMounted::getUsableShotsLeft).sum();
            if (wanted > left) return false;
            if (!ArtilleryAttackAction.needsArrowSpotter(game, shooter, aim, bin)) continue;
            if (bindings.stream().anyMatch(a -> ((SpotAction) a).getTargetId() == aim.getId())) continue;
            var spot = PrincessFixed.arrowSpotter(game, shooter, aim, bin, bindings);
            if (spot == null) return false;
            bindings.add(new SpotAction(spot.getId(), aim));
        }
        return true;
    }

    @Override int predictUnavoidableHeat(Entity shooter) {
        return super.predictUnavoidableHeat(shooter) + reservedHeat;
    }

    @Override FiringPlan[] calcFiringPlansUnderHeat(Entity shooter, FiringPlan alpha) {
        // Use the heat table up to the remaining cooling budget, without the discretionary five heat.
        var plans = super.calcFiringPlansUnderHeat(shooter, alpha);
        int limit = Math.max(0, calcHeatTolerance(shooter, true));
        return Arrays.copyOf(plans, Math.min(plans.length, limit + 1));
    }

    @Override FiringPlan getFullFiringPlan(Entity shooter, Targetable target, Map<WeaponMounted, Double> ammo, Game game) {
        for (var shot : launches) {
            if (!ComputeArc.isInArc(game, shooter.getId(), shooter.getEquipmentNum(shot.getWeapon()), shot.getTarget())) {
                return new FiringPlan(target);
            }
        }
        var plan = super.getFullFiringPlan(shooter, target, ammo, game);
        plan.removeIf(s -> s.getWeapon().getType() instanceof ArrowIV
              || s.getWeapon().getType().hasFlag(WeaponType.F_SOLO_ATTACK)
              || shooter.isProne() && launches.stream().anyMatch(l ->
                    isInArm(l.getWeapon(), Mek.LOC_LEFT_ARM) && isInArm(s.getWeapon(), Mek.LOC_RIGHT_ARM)
                    || isInArm(l.getWeapon(), Mek.LOC_RIGHT_ARM) && isInArm(s.getWeapon(), Mek.LOC_LEFT_ARM)));
        calculateUtility(plan, calcHeatTolerance(shooter, false), false);
        return plan;
    }

    @Override WeaponFireInfo buildWeaponFireInfo(Entity shooter, Targetable target, WeaponMounted weapon,
          AmmoMounted ammo, Game game, boolean guess) {
        return new WeaponFireInfo(shooter, target, weapon, ammo, game, guess, owner) {
            @Override ToHitData postProcessToHit(ToHitData roll) {
                roll.append(Compute.getSecondaryTargetMod(game, shooter, target,
                      Collections.enumeration(declarations)));
                return super.postProcessToHit(roll);
            }
        };
    }

    /** Only the winning plan may change bins or complete a fire mission. */
    Vector<EntityAction> orders() {
        var plan = launches.clone();
        Entity shooter = plan.getFirst().getShooter();
        for (var shot : plan) {
            var a = shot.getWeaponAttackAction();
            owner.sendAmmoChange(shooter.getId(), a.getWeaponId(), a.getAmmoId(), shooter.getId(),
                  shot.getAmmo().getSwitchedReason());
        }
        var command = owner.getArtilleryCommandAndControl();
        if (command.isArtillerySingle()) {
            command.setArtilleryOrder(ArtilleryCommandAndControl.ArtilleryOrder.HALT);
            command.removeArtilleryTargets();
        } else if (command.isArtilleryVolley()) {
            command.setShooter(shooter);
        }
        if (!guns.isEmpty()) {
            plan.setTwist(guns.getTwist());
            plan.setFlipArms(guns.getFlipArms());
            plan.setDirectionalMountFacings(guns.getDirectionalMountFacings());
            plan.addAll(guns);
        }
        var actions = plan.getEntityActionVector();
        actions.addAll(bindings);
        return actions;
    }
}
