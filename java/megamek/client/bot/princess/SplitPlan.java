package megamek.client.bot.princess;

import java.io.*;
import java.util.*;
import megamek.common.Player;
import megamek.common.actions.EntityAction;
import megamek.common.actions.WeaponAttackAction;
import megamek.common.board.Board;
import megamek.common.equipment.WeaponMounted;
import megamek.common.game.Game;
import megamek.common.game.GameTurn;
import megamek.common.options.GameOptions;
import megamek.common.planetaryConditions.PlanetaryConditions;
import megamek.common.units.Entity;

/** Checks a volley split over two targets. Only direct energy shots without a twist. */
public final class SplitPlan {
    private SplitPlan() {}
    private static void check(boolean ok,String message) {
        if(!ok)throw new IllegalArgumentException(message);
    }
    private record Shot(int target,int mount,int tn) {}
    private record Frame(Board board,GameOptions options,PlanetaryConditions weather,
                         ArrayList<Player> players,ArrayList<Entity> units) implements Serializable {}

    // A private copy of the game. Only local objects pass through this stream.
    private static Game isolated(Game original,Entity actor) throws IOException,ClassNotFoundException {
        Frame frame=new Frame(original.getBoard(actor),original.getOptions(),original.getPlanetaryConditions(),
                              new ArrayList<>(original.getPlayersList()),new ArrayList<>(original.getEntitiesVector()));
        ByteArrayOutputStream bytes=new ByteArrayOutputStream();
        try(var out=new ObjectOutputStream(bytes)){out.writeObject(frame);}
        Frame copy;
        try(var in=new ObjectInputStream(new ByteArrayInputStream(bytes.toByteArray()))){
            copy=(Frame)in.readObject();
        }
        Game g=new Game();
        g.setOptions(copy.options());
        g.setBoard(copy.board());
        g.setPlanetaryConditions(copy.weather());
        for(Player p:copy.players())g.addPlayer(p.getId(),p);
        for(Entity e:copy.units())g.addEntity(e,false);
        g.setupTeams();
        g.setCurrentRound(original.getCurrentRound());
        g.setPhase(original.getPhase());
        g.setTurnVector(List.of(new GameTurn(actor.getOwnerId())));
        g.resetTurnIndex();g.changeToNextTurn();
        check(g.getBoard()!=original.getBoard(actor) && g.getEntity(actor.getId())!=actor
              && !g.getActions().hasMoreElements(),"shared preview state");
        return g;
    }

    /** Reply: SPLIT actor relativeTwist heat target,mount,tn;target,mount,tn;... First target first; mounts ascend within
     *  a target. */
    public static FirePlan.Checked validate(Game original,Entity actor,String policy,String snapshot,String reply)
            throws ReflectiveOperationException,IOException {
        check(reply.length()<=1024 && !reply.contains("\n") && !reply.contains("\r"),"response framing");
        String[] f=reply.split("\t",-1);
        int id=actor.getId();
        check(f.length==5 && f[0].equals("SPLIT") && f[1].equals(Integer.toString(id)) && f[2].equals("0"),
              "split actor or twist");
        check(snapshot.equals(FirePlan.snapshot(original,actor,policy)),"stale offer");
        Game g=isolated(original,actor);
        var a=g.getEntity(id);
        check(snapshot.equals(FirePlan.snapshot(g,a,policy)),"copy drift");
        // Awesome layout only. MegaMek's equipment numbers differ from the program's weapon slots.
        check(a.getShortNameRaw().equals("Awesome AWS-8Q"),"unsupported layout");
        int[] equipment={23,16,20,10};
        String[] names={"Small Laser","PPC","PPC","PPC"};
        int[] loc={0,2,3,5};
        Map<Integer,Integer> slots=new HashMap<>();
        for(int i=0;i<equipment.length;i++){
            var item=a.getEquipment(equipment[i]);
            check(item instanceof WeaponMounted w && a.getWeaponList().contains(w) && FirePlan.ready(w)
                  && w.getType().getInternalName().equals(names[i]) && w.getLocation()==FireWire.LOC[loc[i]]
                  && !w.isRearMounted(),"weapon identity or readiness");
            slots.put(equipment[i],i);
        }
        int heat=0,previous=-1,lastSlot=-1;
        Set<Integer> targets=new HashSet<>(), used=new HashSet<>();
        List<Shot> shots=new ArrayList<>();
        for(String entry:f[4].split(";",-1)){
            check(entry.matches("[0-9]+,[0-9]+,[0-9]+"),"malformed shot");
            String[] q=entry.split(",");
            Shot shot=new Shot(Integer.parseInt(q[0]),Integer.parseInt(q[1]),Integer.parseInt(q[2]));
            Entity t=g.getEntity(shot.target());
            check(t!=null && t.isDeployed() && !t.isDestroyed() && !t.isDoomed() && !t.getCrew().isDead()
                    && a.isEnemyOf(t) && t.getPosition()!=null,"invalid target");
            if(previous!=shot.target()){
                check(targets.add(shot.target()) && targets.size()<=2,"noncontiguous group");
                previous=shot.target();
                lastSlot=-1;
            }
            check(slots.containsKey(shot.mount()) && used.add(shot.mount())
                    && slots.get(shot.mount())>lastSlot,"mount order or reuse");
            lastSlot=slots.get(shot.mount());
            heat+=a.getEquipment(shot.mount()).getCurrentHeat();
            shots.add(shot);
            g.addAction(new WeaponAttackAction(id,shot.target(),shot.mount()));
        }
        check(targets.size()==2 && heat==Integer.parseInt(f[3]),"heat or target count");
        var staged=Collections.list(g.getActions());
        check(staged.size()==shots.size(),"shot count");
        List<EntityAction> actions=new ArrayList<>();
        List<Integer> numbers=new ArrayList<>();
        for(int i=0;i<shots.size();i++){
            Shot expected=shots.get(i);
            var action=(WeaponAttackAction)staged.get(i);
            check(action.getEntityId()==id && action.getTargetId()==expected.target()
                    && action.getWeaponId()==expected.mount(),"reordered attack");
            int n=action.toHit(g).getValue();
            check(n==expected.tn() && n>=2 && n<=12,"unavailable or wrong ordered TN");
            numbers.add(n);
            actions.add(new WeaponAttackAction(id,expected.target(),expected.mount()));
        }
        check(FirePlan.snapshot(original,actor,policy).equals(snapshot),"stale plan");
        return new FirePlan.Checked(List.copyOf(actions),List.copyOf(numbers),heat);
    }
}
