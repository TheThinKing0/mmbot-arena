package megamek.client.bot.princess;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import megamek.common.ECMInfo;
import megamek.common.actions.WeaponAttackAction;
import megamek.common.battleArmor.BattleArmor;
import megamek.common.equipment.WeaponMounted;
import megamek.common.game.Game;
import megamek.common.rolls.TargetRoll;
import megamek.common.units.Entity;
import megamek.common.units.Infantry;

/** Expand declarations on a detached rules view. No action is published to the live game. */
final class SquadVolley {
    private SquadVolley() {}

    static boolean special(String name) {
        return switch (name) {
            case Infantry.SWARM_MEK, Infantry.LEG_ATTACK, Infantry.STOP_SWARM, Infantry.SWARM_WEAPON_MEK -> true;
            default -> false;
        };
    }

    static int value(Entity e) {
        int armour=Math.max(0,e.getTotalArmor()), structure=Math.max(0,e.getTotalInternal());
        int battery=0;
        for (var gun:e.getWeaponList()) if (gun.isReady() && !gun.isInoperable()
                && (gun.getLinkedAmmo()==null || gun.getLinkedAmmo().getUsableShotsLeft()>0)
                && !special(gun.getType().getInternalName()))
            battery+=Math.max(0,MixedFire.designDamage(gun));
        if (e instanceof megamek.common.units.Mek) battery+=Math.round((float)e.getWeight()/5);
        // Public combat power and vulnerability. No opponent policy, ID, or private loadout score.
        return Math.min(300, 70+Math.min(110,battery*2)+1200/Math.max(10,armour+structure));
    }

    static WeaponAttackAction shot(Entity a, Entity t, WeaponMounted w) {
        var action=new WeaponAttackAction(a.getId(),t.getId(),a.getEquipmentNum(w));
        var bin=w.getLinkedAmmo();
        if (bin!=null) {
            action.setAmmoId(a.getEquipmentNum(bin));
            action.setAmmoCarrier(a.getId());
            action.setAmmoMunitionType(bin.getType().getMunitionType());
        }
        return action;
    }

    static int tn(Game g, WeaponAttackAction action) {
        return tn(g,action,null);
    }

    static int tn(Game g, WeaponAttackAction action, List<ECMInfo> ecm) {
        int n=(ecm==null ? action.toHit(g) : action.toHit(g,ecm)).getValue();
        if (n==TargetRoll.AUTOMATIC_SUCCESS) return 2;
        if (n==TargetRoll.CHECK_FALSE || n==TargetRoll.IMPOSSIBLE || n==TargetRoll.AUTOMATIC_FAIL || n>12) return 99;
        return Math.max(2,n);
    }

    static int damage(Game g, Entity a, Entity t, WeaponMounted w, WeaponAttackAction shot) {
        var name=w.getType().getInternalName();
        if (a instanceof BattleArmor ba) {
            switch(name) {
                case Infantry.LEG_ATTACK: return 100*(4+ba.getVibroClaws()+(ba.hasMyomerBooster()?2*ba.getSquadSize():0));
                case Infantry.SWARM_MEK, Infantry.SWARM_WEAPON_MEK: return 100*ba.calculateSwarmDamage();
                case Infantry.STOP_SWARM: return 0;
            }
        }
        // Conventional infantry damage is random in Compute.getExpectedDamage.
        double amount=MixedFire.expected(g,shot,w,t);
        if (a instanceof BattleArmor squad && (w.isSquadSupportWeapon() || w.getLocation()!=0)) {
            // Compute applies the whole-squad hits column even to a single support mount.
            int strength=squad.getShootingStrength();
            double hits=0;
            for (int roll=2;roll<=12;roll++) hits+=(6-Math.abs(7-roll))*
                    megamek.common.compute.Compute.calculateClusterHitTableAmount(roll,strength)/36.;
            amount/=Math.max(1,hits);
        }
        return Double.isFinite(amount)?(int)Math.max(0,Math.round(amount*100)):0;
    }

