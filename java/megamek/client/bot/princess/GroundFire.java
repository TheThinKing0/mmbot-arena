package megamek.client.bot.princess;

import java.util.*;
import megamek.common.actions.*;
import megamek.common.compute.Compute;
import megamek.common.compute.ComputeArc;
import megamek.common.equipment.AmmoType;
import megamek.common.equipment.WeaponType;
import megamek.common.game.Game;
import megamek.common.options.OptionsConstants;
import megamek.common.rolls.TargetRoll;
import megamek.common.units.Entity;
import megamek.common.units.Mek;
import megamek.common.units.Tank;

/** Compile direct-fire declarations. Never insert a test shot into the live game's history. */
final class GroundFire {
    private GroundFire() {}
    private record Shot(WeaponAttackAction action, int slot, int spend, int available, int tn, int power,
                        int heat, boolean secondTurret) {}

    static void volleys(Game game,Entity actor,List<Entity> enemies,List<GroundVehicles.Order> out) {
        volleys(game,actor,enemies,out,false);
    }
    static void volleys(Game game,Entity actor,List<Entity> enemies,List<GroundVehicles.Order> out,boolean flightV1) {
        int id=actor.getId();
        out.add(new GroundVehicles.Order(actor,null,List.of(),-1,"F1\t"+id+"\t-1\t-1\t-1\t-"));
        if (actor.isShutDown() || !actor.getCrew().isActive() || actor.isCharging()) return;
        Tank tank=actor instanceof Tank vehicle ? vehicle : null;
        if (tank!=null && (tank.getStunnedTurns()>0 || tank.hasCrashedThisTurn())) return;
        if (!flightV1 && tank!=null && tank.canClearTurret()) {
            out.add(new GroundVehicles.Order(actor,null,List.of(new UnjamTurretAction(id)),-1,"J1\t"+id));
        }
        int primary=actor.getSecondaryFacing(), secondary=tank==null?-1:tank.getDualTurretFacing();
        boolean twisted=actor.getAlreadyTwisted();
        boolean rotate=actor.canChangeSecondaryFacing();
        boolean dual=tank!=null && !tank.hasNoDualTurret();
        boolean rotateSecond=dual && !tank.isTurretLocked(tank.getLocTurret2());
        try {
            for (int a=0;a<(rotate?6:1);a++) {
                int f=(primary+a)%6;
                if (a!=0 && !actor.isValidSecondaryFacing(f)) continue;
                if (rotate) {
                    actor.setAlreadyTwisted(false);
                    actor.setSecondaryFacing(f,false);
                }
                for(int b=0;b<(rotateSecond?6:1);b++) {
                    int f2=dual?(secondary+b)%6:-1;
                    if (rotateSecond) tank.setDualTurretOffset((6+f2-tank.getFacing())%6);
                    var groups=new LinkedHashMap<Entity,List<Shot>>();
                    for (var e:enemies) {
                        var shots=new ArrayList<Shot>();
                        for (var w:actor.getWeaponList()) {
                            if (!w.canFire() || w.isUsedThisRound() || w.isFired()
                                    || w.getType().hasFlag(WeaponType.F_AMS)
                                    || w.getType().hasFlag(WeaponType.F_TAG)) continue;
                            var action=new WeaponAttackAction(id,e.getTargetType(),e.getId(),actor.getEquipmentNum(w));
                            var bin=w.getLinkedAmmo();
                            int spend=0,slot=-1,rounds=0;
                            if (w.getType().getAmmoType()!=AmmoType.AmmoTypeEnum.NA) {
                                if (bin==null) continue;
                                spend=Math.max(1,w.getCurrentShots()*w.getNWeapons());
                                rounds=bin.getUsableShotsLeft();
                                if (rounds<spend) continue;
                                slot=actor.getEquipmentNum(bin);
                                action.setAmmoId(slot);
                                action.setAmmoCarrier(id);
                                action.setAmmoMunitionType(bin.getType().getMunitionType());
                            }
                            int tn=action.toHit(game).getValue();
                            if (tn>12 || tn==TargetRoll.CHECK_FALSE) continue;
                            int power=FlightOrders.damage(game,action,w,e);
                            if (power<=0) continue;
                            shots.add(new Shot(action,slot,spend,rounds,Math.max(2,tn),power,
                                tank==null?Math.max(0,w.getType().getHeat()):0,dual && w.getLocation()==tank.getLocTurret2()));
                        }
                        if (!shots.isEmpty()) groups.put(e,shots);
                    }
                    int front=tank!=null && tank.hasNoTurret()?-1:f;
                    for(var x:groups.entrySet()) {
                        var one=x.getValue();
                        offer(actor,primary,secondary,front,f2,one,out,flightV1);
                        // Heat-limited Mek subsets, with the most damage per heat first.
                        if (actor instanceof Mek && one.size()>1) {
                            var sorted=new ArrayList<>(one);
                            sorted.sort(Comparator.comparingDouble((Shot s)->-s.power()/(1.+s.heat())));
                            for (int i=1;i<sorted.size();i++) offer(actor,primary,secondary,front,f2,sorted.subList(0,i),out,flightV1);
                        }
                        if (!dual) continue;
                        for(var y:groups.entrySet()) if (x!=y && x.getKey()!=y.getKey()) {
                            var pair=new ArrayList<Shot>();
                            for(var shot:one) if (!shot.secondTurret()) pair.add(shot);
                            int count=pair.size();
                            for(var shot:y.getValue()) if (shot.secondTurret()) pair.add(shot);
                            if (count==0 || count==pair.size()) continue;
                            // Core p.64, first forward target is primary. Preserve order within each group.
                            if (!front(actor,x.getKey()) && front(actor,y.getKey())) Collections.rotate(pair,-count);
                            offer(actor,primary,secondary,front,f2,pair,out,flightV1);
                        }
                    }
                }
            }
        } finally {
            if (rotate) {actor.setAlreadyTwisted(false);actor.setSecondaryFacing(primary,false);actor.setAlreadyTwisted(twisted);}
            if (rotateSecond) tank.setDualTurretOffset((6+secondary-tank.getFacing())%6);
        }
    }
    private static boolean front(Entity actor,Entity target) {
        return ComputeArc.isInArc(actor.getPosition(),actor.getSecondaryFacing(),target,actor.getForwardArc());
    }

