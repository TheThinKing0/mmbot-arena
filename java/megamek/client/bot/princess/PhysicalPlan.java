package megamek.client.bot.princess;

import java.util.Collections;
import megamek.client.bot.PhysicalOption;
import megamek.common.actions.KickAttackAction;
import megamek.common.actions.PunchAttackAction;
import megamek.common.game.Game;
import megamek.common.units.Entity;
import megamek.common.units.Mek;
import static megamek.client.bot.princess.FireWire.require;

/** PHYS1 request and reply. Checking a reply changes nothing on the real client. */
public final class PhysicalPlan {
    private PhysicalPlan() {}
    private static int offset(Entity u) {
        return Math.floorMod(u.getSecondaryFacing()-u.getFacing()+3,6)-3;
    }
    public static String snapshot(Game g,Entity a,String policy) {
        require(a!=null && g.getEntity(a.getId())==a && !a.isDestroyed() && !a.isDoomed()
                && !a.getCrew().isDead(),"physical actor");
        for(var action:Collections.list(g.getActions()))require(action.getEntityId()!=a.getId(),"prior declaration");
        var b=new StringBuilder(FireWire.snapshot(g,a,policy,true));
        for(var u:g.getEntitiesVector()){
            if(u.isDoomed() || u.isDestroyed() || u.getCrew().isDead())continue;
            require(!u.getArmsFlipped() && !u.isSpotting() && u.getDisplacementAttack()==null,"unsupported prior action");
            int twist=offset(u);
            require(Math.abs(twist)<=1 && (twist==0 || u.getAlreadyTwisted()),"inconsistent orientation");
            b.append("PHYSICAL\t").append(u.getId()).append('\t').append(twist).append('\t')
             .append(u.getAlreadyTwisted()?1:0).append('\t').append(Wire6.armBarred(u, Mek.LOC_LEFT_ARM)?1:0)
             .append('\t').append(Wire6.armBarred(u, Mek.LOC_RIGHT_ARM)?1:0).append('\n');
        }
        return b.append("END\n").toString();
    }
    private static void legal(int n) { require(n>=0 && n<=12,"illegal physical TN "+n); }
    private static void punch(Game g,Entity a,Entity t,int arm) {
        require(!Wire6.armBarred(a, arm==PunchAttackAction.LEFT?Mek.LOC_LEFT_ARM:Mek.LOC_RIGHT_ARM),"spent arm");
        legal(PunchAttackAction.toHit(g,a.getId(),t,arm,false).getValue());
    }
    /** A PASS is an empty vector. After an exception Princess Fixed plays the turn. */
    public static PhysicalOption validate(Game g,Entity a,String policy,String before,String reply) {
        require(snapshot(g,a,policy).equals(before),"stale physical offer");
        require(reply.length()<=1024 && !reply.contains("\n") && !reply.contains("\r"),"invalid reply");
        String[] f=reply.split("\t",-1);
        require(f.length>=2 && f[1].equals(Integer.toString(a.getId())),"wrong actor");
        if(f.length==2 && f[0].equals("PASS"))return new PhysicalOption(a);
        require(f.length==5 && f[0].equals("PHYS"),"unsupported physical order");
        var t=g.getEntity(Integer.parseInt(f[2]));
        require(t!=null && a.isEnemyOf(t) && t.isDeployed() && !t.isDoomed() && !t.isDestroyed()
                && !t.getCrew().isDead() && t.getPosition()!=null && a.getPosition().distance(t.getPosition())==1,"target");
        // The server drops an attack that follows a twist made in the Physical Attack Phase.
        require(Integer.parseInt(f[3])==offset(a),"requires a new physical twist");
        int type=switch(f[4]){
            case "KickLeft" -> PhysicalOption.KICK_LEFT;
            case "KickRight" -> PhysicalOption.KICK_RIGHT;
            case "PunchLeft" -> PhysicalOption.PUNCH_LEFT;
            case "PunchRight" -> PhysicalOption.PUNCH_RIGHT;
            case "PunchBoth" -> PhysicalOption.PUNCH_BOTH;
            default -> throw new IllegalArgumentException("unsupported physical kind");
        };
        if(type==PhysicalOption.KICK_LEFT || type==PhysicalOption.KICK_RIGHT){
            boolean left=type==PhysicalOption.KICK_LEFT;
            require(!a.weaponFiredFrom(left?Mek.LOC_LEFT_LEG:Mek.LOC_RIGHT_LEG),"spent leg");
            legal(KickAttackAction.toHit(g,a.getId(),t,left?KickAttackAction.LEFT:KickAttackAction.RIGHT).getValue());
        }else{
            if(type!=PhysicalOption.PUNCH_RIGHT)punch(g,a,t,PunchAttackAction.LEFT);
            if(type!=PhysicalOption.PUNCH_LEFT)punch(g,a,t,PunchAttackAction.RIGHT);
        }
        require(snapshot(g,a,policy).equals(before),"physical preview changed state");
        return new PhysicalOption(a,t,0.0,type,null);
    }
}
