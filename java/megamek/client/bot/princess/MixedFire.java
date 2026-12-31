package megamek.client.bot.princess;

import java.io.*;
import java.util.*;
import megamek.common.Player;
import megamek.common.actions.*;
import megamek.common.compute.Compute;
import megamek.common.equipment.AmmoMounted;
import megamek.common.equipment.AmmoType;
import megamek.common.equipment.WeaponMounted;
import megamek.common.equipment.WeaponType;
import megamek.common.game.Game;
import megamek.common.game.GameTurn;
import megamek.common.rolls.TargetRoll;
import megamek.common.units.Entity;
import megamek.common.units.Infantry;
import megamek.common.units.Mek;

/** Private turn identity and a detached rules view for validating a whole declaration. */
final class MixedFire {
    private MixedFire() {}

    record Ticket(Game game, Object reports, int owner, int round, int slot, GameTurn turn, List<Entity> pool) {
        boolean current(Entity actor) {
            if (game.getAllReports() != reports || game.getCurrentRound() != round || !game.getPhase().isFiring()
                  || actor.getOwnerId() != owner || game.getEntity(actor.getId()) != actor
                  || pool.stream().noneMatch(e -> e.getId() == actor.getId())) return false;
            if (BlindFire.active(game)) {
                // An echo of an own order can replace the units' objects. Their numbers stay.
                return BlindFire.remaining(game, owner) == slot && pool.stream().map(e -> game.getEntity(e.getId())).allMatch(e ->
                      e != null && BlindFire.eligible(game, e) && MixedTurns.available(game, e));
            }
            return game.getTurn() == turn && game.getTurnIndex() == slot && turn.isValid(owner, actor, game);
        }
    }

    // Only check continued presence and allegiance. Aim and weapon state
    // must still come from the detached view, even after an enemy echo.
    static boolean present(Game game, Entity actor, List<? extends EntityAction> shots) {
        if (!MixedUnits.live(actor)) return false;
        for (var action : shots) {
            if (action instanceof WeaponAttackAction shot
                  && shot.getTargetType() == megamek.common.units.Targetable.TYPE_ENTITY) {
                var victim = game.getEntity(shot.getTargetId());
                if (victim == null || !victim.isTargetable() || victim.isHidden()
                      || !MixedUnits.onMap(game, victim, actor) || !actor.isEnemyOf(victim)) return false;
            }
        }
        return true;
    }

    static Ticket ticket(Game game, List<Entity> pool) {
        int owner = pool.getFirst().getOwnerId();
        int slot = BlindFire.active(game) ? BlindFire.remaining(game, owner) : game.getTurnIndex();
        return new Ticket(game, game.getAllReports(), owner, game.getCurrentRound(), slot,
              BlindFire.turn(game, owner), List.copyOf(pool));
    }

    // Game.addAction fires listeners. Stage the entire declaration on a detached copy so
    // toHit sees every preceding shot without broadcasting preview actions to other clients.
    @SuppressWarnings("unchecked")
    static Game copy(Game game, int owner) {
        try {
            var bytes = new ByteArrayOutputStream();
            try (var out = new ObjectOutputStream(bytes)) {
                out.writeObject(new ArrayList<>(game.getPlayersList()));
                out.writeObject(new ArrayList<>(game.getEntitiesVector()));
                out.writeObject(MixedUnits.ordinaryActions(game).stream().filter(action -> {
                    var unit = game.getEntity(action.getEntityId());
                    return !BlindFire.privatePhase(game) || unit != null && unit.getOwnerId() == owner;
                }).toList());
            }
            Game view = new Game();
            view.setOptions(game.getOptions());
            view.setBoardDirect(game.getBoard());
            view.setPlanetaryConditions(game.getPlanetaryConditions());
            view.setRoundCount(game.getCurrentRound());
            view.setPhase(game.getPhase());
            try (var in = new ObjectInputStream(new ByteArrayInputStream(bytes.toByteArray()))) {
                for (var player : (List<Player>) in.readObject()) view.addPlayer(player.getId(), player);
                view.setupTeams();
                view.setEntitiesVector((List<Entity>) in.readObject());
                PrivatePackets.redact(view, owner);
                for (var action : (List<EntityAction>) in.readObject()) view.addAction(action);
            }
            return view;
        } catch (IOException | ClassNotFoundException ex) {
            throw new IllegalArgumentException("cannot isolate mixed firing declaration", ex);
        }
    }

