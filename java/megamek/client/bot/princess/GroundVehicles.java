package megamek.client.bot.princess;

import java.io.IOException;
import java.util.*;
import megamek.common.actions.*;
import megamek.common.board.Coords;
import megamek.common.compute.Compute;
import megamek.common.enums.MoveStepType;
import megamek.common.equipment.AmmoType;
import megamek.common.equipment.WeaponMounted;
import megamek.common.game.Game;
import megamek.common.moves.MovePath;
import megamek.common.options.OptionsConstants;
import megamek.common.units.Entity;
import megamek.common.units.EntityMovementMode;
import megamek.common.units.EntityMovementType;
import megamek.common.units.Mek;
import megamek.common.units.Tank;
import megamek.common.units.Terrains;
import megamek.common.units.VTOL;

/** Full ground sheets and legal order menus. No Mek conversion or speculative server sends. */
final class GroundVehicles {
    private GroundVehicles() {}

    static boolean enabled() { return KitCapabilities.enabled("megamek.bots.groundVehicles"); }
    static boolean ground(Entity e) {
        return enabled() && e instanceof Tank t && (!t.isSuperHeavy() || t instanceof VTOL && t.locations()<=7) && !t.isSupportVehicle()
            && !t.isTrailer() && (t instanceof VTOL ? t.getMovementMode().isVTOL()
                : t.getMovementMode().isTrackedWheeledOrHover())
            && !t.isAirborne() && !t.isOffBoard() && !t.getFailedEquipment().hasNext()
            && !t.hasNoControlSystems() && t.getAmmo().stream().allMatch(bin -> bin.getLocation()>=0
                || bin.getLocation()==Entity.LOC_NONE && t.getWeaponList().stream().filter(w -> w.getLinkedAmmo()==bin).count()==1);
    }
    static boolean orderRow(String row) {
        return enabled() && row!=null && row.length()<=8192 && (row.matches("J1\\t[0-9]+") || row.matches("[MFV]1\\t[0-9]+\\t[0-9LFRBCHUDAXYZ,:\\t-]+"));
    }
    static boolean flightSeat(Game g,int owner) {
        return enabled() && g.getEntitiesVector().stream()
            .noneMatch(e -> e.getOwnerId()==owner && !(e instanceof VTOL) && !e.isDoomed() && !e.isDestroyed());
    }
    // Close fire uses the same offer ballot as every other gun. The separate
    // targeting phase remains with Princess Fixed, including distant pieces.
    static boolean piece(WeaponMounted gun) {
        return gun.getType() instanceof megamek.common.weapons.artillery.ArtilleryWeapon
              && switch (gun.getType().getAmmoType()) {
                  case THUMPER, SNIPER, LONG_TOM -> true;
                  default -> false;
              };
    }

    static boolean commands(Entity e) {
        return ground(e) && e.getWeaponList().stream().noneMatch(w ->
              w.getType() instanceof megamek.common.weapons.artillery.ArtilleryWeapon && !piece(w));
    }

    static boolean fires(Entity e) {
        return commands(e) || WindowOrders.fighter(e) || enabled() && e instanceof Mek && Guests.is(e)
              && e.getWeaponList().stream().anyMatch(GroundVehicles::piece);
    }

    static boolean canClear(Entity e) {
        return commands(e) && e instanceof Tank t && t.canClearTurret() && !t.hasCrashedThisTurn()
              && !t.isShutDown() && t.getCrew().isActive() && !t.isCharging();
    }

    static boolean owned(Game g, int owner) {
        return enabled() && g.getEntitiesVector().stream().anyMatch(e -> e.getOwnerId() == owner
              && (commands(e) || g.getPhase().isFiring() && fires(e)) && MixedUnits.live(e));
    }

    static List<Entity> firingPool(UnifiedNativeBot bot, List<Entity> meks) {
        var game = bot.getGame();
        if (!enabled() || !MixedUnits.active(game)) return meks;
        var pool = new ArrayList<>(meks);
        for (var e : bot.getEntitiesOwned()) {
            if (fires(e) && MixedUnits.live(e) && !e.isDone() && e.isDeployed() && e.getPosition() != null
                  && !bot.isRefusedThisPhase(e) && BlindFire.eligible(game, e) && MixedTurns.available(game, e)) pool.add(e);
        }
        // An aircraft has its own direct-fire ballot. Do not mix a rough
        // shooter with the detailed vehicle protocol for the other actors.
        if (pool.stream().anyMatch(e -> !WindowOrders.fighter(e))) pool.removeIf(WindowOrders::fighter);
        return pool;
    }

