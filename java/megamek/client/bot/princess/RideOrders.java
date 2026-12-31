package megamek.client.bot.princess;

import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.stream.Collectors;
import megamek.common.battleArmor.BattleArmor;
import megamek.common.battleArmor.BattleArmorHandles;
import megamek.common.battleArmor.BattleArmorHandlesTank;
import megamek.common.bays.BattleArmorBay;
import megamek.common.bays.InfantryBay;
import megamek.common.enums.MoveStepType;
import megamek.common.equipment.ClampMountMek;
import megamek.common.equipment.ClampMountTank;
import megamek.common.equipment.Transporter;
import megamek.common.equipment.WeaponMounted;
import megamek.common.game.Game;
import megamek.common.moves.MovePath;
import megamek.common.pathfinder.ShortestPathFinder;
import megamek.common.units.Entity;
import megamek.common.units.InfantryCompartment;
import megamek.common.units.Mek;
import megamek.common.units.Tank;
import megamek.common.units.Terrains;
import megamek.common.units.VTOL;

/** Single friendly pair. Keep cargo off the board until the server unloads it. */
final class RideOrders {
    static boolean enabled() {
        return SquadOrders.enabled() && KitCapabilities.enabled("megamek.bots.battleArmorRides");
    }

    static boolean blocked(WeaponMounted w) {
        return enabled() && w.getEntity() != null && w.getEntity().getExternalUnits().stream()
                .anyMatch(BattleArmor.class::isInstance)
                && w.getEntity().isWeaponBlockedAt(w.getLocation(), w.isRearMounted());
    }

    static String kind(Transporter slot) {
        if (slot instanceof ClampMountMek || slot instanceof ClampMountTank) return "clamps";
        if (slot.getClass()==BattleArmorHandles.class || slot.getClass()==BattleArmorHandlesTank.class) return "grips";
        if (slot instanceof InfantryCompartment || slot instanceof BattleArmorBay || slot instanceof InfantryBay) return "bay";
        return null;
    }

    record Pair(Entity host, BattleArmor rider, int slot, String kind, boolean aboard) {}
    record Choice(String action, MovePath path) {}
    record Menu(Pair pair, int round, int turn, String request, List<Choice> choices) {
        Choice resolve(Game g, String reply) {
            String[] token=reply.split("\t",-1);
            Entity h=pair.host;
            BattleArmor a=pair.rider;
            boolean stranded=g.getTurn() instanceof megamek.common.turns.UnloadStrandedTurn;
            if (token.length!=4 || !token[0].equals("RIDE1") || Integer.parseInt(token[1])!=h.getId()
                    || Integer.parseInt(token[2])!=a.getId() || g.getCurrentRound()!=round || g.getTurnIndex()!=turn
                    || !g.getPhase().isMovement() || g.getTurn()==null || !g.getTurn().isValid(h.getOwnerId(),stranded?a:h,g)
                    || g.getEntity(h.getId())!=h || g.getEntity(a.getId())!=a
                    || !stranded && !MixedTurns.available(g,h) || !pairs(g,h,stranded).contains(pair)) {
                throw new IllegalArgumentException("stale carrier order");
            }
            var result=choices.get(Integer.parseInt(token[3]));
            if (!stranded && result.path!=null && !result.path.isMoveLegal()) throw new IllegalArgumentException("invalid carrier path");
            return result;
        }
    }

    static List<Pair> pairs(Game game, Entity h) {
        return pairs(game,h,false);
    }

    private static List<Pair> pairs(Game game, Entity h, boolean stranded) {
        if (!(h instanceof Mek || h instanceof Tank && !(h instanceof VTOL) && !h.isSupportVehicle())
                || h.isDestroyed() || h.isDoomed() || !h.isDeployed() || h.isOffBoard() || h.getPosition()==null
                || !stranded && (h.isDone() || h.mpUsed!=0 || h.isProne() || h.isImmobile() || h.getWalkMP()==0)) return List.of();
        var cargo=h.getLoadedUnits();
        if (cargo.size()>1 || !cargo.isEmpty() && !(cargo.getFirst() instanceof BattleArmor)) return List.of();
        boolean aboard=!cargo.isEmpty();
        var candidates=new ArrayList<Pair>();
        for (var e : game.getEntitiesVector()) {
            if (!(e instanceof BattleArmor a) || h.getOwnerId()!=a.getOwnerId() || a.isDestroyed()
                    || a.isDoomed() || a.isHidden() || a.getSwarmTargetId()!=Entity.NONE
                    || !(a.getMovementMode().isJumpInfantry() || a.getMovementMode().name().equals("INF_LEG"))) continue;
            if (aboard) {
                if (a.getTransportId()!=h.getId() || !stranded && !h.getUnloadableUnits().contains(a)) continue;
            } else if (!a.isLoadableThisTurn() || !a.isDeployed() || a.getBoardId()!=h.getBoardId()
                    || a.getPosition()==null || h.getPosition().distance(a.getPosition())>=h.getWalkMP() || !h.canLoad(a,false) || a.getTargetBay()!=megamek.common.bays.Bay.UNSET_BAY) continue;
            // A later named activation must not be consumed by an earlier pickup.
            if (!aboard && game.getTurnsList().stream().skip(Math.max(0,game.getTurnIndex()+1)).anyMatch(t ->
                    t instanceof megamek.common.turns.SpecificEntityTurn one && one.getEntityNum()==a.getId())) continue;
            int index=0;
            for (var slot : h.getTransports()) {
                if (aboard ? slot.getLoadedUnits().contains(a) : slot.canLoad(a)) {
                    var type=kind(slot);
                    if (type==null) break;
                    // Entity.load(...,UNSET_BAY) resolves the first suitable component.
                    candidates.add(new Pair(h,a,index,type,aboard));
                    break;
                }
                index++;
            }
        }
        return candidates;
    }