    static boolean legal(Game view, Entity actor, List<EntityAction> volley) {
        var prior = new ArrayList<EntityAction>();
        var guns = new HashSet<Integer>();
        var bins = new HashMap<Integer, Integer>();
        try {
            for (var action : volley) {
                if (!(action instanceof WeaponAttackAction shot) || shot.getEntityId() != actor.getId()
                      || !guns.add(shot.getWeaponId())) return false;
                var mount = (WeaponMounted) actor.getEquipment(shot.getWeaponId());
                var bin = load(shot, mount);
                if (bin != null && mount.getLinkedAmmo() != bin && !actor.loadWeapon(mount, bin)) return false;
                var linked = mount.getLinkedAmmo();
                if (linked != null && (actor.getEquipmentNum(linked) != shot.getAmmoId()
                      || bins.merge(shot.getAmmoId(), mount.getCurrentShots() * mount.getNWeapons(), Integer::sum)
                            > linked.getUsableShotsLeft())) return false;
                if (volley.size() > 1 && mount.getType().hasFlag(WeaponType.F_SOLO_ATTACK)) return false;
                int tn = shot.toHit(view).getValue();
                if (tn > 12 || tn == TargetRoll.CHECK_FALSE || !BotWire.ready(mount)) return false;
                view.addAction(shot);
                prior.add(shot);
            }
            return true;
        } finally {
            prior.forEach(view::removeAction);
        }
    }

    static int supportArm(Entity actor, WeaponMounted gun) {
        if (!actor.isProne() || actor.entityIsQuad()) return 0;
        for (int loc : new int[] {gun.getLocation(), gun.getSecondLocation()}) {
            if (loc == Mek.LOC_LEFT_ARM) return 1;
            if (loc == Mek.LOC_RIGHT_ARM) return 2;
        }
        return 0;
    }

    /** The bin a declared shot draws on, or null. */
    static AmmoMounted load(WeaponAttackAction shot, WeaponMounted gun) {
        return shot.getAmmoId() < 0 ? null : (AmmoMounted) gun.getEntity().getEquipment(shot.getAmmoId());
    }

    private static boolean has(AmmoMounted load, AmmoType.Munitions... kinds) {
        return load != null && Arrays.stream(kinds).anyMatch(load.getType().getMunitionType()::contains);
    }

    /** Missiles of a flight of infernos, 0 for every other shot. They deal no damage (Core p.192). */
    static int infernos(WeaponAttackAction shot, WeaponMounted gun) {
        return has(load(shot, gun), AmmoType.Munitions.M_INFERNO, AmmoType.Munitions.M_IATM_IIW) ? gun.getType().getRackSize() : 0;
    }

    /** For the bot program, where a hit does more than damage: the rack of a flight of infernos, -1 a taser, -2 a TSEMP, else 0. */
    static int special(WeaponAttackAction shot, WeaponMounted gun, Entity target) {
        if (target instanceof Mek || target.tracksHeat()) return 0;
        if (gun.getType().hasFlag(WeaponType.F_TASER)) return -1;
        if (gun.getType().hasFlag(WeaponType.F_TSEMP)) return -2;
        return infernos(shot, gun);
    }

    /** Mean shells of a Mek mortar that hit. */
    private static double shells(int rack) {
        return switch (rack) { case 1 -> 1; case 2 -> 1.42; case 4 -> 2.64; default -> 5; };
    }

    /** Mean effect of a plasma hit on a unit without a heat scale (PlasmaRifleHandler, PlasmaCannonHandler), or -1. */
    private static double plasma(WeaponType type) {
        return switch (type) {
            case megamek.common.weapons.ppc.innerSphere.ISLightPlasmaRifle light -> light.getDamage() + 3.5;
            case megamek.common.weapons.ppc.innerSphere.ISHeavyPlasmaRifle heavy -> heavy.getDamage() + 10.5;
            case megamek.common.weapons.ppc.innerSphere.ISPlasmaRifle rifle -> rifle.getDamage() + 7;
            case megamek.common.weapons.ppc.clan.CLPlasmaCannon cannon -> 10.5;
            default -> -1;
        };
    }

