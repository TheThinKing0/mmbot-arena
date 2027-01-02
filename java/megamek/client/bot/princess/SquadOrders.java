package megamek.client.bot.princess;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.stream.Collectors;
import megamek.common.actions.WeaponAttackAction;
import megamek.common.battleArmor.BattleArmor;
import megamek.common.board.Coords;
import megamek.common.compute.Compute;
import megamek.common.compute.ComputeECM;
import megamek.common.enums.MoveStepType;
import megamek.common.game.Game;
import megamek.common.moves.MovePath;
import megamek.common.rolls.TargetRoll;
import megamek.common.units.Entity;
import megamek.common.units.EntityMovementMode;
import megamek.common.units.Infantry;
import megamek.common.units.Mek;
import megamek.common.units.Terrains;

/** Local, request-scoped indices. Never construct a path or an attack from worker-supplied coordinates. */
final class SquadOrders {
    static boolean enabled() { return KitCapabilities.enabled("megamek.bots.battleArmor"); }

    // No remaining enemy. The native client sends the empty order itself,
    // even when there was no menu to ask the worker about.
    static boolean ownsPass(Entity unit) {
        return enabled() && unit instanceof BattleArmor squad && supported(squad);
    }

    static boolean beside(Game game, int owner) {
        return enabled() && MixedUnits.active(game) && game.getEntitiesVector().stream().anyMatch(e ->
              e instanceof BattleArmor a && a.getOwnerId() == owner && MixedUnits.live(a)
              && a.isDeployed() && !a.isHidden() && a.getPosition() != null
              && (a.getMovementMode() == EntityMovementMode.INF_LEG || a.getMovementMode() == EntityMovementMode.INF_JUMP));
    }

    static BattleArmor candidate(UnifiedNativeBot bot, Game game, megamek.common.game.GameTurn turn) {
        if (!enabled() || !MixedUnits.active(game) || turn == null || MixedTurns.special(turn)
                || TargetMenu.excluded(game)) return null;
        int owner=bot.getLocalPlayer().getId();
        return game.getEntitiesVector().stream().filter(BattleArmor.class::isInstance).map(BattleArmor.class::cast)
                .filter(a -> a.getOwnerId()==owner && supported(a) && turn.isValid(owner,a,game)
                        && MixedTurns.available(game,a) && !bot.isRefusedThisPhase(a))
                .max(java.util.Comparator.comparingInt(BattleArmor::getShootingStrength)).orElse(null);
    }

    // MoveStep rejects every movement step while swarming. The choice to
    // release remains in the firing menu alongside a continuing swarm strike.
    static Option attachedHold(Game game, BattleArmor a) {
        if (!game.getPhase().isMovement() || a.getSwarmTargetId()==Entity.NONE) return null;
        var path=new MovePath(game,a);
        var at=path.getFinalCoords();
        return new Option(path,List.of(),"MOVE\t"+at.getX()+"\t"+at.getY());
    }

    // The lobby has no position or turn yet.
    static boolean supportedDesign(BattleArmor a) {
        return !a.getFailedEquipment().hasNext()
            && (a.getMovementMode() == EntityMovementMode.INF_LEG || a.getMovementMode() == EntityMovementMode.INF_JUMP);
    }

    static boolean supported(BattleArmor a) {
        return a.isDeployed() && !a.isOffBoard() && a.getPosition() != null && !a.isHidden()
            && !a.isDoomed() && !a.isDestroyed() && !a.isDone() && a.getTransportId() == Entity.NONE
            && a.getImprovedMagneticPulseDisabledTroopers() == 0 && supportedDesign(a);
    }