    record Order(Entity actor, MovePath path, List<EntityAction> attacks, int secondary, String row) {}
    record Menu(String request, List<Order> orders) {
        Order select(String reply) throws IOException {
            String[] fields=reply.split("\t",-1);
            if (fields.length!=4 || !fields[0].equals("GROUND") || !fields[1].equals(request.startsWith("GROUND\t1\t")?"1":"2"))
                throw new IOException("ground reply version");
            int index=Integer.parseInt(fields[3]);
            if (index<0 || index>=orders.size()) throw new IOException("ground order index");
            var order=orders.get(index);
            if (order.actor().getId()!=Integer.parseInt(fields[2])) throw new IOException("ground actor mismatch");
            return order;
        }
    }
    /** Propose a real vehicle to the mixed ACT/WAIT ballot. The same actor must execute a successful WAIT. */
    static Entity candidate(UnifiedNativeBot bot, Entity other) {
        if (!commands(other)) return other;
        var g = bot.getGame();
        var turn = bot.getMyTurn();
        if (turn == null || MixedTurns.special(turn)) return other;
        var pool = bot.getEntitiesOwned().stream().filter(e -> commands(e) && !e.isDone() && MixedUnits.live(e)
              && MixedUnits.visible(g, e, other) && turn.isValid(e.getOwnerId(), e, g)
              && !bot.isRefusedThisPhase(e) && MixedTurns.available(g, e)).sorted(Comparator.comparingInt(Entity::getId)).toList();
        if (pool.size() < 2) return other;
        try {
            var menu = localMenu(g, pool, bot.nativeRole());
            var option = menu.select(bot.askNative(bot.verifiedExecutable().toString(), menu.request()));
            return option.actor();
        } catch (InterruptedException ex) {
            Thread.currentThread().interrupt();
            throw new IllegalStateException("vehicle activation interrupted", ex);
        } catch (Exception ex) {
            throw new IllegalStateException("vehicle activation", ex);
        }
    }

    /** MixedTurns owns the slot. Only plan for the chosen actor. */
    static Order choose(UnifiedNativeBot bot, Entity required) throws Exception {
        var g = bot.getGame();
        var turn = bot.getMyTurn();
        int seat = bot.getLocalPlayer().getId();
        if (!commands(required) || !g.getPhase().isMovement() || turn == null || !turn.isValid(seat, required, g)
              || !MixedTurns.available(g, required) || bot.isRefusedThisPhase(required)) throw new IOException("invalid vehicle turn");
        // Full round forecasts use the Mek decoder only on rosters it represents.
        boolean joint = !(required instanceof VTOL) && g.getEntitiesVector().stream().filter(MixedUnits::live)
              .allMatch(e -> MixedUnits.visible(g, e, required) && (ground(e) || MixedUnits.commanded(e)));
        var menu = joint ? menu(g, List.of(required), bot.nativeRole()) : localMenu(g, List.of(required), bot.nativeRole());
        String exe = bot.verifiedExecutable().toString();
        var result = menu.select(bot.askNative(exe, menu.request()));
        if (bot.getGame() != g || turn != bot.getMyTurn() || g.getEntity(required.getId()) != required
              || bot.isRefusedThisPhase(required) || !turn.isValid(seat, required, g) || required.isDone()
              || !MixedTurns.available(g, required) || !result.path().isMoveLegal()) throw new IOException("expired vehicle turn");
        return result;
    }