    static Pair find(Game game, Entity h) {
        var pairs=pairs(game,h);
        return pairs.size()==1?pairs.getFirst():null;
    }

    record Dispatch(Pair pair, Choice choice) {
        String summary() {
            var at=choice.path().getFinalCoords();
            return "RIDE1 "+choice.action()+" "+pair.rider().getId()+" "+pair.kind()+" "+pair.slot()
                    +" "+at.getX()+" "+at.getY();
        }
    }

    static Dispatch order(UnifiedNativeBot bot, Game game, megamek.common.game.GameTurn turn) throws Exception {
        if (turn==null || MixedTurns.special(turn) || game.getPhase().isSimultaneous(game)) return null;
        int owner=bot.getLocalPlayer().getId();
        var menus=new ArrayList<Menu>();
        var frame=new StringBuilder("FLEET2\t"+bot.nativeRole()+"\n");
        for (var unit:game.getEntitiesVector()) {
            if (unit.getOwnerId()!=owner || !turn.isValid(owner,unit,game)
                    || bot.isRefusedThisPhase(unit) || !MixedTurns.available(game,unit)) continue;
            for (var pair:pairs(game,unit)) {
                var option=menu(game,pair,bot.nativeRole());
                menus.add(option);
                frame.append(option.request());
            }
        }
        if (menus.isEmpty()) return null;
        var reply=bot.askNative(bot.verifiedExecutable().toString(),frame.toString());
        if (game!=bot.getGame()) throw new IllegalArgumentException("stale carrier turn");
        var dispatch=resolve(game,menus,reply);
        if (dispatch!=null && bot.isRefusedThisPhase(dispatch.pair.host))
            throw new IllegalArgumentException("refused carrier");
        return dispatch;
    }
    static Dispatch resolve(Game g,List<Menu> menus,String reply) {
        var tokens=reply.split("\\t",-1);
        if (tokens.length<2 || !tokens[0].equals("FLEET2")) throw new IllegalArgumentException("fleet reply");
        if (tokens.length==2 && tokens[1].equals("FOOT")) {
            if (menus.stream().anyMatch(m -> m.pair.aboard)) throw new IllegalArgumentException("forgot passenger");
            return null;
        }
        var hosts=new java.util.HashSet<Integer>();
        var squads=new java.util.HashSet<Integer>();
        Dispatch first=null;
        for(int i=1;i<tokens.length;i++) {
            var t=tokens[i].split(":",-1);
            if(t.length!=3) throw new IllegalArgumentException("ride selection");
            int host=Integer.parseInt(t[0]), rider=Integer.parseInt(t[1]);
            if(!hosts.add(host)||!squads.add(rider))throw new IllegalArgumentException("duplicate assignment");
            var m=menus.stream().filter(v->v.pair.host.getId()==host && v.pair.rider.getId()==rider).findFirst().orElseThrow();
            var choice=m.resolve(g,"RIDE1\t"+host+"\t"+rider+"\t"+t[2]);
            if(choice.path==null) throw new IllegalArgumentException("empty ride selection");
            if(first==null) first=new Dispatch(m.pair,choice);
        }
        if(menus.stream().anyMatch(m->m.pair.aboard&&!hosts.contains(m.pair.host.getId())))
            throw new IllegalArgumentException("missing loaded carrier");
        return first;
    }