    record Option(MovePath path, List<WeaponAttackAction> shots, String row) {
        WeaponAttackAction shot() { return shots.isEmpty()?null:shots.getFirst(); }
        String summary() {
            if (path!=null) return "BA2 "+row.split("\t")[1]+" "+row.split("\t")[2]+" "+path.getMpUsed();
            if (shots.isEmpty()) return "BA2 PASS";
            return "BA2 FIRE "+shots.stream().map(s->s.getTargetId()+":"+s.getWeaponId()+":"+s.getAmmoId())
                    .collect(Collectors.joining(","));
        }
    }
    record Menu(BattleArmor actor, String request, List<Option> options, Object reports, int round, int turn, MixedFire.Ticket ticket) {
        Option resolve(Game game, String reply) {
            String[] fields=reply.split("\\t",-1);
            var current = game.getEntity(actor.getId());
            boolean same = ticket == null ? game.getTurnIndex() == turn && current == actor
                    && game.getTurn() != null && game.getTurn().isValid(actor.getOwnerId(),actor,game)
                    : current != null && ticket.game() == game && ticket.current(current);
            if (!same || game.getAllReports()!=reports || game.getCurrentRound()!=round
                    || fields.length!=3 || !fields[0].equals("BA2") || Integer.parseInt(fields[1])!=actor.getId()
                    || !(current instanceof BattleArmor ba) || !supported(ba) || !MixedTurns.available(game,current)
                    || MixedTurns.special(BlindFire.turn(game,actor.getOwnerId())))
                throw new IllegalArgumentException("stale squad order");
            var result=options.get(Integer.parseInt(fields[2]));
            if(result.path()!=null) {
                if(!game.getPhase().isMovement() || !result.path().isMoveLegal())
                    throw new IllegalArgumentException("illegal squad movement");
            } else {
                if(!game.getPhase().isFiring() || TargetMenu.excluded(game))
                    throw new IllegalArgumentException("not an ordinary firing turn");
                var view=rulesView(game,actor);
                if(!SquadVolley.valid(view,view.getEntity(actor.getId()),result.shots())
                        || !MixedFire.present(game,current,result.shots()))
                    throw new IllegalArgumentException("stale squad volley");
            }
            return result;
        }
    }

    private static Game rulesView(Game game, BattleArmor actor) {
        // Never consult an enemy's current twist, done bit, ammo or pending shots in private fire.
        return BlindFire.active(game) ? BlindFire.mixedView(game,actor) : MixedFire.copy(game,actor.getOwnerId());
    }

    static Menu menu(Game game,BattleArmor actor,String role) {
        if(!supported(actor) || (game.getPhase().isSimultaneous(game) && !BlindFire.active(game))
                || MixedTurns.special(BlindFire.turn(game,actor.getOwnerId())))
            throw new IllegalArgumentException("unsupported squad turn");
        var ticket=game.getPhase().isFiring() ? MixedFire.ticket(game,List.of(actor)) : null;
        Object reports=game.getAllReports();
        int round=game.getCurrentRound(), turn=game.getTurnIndex();
        var view=rulesView(game,actor);
        var a=(BattleArmor)view.getEntity(actor.getId());
        var foes=view.getEntitiesVector().stream().filter(e->a.isEnemyOf(e) && e.isTargetable()
                && MixedUnits.visible(view,e,a) && MixedUnits.live(e)).toList();
        var out=new StringBuilder("BA2\t"+role+"\t"+a.getId()+"\t"+game.getPhase().name()+"\n");
        for(var e:foes) {
            out.append("E2\t"+e.getId()+"\t"+e.getPosition().getX()+"\t"+e.getPosition().getY()+"\t"+e.getJumpMP()
                    +"\t"+(Math.max(0,e.getTotalArmor())+Math.max(0,e.getTotalInternal()))+"\t"+SquadVolley.value(e)
                    +"\t"+(e instanceof Mek?1:0)+"\n");
        }
        out.append(TargetSheets.header(a));
        TargetSheets.append(out,a,false);
        var choices=new ArrayList<Option>();
        if(game.getPhase().isMovement() && a.mpUsed==0 && a.getSwarmTargetId()==Entity.NONE) {
            paths(game,actor,choices,view,a,foes);
        } else if (game.getPhase().isFiring()) {
            choices.add(new Option(null,List.of(),"PASS"));
            SquadVolley.offer(view,a,foes,choices);
        } else throw new IllegalArgumentException("unsupported squad phase");
        if(choices.isEmpty()) throw new IllegalArgumentException("no legal path");
        for(var choice:choices) out.append("O1\t").append(choice.row()).append('\n');
        return new Menu(actor,out.append("END\n").toString(),List.copyOf(choices),reports,round,turn,ticket);
    }

