package megamek.client.bot.princess;

import java.lang.reflect.Field;
import java.util.*;
import megamek.common.actions.EntityAction;
import megamek.common.actions.TorsoTwistAction;
import megamek.common.actions.WeaponAttackAction;
import megamek.common.equipment.WeaponMounted;
import megamek.common.game.Game;
import megamek.common.units.Entity;
import static megamek.client.bot.princess.FireWire.require;

/** Checks a volley on the local game without sending it. */
public final class FirePlan {
    private FirePlan() {}
    public record Checked(List<EntityAction> actions, List<Integer> targetNumbers, int weaponHeat) {}
    private static final Set<String> TYPES = Set.of("Small Laser","Medium Laser","Large Laser","PPC");

    private static Object twistMarker(Entity m) throws ReflectiveOperationException {
        // getAlreadyTwisted() misses a twist made in this phase.
        Field f=Entity.class.getDeclaredField("twistedPhase");
        f.setAccessible(true);
        return f.get(m);
    }
    static boolean ready(WeaponMounted w) {
        return !RideOrders.blocked(w) && w.isReady() && !w.isInoperable() && !w.isUsedThisRound() && !w.isBreached();
    }
    public static String snapshot(Game g, Entity a, String policy) throws ReflectiveOperationException {
        require(g.getEntity(a.getId())==a && !a.isDoomed() && !a.isDestroyed() && !a.getCrew().isDead(),"actor");
        require(a.getSecondaryFacing()==a.getFacing() && twistMarker(a)==null && !a.getArmsFlipped(),"prior twist or flip");
        require(a.getAmmo().isEmpty() && !a.getWeaponList().isEmpty(),"energy only");
        for(var seen:Collections.list(g.getActions())) require(seen.getEntityId()!=a.getId(),"already declared");
        var b=new StringBuilder(FireWire.snapshot(g,a,policy));
        b.append("HEAT\t").append(a.getId()).append('\t').append(a.heatBuildup)
         .append('\t').append(a.getHeatCapacity()).append("\t0\t0\n");
        Set<Integer> ids=new HashSet<>();
        for (var w:a.getWeaponList()) {
            int index=a.getEquipmentNum(w);
            require(ids.add(index) && index>=0 && a.getEquipment(index)==w && !w.isUsedThisRound(),"mount used or invalid");
            int loc=-1;
            for(int i=0;i<FireWire.LOC.length;i++) if (w.getLocation()==FireWire.LOC[i]) loc=i;
            String name=w.getType().getInternalName();
            require(loc>=0 && TYPES.contains(name),"unsupported weapon "+name);
            b.append("WEAPON\t").append(a.getId()).append('\t').append(index).append('\t')
             .append(loc).append('\t').append(name).append('\t').append(w.isRearMounted()?1:0)
             .append('\t').append(ready(w)?1:0).append('\n');
        }
        return b.append("END\n").toString();
    }

    public static Checked validate(Game g,Entity actor,String policy,String snapshot,String reply)
          throws ReflectiveOperationException {
        require(snapshot(g,actor,policy).equals(snapshot),"stale snapshot");
        require(reply.length()<=4096 && !reply.contains("\n") && !reply.contains("\r"),"response framing");
        String[] f=reply.split("\t",-1);
        int uid=actor.getId();
        require(f.length>=2 && f[1].equals(Integer.toString(uid)),"wrong actor");
        if(f.length==2 && f[0].equals("PASS")) return new Checked(List.of(),List.of(),0);
        require(f.length==6 && f[0].equals("FIRE"),"unsupported plan");
        int targetId=Integer.parseInt(f[2]), twist=Integer.parseInt(f[3]);
        Entity target=g.getEntity(targetId);
        require(target!=null && actor.isEnemyOf(target) && !target.isDoomed() && !target.isDestroyed()
                && !target.getCrew().isDead() && target.isDeployed() && target.getPosition()!=null,"invalid target");
        int original=actor.getSecondaryFacing();
        int facing=Math.floorMod(original+twist,6);
        require(twist>=-1 && twist<=1 && (twist==0 ||
              (actor.canChangeSecondaryFacing() && actor.isValidSecondaryFacing(facing))),"invalid twist");
        var commands=new ArrayList<EntityAction>();
        var tn=new ArrayList<Integer>();
        var mounts=new HashSet<Integer>();
        int heat=0;
        try {
            if(twist!=0) {
                actor.setSecondaryFacing(facing,false);
                require(actor.getSecondaryFacing()==facing,"twist failed");
                commands.add(new TorsoTwistAction(uid,facing));
            }
            for(String field:f[4].split(",",-1)) {
                int idx=Integer.parseInt(field);
                require(idx>=0 && idx<actor.getEquipment().size() && mounts.add(idx),"duplicate or invalid equipment");
                var mount=actor.getEquipment(idx);
                require(mount instanceof WeaponMounted w && actor.getWeaponList().contains(w)
                        && ready(w) && TYPES.contains(w.getType().getInternalName()),"invalid weapon");
                WeaponAttackAction shot=new WeaponAttackAction(uid,targetId,idx);
                int n=shot.toHit(g).getValue();
                require(n<=12 && n>=0,"unavailable shot "+idx+" TN "+n);
                heat=Math.addExact(heat,mount.getCurrentHeat());
                tn.add(n);
                commands.add(shot);
            }
            require(heat==Integer.parseInt(f[5]),"weapon heat mismatch");
        } finally {
            if(twist!=0) {
                actor.setSecondaryFacing(original,false);
                actor.setAlreadyTwisted(false);
            }
        }
        require(snapshot.equals(snapshot(g,actor,policy)),"state changed during validation");
        return new Checked(List.copyOf(commands),List.copyOf(tn),heat);
    }
}