    static List<WeaponMounted> blockedGuns(Pair pair) {
        if (pair.kind.equals("bay")) return List.of();
        // Project a mount without mutating the live transporter or the actor.
        BattleArmorHandles projection=pair.host instanceof Tank ? new BattleArmorHandlesTank():new BattleArmorHandles();
        projection.setGame(pair.host.getGame());
        projection.load(pair.rider);
        return pair.host.getWeaponList().stream().filter(w -> projection.isWeaponBlockedAt(w.getLocation(),w.isRearMounted())).toList();
    }

    // R2 compares lost mobility against a free carrier's ability to evade.
    // Distances bound the enemy's reach. They are not assumed legal routes.
    static String forecast(Pair pair, Choice choice, List<Entity> foes, int cover, int reach) {
        var h=pair.host;
        var a=pair.rider;
        var p=choice.path;
        boolean foot=p==null, unload=choice.action.equals("UNLOAD");
        var at=foot?h.getPosition():p.getFinalCoords();
        int facing=foot?h.getFacing():p.getFinalFacing();
        int travel=foot?h.getRunMP():p.getHexesMoved();
        double evade=1./(1.+0.32*Math.min(12,travel)+0.45*cover);
        int walk=Math.max(a.getWalkMP(),a.getJumpMP());
        double threat=0, shield=0, useful=0;
        for (var foe:foes) {
            int d=at.distance(foe.getPosition());
            int move=foe.isDone() || foe.isImmobile()?0:Math.max(foe.getRunMP(),foe.getJumpMP());
            int near=Math.max(0,d-move);
            int offset=Math.floorMod(at.direction(foe.getPosition())-facing,6);
            boolean rear=offset==3;
            double fire=0;
            if (!foe.isShutDown() && foe.getCrew()!=null && foe.getCrew().isActive()) {
                for (var w:foe.getWeaponList()) {
                    if (!SquadVolley.available(foe,h,w) || SquadVolley.special(w.getType().getInternalName())) continue;
                    if (near<=w.getType().getLongRange())
                        fire+=MixedFire.designDamage(w)*(near<=w.getType().getShortRange()?0.38:0.16);
                }
                if (foe instanceof Mek && near<=1) fire+=foe.getWeight()/5.*(d<=1?0.72:0.48);
            }
            double loss=fire*evade*(rear?1.7:1.);
            // A wreck can cost both units. External riders can also intercept a
            // hit (5+ on 1d6). Credit only the occupied locations facing fire.
            double combined=0;
            if (!foot && !unload) {
                double remaining=Math.max(1,h.getTotalArmor()+h.getTotalInternal());
                combined=Math.min(1.,loss*4/remaining)*a.getShootingStrength()*1.6;
                if (!pair.kind.equals("bay")) {
                    double protectedShare=0;
                    for (int n=1;n<a.locations();n++) if (a.isTrooperActive(n)) {
                        boolean faces=h instanceof Mek ? (n>=3 && n<=5)==rear : rear?n>=5:offset!=0 && (offset<3?n<=2:n==3 || n==4);
                        if (faces) protectedShare+=Math.min(1.,(1.+Math.max(0,a.getArmor(n)))/6.);
                    }
                    shield+=loss*Math.min(1.,protectedShare/3.)/3.;
                }
            }
            threat+=loss+combined;
            int gap=(foot?a.getPosition():at).distance(foe.getPosition());
            int next=foot?walk*2:unload?walk:Math.max(0,h.getWalkMP()-1);
            double arrival=1./(1.+Math.max(0,gap-next-reach)/(double)Math.max(1,walk));
            double timely=foot || unload?1.:0.7;
            useful=Math.max(useful,arrival*timely*a.getShootingStrength()*SquadVolley.value(foe)/100.);
        }
        return "\t"+Math.round(100*threat)+"\t"+Math.round(100*shield)+"\t"+Math.round(100*useful);
    }

    // The client has already checked stacking and lethal terrain for this
    // special turn. The squad can dismount here without spending carrier MP.
    static Menu stranded(Game game, BattleArmor squad, String role) {
        var h=game.getEntity(squad.getTransportId());
        for (var pair:pairs(game,h,true)) if (pair.aboard && pair.rider==squad) {
            var here=new MovePath(game,h);
            return offer(game,pair,role,List.of(new Choice("STAY",here),new Choice("UNLOAD",here)));
        }
        return null;
    }