    // Compute.directBlowInfantryDamage samples the burst and missile dice. Take the
    // expectation analytically, including integer rounding for mechanized infantry.
    // WeaponOracle.java compares it with the server's handlers, weapon by weapon and load by load.
    static double infantryDamage(Game game, WeaponAttackAction shot, WeaponMounted gun, Entity target) {
        var type = gun.getType();
        var load = load(shot, gun);
        int rack = Math.max(0, type.getRackSize());
        // Three men a missile, without a second look at the ground.
        if (infernos(shot, gun) > 0) return 3 * rack;
        boolean open = megamek.server.ServerHelper.infantryInOpen(target, game.getBoard(target).getHex(target.getPosition()), game, true, false, false);
        int twice = open ? 2 : 1;
        if (type.hasFlag(WeaponType.F_TASER)) return 1;
        if (type.hasFlag(WeaponType.F_TSEMP)) return 0;
        if (type.getAmmoType() == AmmoType.AmmoTypeEnum.MEK_MORTAR && has(load, AmmoType.Munitions.M_ANTI_PERSONNEL)) return twice * 3.5 * shells(rack);
        int distance = target.getPosition().distance(gun.getEntity().getPosition());
        double points = type.getDamage(distance);
        if (plasma(type) >= 0) return twice * plasma(type);
        if (has(load, AmmoType.Munitions.M_FRAGMENTATION)) return twice * rack * Math.max(1, load.getType().getDamagePerShot());
        // Flechettes count their whole damage against men, coolant hardly any.
        if (has(load, AmmoType.Munitions.M_FLECHETTE)) return twice * points;
        if (has(load, AmmoType.Munitions.M_COOLANT)) return twice;
        // Missiles count whole, whatever the cluster table would give (MissileWeaponHandler, SRMHandler). An ATM counts one a missile.
        boolean missiles = points <= 0 && rack > 0;
        if (missiles) {
            var kind = load == null ? null : load.getType().getAmmoType();
            boolean single = load == null || kind == AmmoType.AmmoTypeEnum.ATM || kind == AmmoType.AmmoTypeEnum.IATM
                  || kind == AmmoType.AmmoTypeEnum.MEK_MORTAR;
            points = rack * (single ? 1 : Math.max(1, load.getType().getDamagePerShot()));
        }
        int code = type.getInfantryDamageClass();
        if (has(load, AmmoType.Munitions.M_FLAK, AmmoType.Munitions.M_CLUSTER) && code == WeaponType.WEAPON_DIRECT_FIRE) {
            code = WeaponType.WEAPON_CLUSTER_BALLISTIC;
            if (rack > 0) points = rack;
        }
        boolean mech = ((Infantry)target).isMechanized();
        double damage;
        if (code >= WeaponType.WEAPON_BURST_HALF_D6) {
            if (code == WeaponType.WEAPON_BURST_HALF_D6) damage = mech ? 2. / 3. : 2.;
            else {
                int dice = code - WeaponType.WEAPON_BURST_HALF_D6;
                if (type.hasFlag(WeaponType.F_MGA)) dice *= Math.max(1, gun.getCurrentShots());
                damage = mech ? (3.5 * dice - 0.5) / 2 : 3.5 * dice;
            }
        } else {
            damage = switch (code) {
                case WeaponType.WEAPON_CLUSTER_BALLISTIC -> Math.ceil(points / 10) + 1;
                case WeaponType.WEAPON_PULSE -> Math.ceil(points / 10) + 2;
                case WeaponType.WEAPON_CLUSTER_MISSILE, WeaponType.WEAPON_CLUSTER_MISSILE_1D6,
                      WeaponType.WEAPON_CLUSTER_MISSILE_2D6, WeaponType.WEAPON_CLUSTER_MISSILE_3D6 ->
                      Math.ceil(points / 5) + 3.5 * (code - WeaponType.WEAPON_CLUSTER_MISSILE);
                default -> Math.ceil(points / 10);
            };
            if (missiles && has(load, AmmoType.Munitions.M_INCENDIARY_LRM, AmmoType.Munitions.M_AX_HEAD)) damage += Math.ceil(rack / 5.);
            if (mech) damage *= 2;
        }
        if (type instanceof megamek.common.weapons.lasers.VariableSpeedPulseLaserWeapon
              || type instanceof megamek.common.weapons.lasers.innerSphere.ISRISCHyperLaser)
            damage += distance <= type.getShortRange() ? 3 : distance <= type.getMediumRange() ? 2 : 1;
        return damage * twice;
    }