    static boolean available(Entity actor, Entity target, WeaponMounted w) {
        if (!w.isReady() || w.isInoperable() || w.isUsedThisRound() || RideOrders.blocked(w)) return false;
        if (w.getLinkedAmmo()!=null && w.getLinkedAmmo().getUsableShotsLeft()<=0) return false;
        String name=w.getType().getInternalName();
        boolean attached=actor.getSwarmTargetId()!=Entity.NONE;
        if (attached && actor.getSwarmTargetId()!=target.getId()) return false;
        return attached==(name.equals(Infantry.SWARM_WEAPON_MEK)||name.equals(Infantry.STOP_SWARM));
    }

    static int cost(WeaponMounted w) {
        return w.getLinkedAmmo()==null?0:Math.max(1,w.getCurrentShots()*w.getNWeapons());
    }

    // A row is a whole legal declaration. The numeric values are only used for scoring.
    static void offer(Game view, BattleArmor a, List<Entity> foes, List<SquadOrders.Option> options) {
        var guns=a.getWeaponList();
        extend(view,a,foes,guns,0,new ArrayList<>(),new HashMap<>(),"",options);
    }

    private static void extend(Game view, BattleArmor a, List<Entity> foes, List<WeaponMounted> guns,
            int first, ArrayList<WeaponAttackAction> prior, Map<Integer,Integer> used, String prefix,
            List<SquadOrders.Option> options) {
        for(int k=first;k<guns.size();k++) {
            var w=guns.get(k);
            boolean alone=special(w.getType().getInternalName());
            if (alone && !prior.isEmpty()) continue;
            for (var target:foes) {
                if (!available(a,target,w)) continue;
                var action=shot(a,target,w);
                var bin=w.getLinkedAmmo();
                int key=bin==null?-1:action.getAmmoId(), spend=cost(w), stock=bin==null?0:bin.getUsableShotsLeft();
                int before=used.getOrDefault(key,0);
                if (before+spend>stock) continue;
                int roll=tn(view,action);
                if (roll>12) continue;
                int points=damage(view,a,target,w,action);
                if (!alone && points==0) continue;
                if (options.size()>=4096) throw new IllegalArgumentException("squad menu exceeds worker limit");
                String item=target.getId()+":"+action.getWeaponId()+":"+key+":"+roll+":"+points+":"+spend+":"+stock;
                String row=prefix.isEmpty()?item:prefix+","+item;
                prior.add(action);
                used.put(key,before+spend);
                view.addAction(action);
                try {
                    options.add(new SquadOrders.Option(null,List.copyOf(prior),"PACK\t"+row));
                    if (!alone) extend(view,a,foes,guns,k+1,prior,used,row,options);
                } finally {
                    view.removeAction(action);
                    used.put(key,before);
                    prior.removeLast();
                }
            }
        }
    }

    /** Rebuild only the chosen prefix. Reject changes of identity, ammo, cost or legality.
     * Never compare an expected damage or a fresh die roll. */
    static boolean valid(Game view, Entity a, List<WeaponAttackAction> shots) {
        var seen=new java.util.HashSet<Integer>();
        var spend=new HashMap<Integer,Integer>();
        var staged=new ArrayList<WeaponAttackAction>();
        try {
            for(var old:shots) {
                var t=view.getEntity(old.getTargetId());
                if (old.getEntityId()!=a.getId() || t==null || !a.isEnemyOf(t) || !MixedUnits.visible(view,t,a)
                        || !seen.add(old.getWeaponId()) || !(a.getEquipment(old.getWeaponId()) instanceof WeaponMounted w)
                        || !available(a,t,w) || shots.size()>1 && special(w.getType().getInternalName())) return false;
                var action=shot(a,t,w);
                if (action.getAmmoId()!=old.getAmmoId() || !action.getAmmoMunitionType().equals(old.getAmmoMunitionType())) return false;
                if (w.getLinkedAmmo()!=null && spend.merge(action.getAmmoId(),cost(w),Integer::sum)>w.getLinkedAmmo().getUsableShotsLeft()) return false;
                if (tn(view,action)>12) return false;
                view.addAction(action);
                staged.add(action);
            }
            return true;
        } finally {
            staged.forEach(view::removeAction);
        }
    }
}