    static Menu menu(Game game, Pair pair, String role) {
        var h=pair.host;
        var a=pair.rider;
        var choices=new ArrayList<Choice>();
        MovePath origin=new MovePath(game,h);
        if (!pair.aboard) {
            choices.add(new Choice("FOOT",null));
        }
        int limit=h.getWalkMP();
        var paths=new ArrayList<MovePath>();
        paths.add(origin);
        if (pair.aboard || !h.getPosition().equals(a.getPosition())) {
            var finder=ShortestPathFinder.newInstanceOfOneToAll(limit,MoveStepType.FORWARDS,game);
            finder.run(origin.clone());
            for (var route:finder.getAllComputedPathsUncategorized()) {
                if (route.length()!=0) paths.add(route);
            }
        }
        paths.sort(Comparator.comparingInt(MovePath::getMpUsed).thenComparingInt(p->p.getFinalCoords().getX())
                .thenComparingInt(p->p.getFinalCoords().getY()).thenComparingInt(MovePath::getFinalFacing));
        for (var p:paths) {
            if (p.getMpUsed()>limit || !p.isMoveLegal() || p.getFinalProne() || p.getFinalHullDown()) continue;
            if (!pair.aboard) {
                if (p.getMpUsed()>=limit || !p.getFinalCoords().equals(a.getPosition())
                        || !h.canLoad(a,true,p.getFinalElevation())) continue;
                var pickup=p.clone().addStep(MoveStepType.LOAD,a,a.getPosition());
                if (pickup.isMoveLegal() && pickup.getMpUsed()<=limit) choices.add(new Choice("LOAD",pickup));
                continue;
            }
            choices.add(new Choice("STAY",p));
            if (p.getMpUsed()<limit) {
                var unload=p.clone().addStep(MoveStepType.UNLOAD,a);
                if (unload.getMpUsed()<=limit && unload.isMoveLegal()) choices.add(new Choice("UNLOAD",unload));
            }
        }
        return offer(game,pair,role,choices);
    }

    private static Menu offer(Game game, Pair pair, String role, List<Choice> choices) {
        var h=pair.host;
        var a=pair.rider;
        var foes=game.getEntitiesVector().stream().filter(e -> h.isEnemyOf(e) && e.isTargetable()
                && MixedUnits.visible(game,e,h) && MixedUnits.live(e)).toList();
        if (foes.isEmpty())
            throw new IllegalArgumentException("unsupported carrier target");
        var blocked=blockedGuns(pair);
        int lost=blocked.stream().filter(w -> w.isReady() && !w.isInoperable())
                .mapToInt(w -> Math.max(0,Math.max(w.getType().getDamage(),w.getType().getRackSize()))).sum();
        int mask=0;
        for (int n=1;n<a.locations();n++) if (a.isTrooperActive(n)) mask |= 1<<(n-1);
        int reach=a.getWeaponList().stream().filter(w -> w.isReady() && !w.isInoperable())
                .mapToInt(w -> w.getType().getShortRange()).max().orElse(0);
        var objective=foes.stream().max(Comparator.comparingDouble(e->SquadVolley.value(e)/
                (3.+h.getPosition().distance(e.getPosition())))).orElseThrow();
        int start=(pair.aboard?h:a).getPosition().distance(objective.getPosition());
        var wire=new StringBuilder("RIDE1\t"+role+"\t"+h.getId()+"\t"+a.getId()+"\t"+(h instanceof Mek?"mek":"tank")
                +"\t"+pair.kind+"\t"+pair.slot+"\t"+(pair.aboard?1:0)+"\t"+mask+"\t"+a.getShootingStrength()
                +"\t"+(a.canMakeAntiMekAttacks()?1:0)+"\t"+Math.max(a.getWalkMP(),a.getJumpMP())
                +"\t"+Math.max(0,reach)+"\t"+start+"\t"+100*lost+"\t"+Math.max(0,h.getWalkMP()-(!pair.aboard && pair.kind.equals("clamps")?1:0))+"\n");
        if (choices.isEmpty()) throw new IllegalArgumentException("no carrier path");
        for (var choice:choices) {
            var p=choice.path;
            var pos=p==null?h.getPosition():p.getFinalCoords();
            int distance=pos.distance(objective.getPosition());
            int cover=Math.max(0,game.getBoard(h.getBoardId()).getHex(pos).terrainLevel(Terrains.WOODS));
            String steps=p==null?"":p.getStepVector().stream().map(s->s.getType().name()+":"+s.getElevation())
                    .collect(Collectors.joining(","));
            wire.append("R2\t"+choice.action+"\t"+pos.getX()+"\t"+pos.getY()+"\t"+(p==null?h.getElevation():p.getFinalElevation())
                    +"\t"+(p==null?0:p.getMpUsed())+"\t"+distance+"\t"+cover+"\t"+(steps.isEmpty()?"HOLD":steps)
                    +forecast(pair,choice,foes,cover,reach)+"\n");
        }
        return new Menu(pair,game.getCurrentRound(),game.getTurnIndex(),wire.append("END\n").toString(),List.copyOf(choices));
    }
}