    private static Menu localMenu(Game g,List<? extends Entity> actors,String role) throws IOException {
        boolean move=g.getPhase().isMovement();
        if ((!move && !g.getPhase().isFiring()) || actors.isEmpty()) throw new IOException("wrong ground phase");
        var first=actors.getFirst();
        if (!role.equals("queen") && !role.equals("council") && actors.stream().anyMatch(VTOL.class::isInstance))
            throw new IOException("unsupported flight policy");
        var b=new StringBuilder("GROUND\t1\t").append(role).append(move?"\tMOVE\n":"\tFIRE\n")
            .append(TargetSheets.header(first));
        var enemies=new ArrayList<Entity>();
        for (var e:g.getEntitiesVector()) {
            if (!MixedUnits.live(e) || !MixedUnits.visible(g, e, first)) continue;
            if (ground(e)) TargetSheets.append(b,e,e.isEnemyOf(first),e.getOwnerId()==first.getOwnerId());
            if (e.isEnemyOf(first) && e.isTargetable()) enemies.add(e);
        }
        b.append("MENU\n");
        for (var e:enemies) {
            int power=0, range=0;
            for (var w:e.getWeaponList()) if (!w.isDestroyed() && !w.isMissing()) {
                power+=power(w,false);
                range=Math.max(range,w.getType().getRanges(w,null)[3]);
            }
            b.append("O1\t").append(e.getId()).append('\t').append(e.getPosition().getX()).append('\t')
                .append(e.getPosition().getY()).append('\t').append(Math.round(e.getWeight()*1000)).append('\t')
                .append(Math.max(1,e.getTotalArmor()+e.getTotalInternal())).append('\t').append(e.getCrew().getGunnery())
                .append('\t').append(range).append('\t').append(power).append('\t')
                .append(Math.max(0,Compute.getTargetMovementModifier(g,e.getId()).getValue())).append('\n');
        }
        if (move && actors.stream().anyMatch(VTOL.class::isInstance))
            for (var e:enemies) FlightOrders.threat(b,g,e);
        var orders=new ArrayList<Order>();
        for (Entity unit:actors) {
            if (!(unit instanceof Tank t)) throw new IOException("not a vehicle actor");
            if (!ground(t) || t.getOwnerId()!=first.getOwnerId()) throw new IOException("unsupported ground actor");
            for (var w:t.getWeaponList()) {
                if (w.isDestroyed() || w.isMissing() || FlightOrders.auxiliary(w)) continue;
                if (piece(w) || FlightOrders.range(w) <= 0 || power(w) <= 0) continue;
                if (move && t instanceof VTOL) {
                    b.append("FG1\t").append(t.getId()).append('\t').append(t.getEquipmentNum(w)).append('\t')
                        .append(w.isSponsonTurretMounted()?1:0).append('\t').append(FlightOrders.bands(w,true)).append('\n');
                } else b.append(w.isSponsonTurretMounted() ? "GS1\t" : "G1\t").append(t.getId()).append('\t').append(t.getEquipmentNum(w)).append('\t')
                    .append(FlightOrders.range(w)).append('\t').append(power(w)).append('\n');
            }
            if (move && t instanceof VTOL air) FlightOrders.paths(g,air,enemies,orders);
            else if (move) paths(g,t,enemies,orders);
            else GroundFire.volleys(g,t,enemies,orders,true);
        }
        Sideslip.append(b, g, orders);
        if (enemies.isEmpty() || orders.isEmpty() || b.length()>4_000_000) throw new IOException("ground menu unavailable");
        return new Menu(b.append("END\n").toString(),List.copyOf(orders));
    }
    static boolean supportedWeapon(WeaponMounted w) {
        return FlightOrders.range(w)>0 && power(w)>0 && !w.isPintleTurretMounted()
            && (w.getEntity() instanceof VTOL || !w.isOneShot() && !w.isSponsonTurretMounted());
    }
    // The host may retain an action on a unit after its target has gone.
    // Keep a fallen attacker busy for its forced miss, but exclude ended
    // charges and units no longer on this board (Core pp.78â€“80).
    static boolean pending(Game g, Entity unit) {
        var attack = unit.getDisplacementAttack();
        if (!(attack instanceof ChargeAttackAction || attack instanceof DfaAttackAction)
              || !MixedUnits.live(unit) || !unit.isDeployed() || unit.getPosition() == null) return false;
        var target = attack.getTarget(g);
        if (!(target instanceof Entity other)) return target != null;
        return MixedUnits.onMap(g, other, unit) && (!(attack instanceof ChargeAttackAction) || !other.isProne());
    }
    static Menu menu(Game g,List<? extends Entity> actors,String role) throws IOException {
        boolean move=g.getPhase().isMovement();
        if ((!move && !g.getPhase().isFiring()) || actors.isEmpty()) throw new IOException("wrong ground phase");
        var first=actors.getFirst();
        if (actors.stream().allMatch(VTOL.class::isInstance) && flightSeat(g,first.getOwnerId()))
            return localMenu(g,actors,role);
        var b=new StringBuilder("GROUND\t2\t").append(role).append(move?"\tMOVE\n":"\tFIRE\n")
            .append(TargetSheets.header(first));
        var enemies=new ArrayList<Entity>();
        var visible=new ArrayList<Entity>();
        for (var e:g.getEntitiesVector()) {
            if (!MixedUnits.live(e) || !MixedUnits.visible(g, e, first)) continue;
            if (ground(e)) TargetSheets.append(b,e,e.isEnemyOf(first),e.getOwnerId()==first.getOwnerId());
            else if (!MixedUnits.commanded(e)) throw new IOException("unsupported mixed unit");
            visible.add(e);
            if (e.isEnemyOf(first) && e.isTargetable()) enemies.add(e);
        }
        // Same terrain and live Mek sheets as the ordinary planner, including damage and ammo.
        // Use the same ordered, still-active declarations as ACT, MOVE and FIRE.
        String board = BotWire.snapshot(g,first,"GROUND",role).append("END\n").toString();
        boolean mixedC3 = board.contains("\nC3V1\t");
        b.append("BOARD\n").append(LeaguePhysical.withMovementOrders(g, board)).append("MENU\n");
        b.append("S2");
        for(int i=Math.max(0,g.getTurnIndex());i<g.getTurnsList().size();i++)
            b.append('\t').append(Sides.of(g,g.getTurnsList().get(i).playerId(),first));
        b.append('\n');
        for (var e:visible) {
            b.append("R2\t").append(e.getId()).append('\t').append(e.isEnemyOf(first)?1:0)
                .append('\t').append(e.isDone()?1:0).append('\t').append(Math.max(0,e.getWalkMP()))
                .append('\t').append(Math.max(0,Compute.getTargetMovementModifier(g,e.getId()).getValue()))
                .append('\t').append(e instanceof Mek?Math.max(0,e.getHeatCapacity()):0)
                .append('\t').append(pending(g,e)?1:0).append('\t').append(Math.round(e.getWeight()*1000)).append('\n');
            for (var w:e.getWeaponList()) {
                if (w.isDestroyed() || w.isMissing() || w.isJammed() || w.isBreached()) continue;
                // A committed shot remains in the public forecast even if the
                // client has already marked its gun used. Do not consult unannounced plans.
                boolean announced=g.getActionsVector().stream().anyMatch(action ->
                    action instanceof WeaponAttackAction shot && shot.getEntityId()==e.getId()
                    && shot.getWeaponId()==e.getEquipmentNum(w));
                if (!announced && (w.isFired() || w.isUsedThisRound())) continue;
                if (w.getType().hasFlag(megamek.common.equipment.WeaponType.F_AMS)
                    || w.getType().hasFlag(megamek.common.equipment.WeaponType.F_TAG)) continue;
                var ammo=w.getLinkedAmmo();
                boolean own=e.getOwnerId()==first.getOwnerId();
                if (!announced && ammo!=null && (own || ammo.getLocation()==Entity.LOC_NONE) && ammo.getUsableShotsLeft()<=0) continue;
                int damage=power(w,own);
                // A selected feed can change all four limits. Only our own feed is public to this planner.
                int[] brackets = mixedC3 && e.designatedComputer(0) != null
                      ? w.getType().getRanges(w, own ? ammo : null) : null;
                int reach = brackets == null ? w.getType().getLongRange() : brackets[3];
                if (damage==0 || reach<=0) continue;
                b.append(w.isSponsonTurretMounted() ? "GS2\t" : "G2\t").append(e.getId()).append('\t').append(e.getEquipmentNum(w)).append('\t')
                    .append(reach).append('\t').append(damage).append('\t')
                    .append(Math.max(0,w.getType().getHeat())).append('\t').append(w.isRearMounted()?1:0);
                if (brackets != null) {
                    b.append("\tC3R1\t").append(Math.max(0, brackets[0]))
                        .append('\t').append(brackets[1]).append('\t').append(brackets[2]);
                }
                b.append('\n');
            }
        }
        for (var a:Collections.list(g.getActions())) if (a instanceof WeaponAttackAction shot
              && g.getEntity(shot.getEntityId())!=null && g.getEntity(shot.getTargetId())!=null
              && shot.getTargetType()==megamek.common.units.Targetable.TYPE_ENTITY)
            b.append("D2\t").append(shot.getEntityId()).append('\t').append(shot.getTargetId()).append('\t')
                .append(shot.getWeaponId()).append('\n');
        var orders=new ArrayList<Order>();
        for (Entity t:actors) {
            if ((!ground(t) && !Wire6.mek(t)) || t.getOwnerId()!=first.getOwnerId()) throw new IOException("unsupported ground actor");
            if (move && t instanceof VTOL air) FlightOrders.paths(g,air,enemies,orders);
            else if (move) paths(g,t,enemies,orders);
            else GroundFire.volleys(g,t,enemies,orders);
        }
        Sideslip.append(b, g, orders);
        if (enemies.isEmpty() || orders.isEmpty() || b.length()>4_000_000) throw new IOException("ground menu unavailable");
        return new Menu(b.append("END\n").toString(),List.copyOf(orders));
    }
    static int power(WeaponMounted w) { return power(w,true); }
    static int power(WeaponMounted w,boolean own) {
        var type=w.getType();
        if (own && type.getDamage()<=0 && w.getEntity() instanceof VTOL && FlightOrders.launcherPower(w)>0)
            return FlightOrders.launcherPower(w);
        if (type.getDamage()>0) return type.getDamage();
        return switch(type.getAmmoType()) {
            case SRM, SRM_STREAK -> Math.round(type.getRackSize()*1.3f);
            case LRM, LRM_STREAK -> Math.round(type.getRackSize()*.65f);
            case MML, ATM, ROCKET_LAUNCHER -> Math.max(1,Math.round(type.getRackSize()*.65f));
            default -> 0;
        };
    }
    private record End(Coords at,int face,int elevation,boolean road,boolean reverse,boolean prone) {}
    private static void paths(Game g,Entity t,List<Entity> enemies,List<Order> out) {
        var queue=new PriorityQueue<MovePath>(Comparator.comparingInt(MovePath::getMpUsed)
            .thenComparingInt(p->p.getFinalCoords().getX()).thenComparingInt(p->p.getFinalCoords().getY())
            .thenComparingInt(MovePath::getFinalFacing).thenComparingInt(MovePath::length));
        var seen=new HashSet<End>();
        queue.add(new MovePath(g,t));
        while (!queue.isEmpty() && seen.size()<1536) {
            var p=queue.remove();
            var prev=p.getLastStep();
            if (!seen.add(new End(p.getFinalCoords(),p.getFinalFacing(),p.getFinalElevation(),
                prev==null || prev.isOnlyPavementOrRoad(),p.contains(MoveStepType.BACKWARDS),p.getFinalProne()))) continue;
            move(g,t,p,-1,0,out);
            if (t.isImmobile() || t.getWalkMP()==0 || p.length()>=48 || t.getCrew().isUnconscious() || t.isShutDown()) continue;
            if (t instanceof Tank && !p.getFinalHullDown() && g.getOptions().booleanOption(OptionsConstants.ADVANCED_GROUND_MOVEMENT_TAC_OPS_HULL_DOWN)
                    && g.getBoard().getHex(p.getFinalCoords()).containsTerrain(Terrains.FORTIFIED)) {
                var down=p.clone().addStep(MoveStepType.HULL_DOWN);
                if (down.isMoveLegal() && down.getFinalHullDown()) move(g,t,down,-1,0,out);
            }
            if (p.getFinalProne()) {
                if (t instanceof Mek && p.length()==0) {
                    var up=p.clone().addStep(MoveStepType.GET_UP);
                    if (up.isMoveLegal()) queue.add(up);
                }
                continue;
            }
            if (p.getHexesMoved()>0 && t.canCharge() && !p.contains(MoveStepType.BACKWARDS)) {
                for (var e:enemies) if (e.isDone() && e.getPosition().equals(p.getFinalCoords().translated(p.getFinalFacing()))) {
                    var q=p.clone().addStep(MoveStepType.CHARGE,e);
                    int tn=new ChargeAttackAction(t,e).toHit(g,q).getValue();
                    if (tn<=12 && q.isMoveLegal() && q.contains(MoveStepType.CHARGE))
                        move(g,t,q,e.getId(),Math.max(2,tn),out);
                }
            }
            for (var type:List.of(MoveStepType.FORWARDS,MoveStepType.TURN_LEFT,MoveStepType.TURN_RIGHT,MoveStepType.BACKWARDS)) {
                if ((type==MoveStepType.FORWARDS || type==MoveStepType.BACKWARDS)
                        && !g.getBoard().contains(p.getFinalCoords().translated((p.getFinalFacing()+(type==MoveStepType.FORWARDS?0:3))%6))) continue;
                var q=p.clone().addStep(type);
                if (q.isMoveLegal() && q.length()==p.length()+1 && q.getMpUsed()<=t.getRunMP()+1) queue.add(q);
            }
        }
        // The cheapest endpoints alone can fill the entire search before a
        // fast hover gets to use flank speed. Also sample long clear runs
        // straight ahead and after a bend. Keep the ordinary menu intact.
        if (seen.size() >= 1536 && t.getMovementMode() == EntityMovementMode.HOVER
                && t.getRunMP() >= 10 && !t.isImmobile() && !t.isShutDown()
                && !t.getCrew().isUnconscious() && t.mpUsed == 0) {
            var added = new HashSet<String>();
            for (var option : out) if (option.actor() == t) added.add(option.row());
            for (int initial : new int[]{0, -1, 1}) {
                var base = new MovePath(g,t);
                if (initial != 0) {
                    base.addStep(initial<0 ? MoveStepType.TURN_LEFT : MoveStepType.TURN_RIGHT);
                    if (!base.isMoveLegal()) continue;
                }
                for (int n=0; n<=Math.min(t.getRunMP(),48); n++) {
                    for (var turn : List.of(MoveStepType.TURN_LEFT, MoveStepType.TURN_RIGHT)) {
                        var q=base.clone().addStep(turn);
                        if (!q.isMoveLegal()) continue;
                        while (q.length()<48 && q.getMpUsed()<t.getRunMP()
                                && g.getBoard().contains(q.getFinalCoords().translated(q.getFinalFacing()))) {
                            int length=q.length();
                            q=q.clone().addStep(MoveStepType.FORWARDS);
                            if (q.length()!=length+1 || !q.isMoveLegal()) break;
                            if (q.getHexesMoved()>=10) longRun(g,t,q,out,added);
                        }
                    }
                    if (base.length()>=48 || base.getMpUsed()>=t.getRunMP()
                            || !g.getBoard().contains(base.getFinalCoords().translated(base.getFinalFacing()))) break;
                    int length=base.length();
                    base=base.clone().addStep(MoveStepType.FORWARDS);
                    if (base.length()!=length+1 || !base.isMoveLegal()) break;
                    if (base.getHexesMoved()>=10) longRun(g,t,base,out,added);
                }
            }
        }
    }
    private static void longRun(Game g,Entity t,MovePath p,List<Order> out,Set<String> added) {
        int before = out.size();
        move(g,t,p,-1,0,out);
        if (out.size() > before && !added.add(out.getLast().row())) out.removeLast();
    }
    private static void move(Game g,Entity t,MovePath p,int target,int tn,List<Order> out) {
        var path=new StringJoiner(",").setEmptyValue("-");
        int angle=t.getFacing(),distance=0,slips=0;
        boolean flank=p.getLastStepMovementType()==EntityMovementType.MOVE_RUN;
        // Keep a menu usable if the movement classifier offers a flank
        // path to a tank whose stunned crew can only move at cruise speed.
        if (flank && t instanceof Tank tank && tank.getStunnedTurns() > 0) return;
        for (var step:p.getStepVector()) {
            String code=switch(step.getType()) {
                case FORWARDS -> "F"; case BACKWARDS -> "B"; case TURN_LEFT -> "L";
                case TURN_RIGHT -> "R"; case CHARGE -> "C"; case HULL_DOWN -> "H"; case GET_UP -> "U"; default -> throw new IllegalStateException("ground step");
            };
            path.add(code+":"+step.getElevation());
            if (code.equals("F") || code.equals("B") || code.equals("C")) {
                // The check still happens on entry two, but even a failed
                // roll has zero drift there (AirborneVehicleCrashHandler).
                if (++distance>2 && flank && t.getMovementMode()==EntityMovementMode.HOVER && step.getFacing()!=angle) slips++;
                angle=step.getFacing();
            }
        }
        var pos=p.getFinalCoords();
        var h=g.getBoard().getHex(pos);
        int cover=Math.max(0,h.terrainLevel(Terrains.WOODS))+Math.max(0,h.terrainLevel(Terrains.SMOKE));
        String row=String.join("\t","M1",""+t.getId(),""+pos.getX(),""+pos.getY(),""+p.getFinalFacing(),
            ""+p.getMpUsed(),""+p.getHexesMoved(),flank?"2":p.length()==0?"0":"1",""+cover,""+slips,""+target,""+tn,path.toString());
        out.add(new Order(t,p,List.of(),-1,row));
    }
}