    // Evaluate actual lines, ranges and movement modifiers on a detached board view.
    // The enemy battery is the public generic threat for every player.
    private static String forecast(Game view,BattleArmor a,List<Entity> enemies,MovePath path) {
        var old=a.getOccupiedCoords();
        a.setPosition(path.getFinalCoords());
        a.setElevation(path.getFinalElevation());
        a.setFacing(path.getFinalFacing());
        a.delta_distance=path.getHexesMoved();
        a.mpUsed=path.getMpUsed();
        a.moved=path.getLastStepMovementType();
        if(a.moved==null) a.moved=megamek.common.units.EntityMovementType.MOVE_NONE;
        view.updateEntityPositionLookup(a,old);
        // The squad may carry ECM. Rebuild the fields after each move, then
        // let every shot trace its own line through the same fields.
        var ecm=ComputeECM.computeAllEntitiesECMInfo(view.getEntitiesVector());
        double danger=0, opportunity=0, next=0;
        var building=Compute.isInBuilding(view,a)?view.getBoard(a).getBuildingAt(a.getPosition()):null;
        var structure=building==null?null:new megamek.common.units.BuildingTarget(a.getPosition(),view.getBoard(a),false);
        int reach=Math.max(a.getWalkMP(),a.getJumpMP());
        int range=a.getWeaponList().stream().filter(w -> w.isReady() && !w.isInoperable()
                && !SquadVolley.special(w.getType().getInternalName())
                && (w.getLinkedAmmo()==null || w.getLinkedAmmo().getUsableShotsLeft()>0))
                .mapToInt(w->w.getType().getMediumRange()).max().orElse(0);
        for(var t:enemies) {
            int d=t.getPosition().distance(a.getPosition());
            double value=SquadVolley.value(t)/100.;
            if (t.isTargetable() && !(t instanceof megamek.common.units.EjectedCrew)) {
                double volley=0,alternative=0;
                for(var w:a.getWeaponList()) {
                    if(!SquadVolley.available(a,t,w)) continue;
                    var action=SquadVolley.shot(a,t,w);
                    int tn=SquadVolley.tn(view,action,ecm);
                    if(tn<=12) {
                        double score=Compute.oddsAbove(tn)*SquadVolley.damage(view,a,t,w,action)/10000.;
                        if(SquadVolley.special(w.getType().getInternalName())) alternative=Math.max(alternative,score);
                        else volley+=score;
                    }
                }
                opportunity=Math.max(opportunity,Math.max(volley,alternative)*value);
                // A suit out of range contributes only after it can close again.
                // Price the two anti-Mek choices separately, with the actual
                // declaration rolls above taking over once in contact.
                double delay=Math.max(0,d-reach-range)/(double)Math.max(1,reach);
                double pressure=0;
                if (a.canMakeAntiMekAttacks() && t instanceof Mek && d>0 && d<=reach) {
                    int n=a.getShootingStrength(), skill=a.getCrew().getPiloting();
                    int legRoll=skill+switch(n) { case 1 -> 7; case 2 -> 5; case 3 -> 2; default -> 0; };
                    double leg=Compute.oddsAbove(legRoll)*(4+a.getVibroClaws()+3.5);
                    double swarm=Compute.oddsAbove(skill+(n>=4?2:5))*Math.max(0,a.calculateSwarmDamage()*1.6+2.5-t.getJumpMP());
                    pressure=Math.max(leg,swarm)/(t.isDone()?200.:350.);
                }
                double available=a.getShootingStrength()/(1.+delay);
                next=Math.max(next,value*(pressure+available));
            }
            if (t.isShutDown() || t.getCrew()==null || !t.getCrew().isActive()) continue;
            if (t instanceof Mek && d<=1 && !Compute.isInBuilding(view,a))
                danger+=t.getWeight()/5.*Compute.oddsAbove(t.getCrew().getPiloting()+4)/100.;
            for(var w:t.getWeaponList()) {
                if(!SquadVolley.available(t,a,w) || w.curMode().isIndirect()) continue;
                var action=SquadVolley.shot(t,a,w);
                int tn=SquadVolley.tn(view,action,ecm);
                double direct=tn<=12?Compute.oddsAbove(tn)*SquadVolley.damage(view,t,a,w,action)/10000.:0;
                // An outside gun may be unable to target the suits but able to
                // hit the structure. Use the same occupant share as the server.
                double through=0;
                if (structure!=null && !Compute.isInSameBuilding(view,t,a)
                        && !SquadVolley.special(w.getType().getInternalName())) {
                    var shot=new WeaponAttackAction(t.getId(),structure.getTargetType(),structure.getId(),t.getEquipmentNum(w));
                    if (w.getLinkedAmmo()!=null) {
                        shot.setAmmoId(action.getAmmoId());
                        shot.setAmmoCarrier(t.getId());
                        shot.setAmmoMunitionType(action.getAmmoMunitionType());
                    }
                    int roll=SquadVolley.tn(view,shot,ecm);
                    if (roll<=12) through=Compute.oddsAbove(roll)*building.damageReachingInfantryInside(MixedFire.designDamage(w))/100.;
                }
                danger+=Math.max(direct,through);
            }
        }
        return "\t"+Math.round(danger*100)+"\t"+Math.round(opportunity*100)+"\t"+Math.round(next*100);
    }