    /** Mean effect of a hit: men of a platoon, points on any other unit. Infernos on a squad or a vehicle count what the suits and
     *  the critical rolls are about worth. With sheets the bot program prices those itself. */
    static double expected(Game game, WeaponAttackAction shot, WeaponMounted gun, Entity target) {
        if (gun.getType() instanceof megamek.common.weapons.artillery.ArtilleryCannonWeapon) return blast(game, gun, target.getPosition());
        double all = unsheltered(game, shot, gun, target);
        int shield = target instanceof Mek || special(shot, gun, target) != 0 ? 0 : shield(game, gun.getEntity(), target);
        if (shield == 0 || all <= 0) return all;
        // The building takes its points from every group of the damage (WeaponHandler.absorbBuildingDamage).
        var type = gun.getType();
        var load = load(shot, gun);
        double whole = type.getDamage(target.getPosition().distance(gun.getEntity().getPosition()));
        double group = target.isConventionalInfantry() ? all
              : plasma(type) >= 0 ? 5
              : whole > 0 && !has(load, AmmoType.Munitions.M_FLAK, AmmoType.Munitions.M_CLUSTER) ? whole
              : switch (type.getAmmoType()) {
                  case MML -> load != null && load.getType().hasFlag(AmmoType.F_MML_LRM) ? 5 : 2;
                  case SRM, SRM_IMP, SRM_STREAK, SRM_ADVANCED, SRM_PRIMITIVE, MEK_MORTAR -> 2;
                  case TBOLT_5, TBOLT_10, TBOLT_15, TBOLT_20 -> type.getRackSize();
                  case HAG -> 5;
                  default -> type.getInfantryDamageClass() == WeaponType.WEAPON_CLUSTER_MISSILE ? 5 : 1;
              };
        return all * Math.max(0, group - shield) / Math.max(1, group);
    }

    /** What a shell of an artillery cannon or an Arrow IV does where it lands: to every unit in reach, ours against it (AreaEffectHelper.artilleryDamageEntity).
     *  Men count twice and twice again in the open, every suit takes all of it. */
    static double blast(Game game, WeaponMounted gun, megamek.common.board.Coords center) {
        return blast(game, gun, center, 0, false);
    }

    static double blast(Game game, WeaponMounted gun, megamek.common.board.Coords center, int elevation, boolean flak) {
        var shooter = gun.getEntity();
        var board = game.getBoard(shooter);
        boolean wide = gun.getType().getAmmoType() == AmmoType.AmmoTypeEnum.LONG_TOM_CANNON
              || gun.getType() instanceof megamek.common.weapons.artillery.ArrowIV;
        int full = gun.getType() instanceof megamek.common.weapons.artillery.ArrowIV ? 20 : switch (gun.getType().getAmmoType()) { case LONG_TOM_CANNON -> 20; case SNIPER_CANNON -> 10; default -> 5; };
        int base = board.getHex(center).getLevel() + elevation;
        var shape = GroundVehicles.enabled() && GroundVehicles.piece(gun)
              ? megamek.common.weapons.handlers.AreaEffectHelper.shapeBlast(gun.getLinkedAmmo().getType(),
                    center, base, true, flak, false, game, false) : null;
        double sum = 0;
        for (var unit : game.getEntitiesVector()) {
            var at = unit.getPosition();
            if (at == null || unit.getBoardId() != shooter.getBoardId() || !board.contains(at) || unit.isTransported()) continue;
            int away = at.distance(center), points = away == 0 ? full : away == 1 && wide ? full / 2 : 0;
            int foot = board.getHex(at).getLevel() + unit.getElevation();
            if (shape != null) {
                // A unit spanning several levels takes one hit. Use the strongest intersecting level.
                points = 0;
                for (int z = foot; z <= foot + unit.height(); z++)
                    points = Math.max(points, shape.getOrDefault(Map.entry(z, at), 0));
            } else if (unit instanceof Mek ? foot + unit.height() + 1 < base || foot > base + 1 : foot > base || foot + unit.height() < base) continue;
            if (points == 0) continue;
            double loss = points;
            if (unit instanceof megamek.common.battleArmor.BattleArmor squad) loss *= squad.getShootingStrength();
            else if (unit instanceof megamek.common.units.ConvInfantry men) {
                boolean open = megamek.server.ServerHelper.infantryInOpen(unit, board.getHex(at), game, true, false, false);
                loss = Math.min(men.getShootingStrength(), 2 * points * (open ? 2 : 1) / Math.max(0.01, men.calcDamageDivisor()));
            }
            sum += unit.isEnemyOf(shooter) ? loss : -1.5 * loss;
        }
        return sum;
    }