    private static void offer(Entity actor,int old,int old2,int f,int f2,List<Shot> selected,List<GroundVehicles.Order> out,boolean flightV1) {
        var g=actor.getGame();
        var targets=selected.stream().map(s->g.getEntity(s.action().getTargetId())).distinct().toList();
        if (targets.size()>1 && (g.getOptions().booleanOption(OptionsConstants.ADVANCED_TAC_OPS_TANK_CREWS)
                || targets.get(1).isStealthActive())) return;
        var actions=new ArrayList<EntityAction>();
        if (f>=0 && f!=old) actions.add(new TorsoTwistAction(actor.getId(),f));
        var remaining=new HashMap<Integer,Integer>();
        var encoded=new StringJoiner(",");
        int first=-1;
        for (var s:selected) {
            var a=s.action();
            int tn=WirePhase.secondTarget(actor,g.getEntity(a.getTargetId()),targets,s.tn());
            if (tn>12) continue;
            if (s.slot()>=0) {
                int left=remaining.getOrDefault(s.slot(),s.available());
                if (left<s.spend()) continue;
                remaining.put(s.slot(),left-s.spend());
            }
            if (first<0) first=a.getTargetId();
            actions.add(a);
            encoded.add(a.getWeaponId()+":"+(s.slot()<0?"-":s.slot())+":"+s.spend()+":"+tn+":"+s.power()
                +(flightV1?"":":"+a.getTargetId()+":"+s.heat()));
            if (actor.isProne()) break;
        }
        if (first<0) return;
        String row="F1\t"+actor.getId()+"\t"+first+"\t"+f+"\t"+f2+"\t"+encoded;
        out.add(new GroundVehicles.Order(actor,null,List.copyOf(actions),f2==old2?-1:f2,row));
    }
}