    private static void paths(Game g, BattleArmor a, List<Option> result, Game view, BattleArmor probe, List<Entity> foes) {

        // InfantryPathFinder marks a hex visited on first arrival, even if a
        // cheaper approach would reach more hexes. Reopen on a lower MP cost.
        var unique = new LinkedHashMap<String, MovePath>();
        record Node(Coords hex, int elevation, boolean climb, boolean jumping) {}
        var best = new HashMap<Node,Integer>();
        var open = new ArrayDeque<MovePath>();
        var origin = new MovePath(g, a);
        open.add(origin);
        if (a.getJumpMP() > 0) open.add(origin.clone().addStep(MoveStepType.START_JUMP));
        var board = g.getBoard(a.getBoardId());
        while (!open.isEmpty()) {
            var p = open.removeFirst();
            var pos = p.getFinalCoords();
            var node = new Node(pos, p.getFinalElevation(), p.getFinalClimbMode(), p.isJumping());
            if (best.getOrDefault(node, Integer.MAX_VALUE) <= p.getMpUsed()) continue;
            best.put(node, p.getMpUsed());
            if (!p.isJumping() || p.getHexesMoved() > 0) {
                var key = pos.getX() + "\t" + pos.getY() + "\t" + p.getFinalElevation() + "\t" + (p.isJumping() ? 1 : 0);
                unique.merge(key, p, (old, next) -> old.getMpUsed() <= next.getMpUsed() ? old : next);
            }
            if (p.getMpUsed() >= (p.isJumping() ? a.getJumpMP() : a.getRunMP())) continue;
            for (int dir=0; dir<6; dir++) {
                var hex = board.getHexInDir(pos,dir);
                if (hex == null) continue;
                if (hex.containsTerrain(Terrains.BRIDGE_CF) && hex.terrainLevel(Terrains.BRIDGE_CF) < a.getWeight()) continue;
                var next = p.clone();
                next.rotatePathfinder(dir, false, -1);
                if (hex.containsTerrain(Terrains.BLDG_CF) && next.getFinalClimbMode()) {
                    next.addStep(MoveStepType.CLIMB_MODE_OFF);
                } else if (hex.containsTerrain(Terrains.BRIDGE_CF) && !next.getFinalClimbMode()) {
                    next.addStep(MoveStepType.CLIMB_MODE_ON);
                }
                next.addStep(MoveStepType.FORWARDS);
                if (next.isMoveLegal() && next.getFinalCoords().equals(pos.translated(dir))) open.add(next);
            }
        }
        unique.forEach((key, p) -> {
            var hex = g.getBoard(p.getFinalBoardId()).getHex(p.getFinalCoords());
            int cover = Math.max(0, Math.max(hex.terrainLevel(Terrains.WOODS), hex.terrainLevel(Terrains.JUNGLE)));
            if (Compute.isInBuilding(g,p.getFinalElevation(),p.getFinalCoords(),p.getFinalBoardId())) {
                var building=g.getBoard(p.getFinalBoardId()).getBuildingAt(p.getFinalCoords());
                if (building!=null) cover=Math.max(cover, Math.min(3,building.getAbsorption(p.getFinalCoords())));
            }
            var steps = p.getStepVector().stream().map(s -> s.getType().name() + ":" + s.getElevation())
                    .collect(Collectors.joining(","));
            result.add(new Option(p, List.of(), "MOVE\t" + key + "\t" + p.getMpUsed() + "\t" + p.getHexesMoved()
                    + "\t" + cover + "\t" + (steps.isEmpty() ? "HOLD" : steps) + forecast(view,probe,foes,p)));
        });
    }

}