    /** Points that a building takes from each hit on a unit inside it that is no Mek. */
    static int shield(Game game, Entity shooter, Entity target) {
        if (!Compute.isInBuilding(game, target) || Compute.isInSameBuilding(game, shooter, target)) return 0;
        var building = game.getBoard(target).getBuildingAt(target.getPosition());
        return building == null ? 0 : building.getAbsorption(target.getPosition());
    }

    private static double unsheltered(Game game, WeaponAttackAction shot, WeaponMounted gun, Entity target) {
        var load = load(shot, gun);
        if (has(load, AmmoType.Munitions.M_SMOKE_WARHEAD, AmmoType.Munitions.M_ANTI_TSM, AmmoType.Munitions.M_MAGNETIC_PULSE)
              && !(target instanceof Mek)) return 0;
        if (target.isConventionalInfantry()) return infantryDamage(game, shot, gun, target);
        if (!(target instanceof Mek) && gun.getType().hasAnyFlag(WeaponType.F_TASER, WeaponType.F_TSEMP)) {
            boolean taser = gun.getType().hasFlag(WeaponType.F_TASER);
            return target instanceof megamek.common.battleArmor.BattleArmor ? (taser ? 12 : 5) : taser ? 12 : 4;
        }
        if (!(target instanceof Mek) && gun.getType().getAmmoType() == AmmoType.AmmoTypeEnum.MEK_MORTAR
              && has(load, AmmoType.Munitions.M_ANTI_PERSONNEL)) return shells(gun.getType().getRackSize());
        int fire = target.tracksHeat() ? 0 : infernos(shot, gun);
        if (fire > 0) {
            boolean cold = target instanceof megamek.common.battleArmor.BattleArmor squad && squad.isFireResistant();
            return cold ? 0 : target instanceof megamek.common.units.Tank ? fire : fire * 2.5;
        }
        if (plasma(gun.getType()) >= 0 && !target.tracksHeat()) {
            boolean cold = target instanceof megamek.common.battleArmor.BattleArmor squad && squad.isFireResistant();
            return cold ? Math.max(0, gun.getType().getDamage()) / 2 : plasma(gun.getType());
        }
        if (!(target instanceof Mek) && has(load, AmmoType.Munitions.M_FRAGMENTATION, AmmoType.Munitions.M_COOLANT)) return 0;
        double damage = Compute.getExpectedDamage(game, shot, true);
        // Flak and the pellets of a Silver Bullet roll for hits, which getExpectedDamage does not see. So do the guns of an array.
        boolean lbx = load != null && (load.getType().getAmmoType() == AmmoType.AmmoTypeEnum.AC_LBX
              || load.getType().getAmmoType() == AmmoType.AmmoTypeEnum.AC_LBX_THB);
        if (has(load, AmmoType.Munitions.M_FLAK, AmmoType.Munitions.M_CLUSTER) && !lbx && gun.getType().getDamage() > 0) damage *= 0.63;
        if (gun.getType().hasFlag(WeaponType.F_MGA) && gun.getCurrentShots() > 1) damage *= 0.78 * gun.getCurrentShots();
        return damage;
    }

    static int designDamage(WeaponMounted gun) {
        var type = gun.getType();
        return type.getDamage() > 0 ? type.getDamage() : (int)Math.round(Math.max(0, type.getRackSize()) * 0.6);
    }

    static String battery(Entity unit) {
        var guns = new StringJoiner(",");
        for (var gun : unit.getWeaponList()) {
            var type = gun.getType();
            int damage = designDamage(gun);
            int near = type.getShortRange(), mid = type.getMediumRange(), far = type.getLongRange();
            if (damage > 0 && near >= 0 && near <= mid && mid <= far && far > 0)
                guns.add(damage + ":" + near + ":" + mid + ":" + far);
        }
        return guns.length() == 0 ? "-" : guns.toString();
    }
}
