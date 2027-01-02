package megamek.client.bot.princess;

import java.io.*;
import java.util.*;
import java.util.regex.Pattern;
import megamek.common.Hex;
import megamek.common.Player;
import megamek.common.actions.*;
import megamek.common.board.Board;
import megamek.common.board.Coords;
import megamek.common.compute.Compute;
import megamek.common.enums.MoveStepType;
import megamek.common.game.Game;
import megamek.common.moves.MovePath;
import megamek.common.options.OptionsConstants;
import megamek.common.planetaryConditions.PlanetaryConditions;
import megamek.common.units.Entity;
import megamek.common.units.Mek;
import megamek.common.units.Terrain;
import megamek.common.units.Terrains;

/** A short-lived position for the compact planner. Only a checked path built
 * on the live game can escape. The copied entities never go to the server. */
final class WindowOrders {
    private WindowOrders() {}
    private static final Set<Game> fullSeats = Collections.synchronizedSet(Collections.newSetFromMap(new WeakHashMap<>()));
    // Per-seat control for mirrored runs. Only the configured seat's own
    // movement setting is consulted, never another player's program.
    static void bind(Game g,String seat) {
        if (Boolean.getBoolean("megamek.bots.windowAudit")
              && seat.equals(System.getProperty("megamek.bots.fullSeat"))) fullSeats.add(g);
    }
    static boolean enabled(Game g) { return enabled() && !fullSeats.contains(g); }
    static boolean enabled() {
        return FieldOrders.enabled() && KitCapabilities.enabled("megamek.bots.tacticalWindows")
              && !"false".equals(System.getProperty("megamek.bots.windowSearch"));
    }

    // The branching estimate includes turns and jumping. It is used before
    // enumeration; the worker measures the actual legal menu for its cut.
    static int paths(Entity e) {
        int run = Math.clamp(e.getRunMP(), 0, 40), jump = Math.clamp(e.getJumpMP(), 0, 40);
        return e.isDone() ? 1 : 8 + 3 * run * run + 4 * jump * jump;
    }

    // A compact window assumes ordinary pavement costs and Core ground-floor
    // entry. Use live MovePaths when the host can charge differently.
    static boolean livePaths(Game g) {
        if (reservesOnly(g)) return true;
        if (!KitCapabilities.stability()) return false;
        var sky = g.getPlanetaryConditions();
        // MoveStep caps every route at walking MP in F4, including jumps.
        if (sky.getWind().isTornadoF4()) return true;
        var board = g.getBoard();
        // MoveStep charges careful pavement movement even before ice is marked.
        if (sky.getWeather().isIceStorm() || g.getOptions().booleanOption(OptionsConstants.ADVANCED_BLACK_ICE)
              && sky.getTemperature() <= PlanetaryConditions.BLACK_ICE_TEMP) return true;
        return board != null && !megamek.common.CoreBipedBuildings.active(g) && board.getBuildings().hasMoreElements();
    }

    // Only the mover needs a path the compact simulator cannot price.
    static boolean specialPath(Game g, Entity actor) {
        if (!KitCapabilities.stability() || !(actor instanceof Mek m)) return false;
        if (m.getPartialWingJumpAtmosphereBonus() != m.getPartialWingJumpWeightClassBonus()
              && m.hasWorkingMisc(megamek.common.equipment.MiscType.F_PARTIAL_WING)) return true;
        if (!g.getOptions().booleanOption(OptionsConstants.ADVANCED_GROUND_MOVEMENT_TAC_OPS_CLIMBING)) return false;
        if (m.isClimbing()) return true;
        if (!megamek.common.moves.ClimbingHelper.canClimb(m,false)) return false;
        // A climb or edge descent can start on bare ground. Look for a
        // step past the normal elevation limit within reach of this Mek.
        if (m.getPosition()==null) return true;
        var board=g.getBoard(m);
        int limit=m.getMaxElevationChange();
        for (var at:m.getPosition().allAtDistanceOrLess(m.getRunMP())) {
            var here=board.getHex(at);
            if (here==null) continue;
            for (var next:at.allAdjacent()) {
                var there=board.getHex(next);
                if (there!=null && Math.abs(here.floor()-there.floor())>limit) return true;
            }
        }
        return false;
    }

    static boolean movement(Game g) {
        if (g == null || !enabled(g) || !g.getPhase().isMovement()) return false;
        if (livePaths(g)) return true;
        var all = g.getEntitiesVector();
        // Use a bounded view for current walk-ons on large boards, even
        // with few units. Later reinforcements add no entry work yet.
        var board=g.getBoard();
        if (KitCapabilities.stability() && board!=null && (long)board.getWidth()*board.getHeight()>1024
              && all.stream().anyMatch(e -> !e.isDeployed() && !e.isTransported()
                    && e.getDeployRound()<=g.getCurrentRound())) return true;
        // A wide, multi-level map can exhaust a joint ballot even for
        // a small lance. Use the same layer budget as the actual view.
        if (KitCapabilities.stability() && board!=null && all.size()<=8
              && (long)board.getWidth()*board.getHeight()>1024
              && bridgeLimit(board,new Cut(0,0,board.getWidth(),board.getHeight()),all.size())<all.size()) return true;
        if (all.size() <= 8) return false;
        // Use the same policy throughout the phase, including the last mover.
        long cost = 0;
        for (var e : all) if (e instanceof Mek && MixedUnits.live(e)) {
            int mp = Math.clamp(e.getOriginalWalkMP(), 0, 40);
            cost += 72 + 3L * mp * mp + 3L * Math.min(40, e.getOriginalJumpMP()) * Math.min(40, e.getOriginalJumpMP());
        }
        return cost > 1600;
    }

    // A reserve-only side has no on-board or entering enemy for the
    // compact simulator. Retain the legal menu until one actually arrives.
    static boolean reservesOnly(Game g) {
        if (!enabled(g)) return false;
        Entity side=null;
        boolean waiting=false;
        for (var e:g.getEntitiesVector()) {
            if (!MixedUnits.live(e) || e.isHidden()) continue;
            if (!e.isDeployed() && !BotWire.waiting(g,e)) { waiting=true; continue; }
            if (side==null) side=e;
            else if (e.isEnemyOf(side)) return false;
        }
        return waiting && side!=null;
    }

    // Direct guns only. Flight, bombs and strafing require other orders.
    static boolean fighter(Entity e) {
        return enabled() && e instanceof megamek.common.units.AeroSpaceFighter
              && e.getGame()!=null && e.getGame().getBoard(e).isGround() && !e.isOffBoard()
              && !e.isHidden() && !e.isTransported() && !e.isDestroyed() && !e.isDoomed();
    }

    static Entity emptyShooter(UnifiedNativeBot bot) {
        var g=bot.getGame();
        if (!enabled(g) || !g.getPhase().isFiring() || bot.getMyTurn()==null || MixedTurns.special(bot.getMyTurn())) return null;
        for (var e:bot.getEntitiesOwned()) {
            if (!MixedUnits.commanded(e) || !MixedUnits.live(e) || !e.isDeployed() || e.getPosition()==null
                  || e.isDone() || e.isHidden() || bot.isRefusedThisPhase(e) || !BlindFire.eligible(g,e)
                  || BlindFire.actions(g,e).stream().anyMatch(a->a.getEntityId()==e.getId())) continue;
            if (e.getWeaponList().stream().noneMatch(w->BotWire.ready(w) && BotWire.declarable(w))
                  && !e.isSpotting() && !e.isEligibleForFiring()) return e;
        }
        return null;
    }

    static void note(String text) {
        if (Boolean.getBoolean("megamek.bots.windowAudit")) System.out.println("VIEW2 " + text);
    }

    record Cut(int x, int y, int width, int height) {
        boolean contains(Coords at) {
            return at != null && at.getX() >= x && at.getY() >= y && at.getX() - x < width && at.getY() - y < height;
        }
        Coords inside(Coords at) { return new Coords(at.getX()-x,at.getY()-y); }
        Coords outside(Coords at) { return new Coords(at.getX()+x,at.getY()+y); }
        static Cut around(Board b, Coords at, int reach, boolean full) {
            if (full || (long)b.getWidth()*b.getHeight() <= 2500)
                return new Cut(0,0,b.getWidth(),b.getHeight());
            int radius = Math.clamp(reach + 26, 32, 60);
            // Odd-q offset boards can be translated without a parity change
            // only by an even number of columns.
            int x = Math.max(0, at.getX()-radius) & ~1, y = Math.max(0,at.getY()-radius);
            return new Cut(x,y,Math.min(b.getWidth()-x,2*radius+2),Math.min(b.getHeight()-y,2*radius+1));
        }
        Board board(Board b, boolean inspect) {
            if (width == b.getWidth() && height == b.getHeight() && !inspect) return b;
            Hex[] data = new Hex[Math.multiplyExact(width,height)];
            int estimates = 0;
            for (int j=0;j<height;j++) for (int i=0;i<width;i++) {
                var h = b.getHex(x+i,y+j).duplicate();
                h.setCoords(new Coords(i,j));
                if (inspect) {
                    for (int t : new int[]{Terrains.WOODS,Terrains.JUNGLE,Terrains.ROUGH,Terrains.FOLIAGE_ELEV}) {
                        int max = t==Terrains.ROUGH ? 1 : 2;
                        if (h.terrainLevel(t) > max) {
                            h.removeTerrain(t);
                            h.addTerrain(new Terrain(t,max));
                            estimates++;
                        }
                    }
                }
                data[j*width+i]=h;
            }
            var board = new Board();
            var errors = new ArrayList<String>();
            board.newData(width,height,data,errors);
            if (!errors.isEmpty() || LobbyCompatibility.unknownTerrain(board)!=null)
                throw new IllegalArgumentException("unrepresented terrain in cut");
            if (estimates>0) note("estimated terrain layers="+estimates);
            return board;
        }
    }

    // Use the real entry band as the reference for an unplaced unit, never
    // an artificial board edge made by cutting the map.
    static Coords origin(Board b, Entity e) {
        if (e.isDeployed() && e.getPosition()!=null) return e.getPosition();
        int w=b.getWidth()-1, h=b.getHeight()-1;
        return switch (e.getStartingPos()) {
            case 1 -> new Coords(0,0);
            case 2 -> new Coords(w/2,0);
            case 3 -> new Coords(w,0);
            case 4 -> new Coords(w,h/2);
            case 5 -> new Coords(w,h);
            case 6 -> new Coords(w/2,h);
            case 7 -> new Coords(0,h);
            case 8 -> new Coords(0,h/2);
            default -> new Coords(w/2,h/2);
        };
    }

    private static int range(Entity e, boolean own) {
        int range=0;
        for (var gun : e.getWeaponList()) if (!gun.isDestroyed() && !gun.isMissing())
            range=Math.max(range,own ? FlightOrders.range(gun) : gun.getType().getRanges(gun,null)[3]);
        return range;
    }

    private record Contact(Entity unit, Coords at, boolean enemy, int value, int distance, double priority) {}

    // map_entry searches from every start before the worker can shorten
    // the first ballot. Allow four units on a 32 x 17 view with 32 starts.
    // A wider front or a larger search grid spends that budget sooner.
    private static int entryLimit(Board board, Cut cut, Entity actor) {
        int w=board.getWidth(), h=board.getHeight();
        int starts=switch (actor.getStartingPos()) {
            case 2,6 -> w;
            case 4,8 -> h;
            case 1,3,5,7 -> (w+h)/2;
            default -> 2*(w+h);
        };
        int budget=4*32*32*17;
        return budget/Math.max(32*17,cut.width*cut.height)/Math.max(1,starts);
    }

    // bldbridge6 searches combinations of deck and underpass up to four
    // spans. Pairwise scoring over 24 contacts on one layer costs roughly
    // as much as six contacts on sixteen. A flush road adds no choice.
    private static int bridgeLimit(Board board, Cut cut, int max) {
        int spans=0;
        var buildings=board.getBuildings();
        while (buildings.hasMoreElements() && spans<4) {
            for (var at:buildings.nextElement().getCoordsList()) {
                if (!cut.contains(at)) continue;
                var hex=board.getHex(at);
                if (!Wire6.deck(hex)) continue;
                int depth=hex.containsTerrain(Terrains.ICE) ? 0 : hex.depth();
                if (hex.terrainLevel(Terrains.BRIDGE_ELEV)+depth>=2) {
                    spans++;
                    break;
                }
            }
        }
        if (spans==0) return max;
        double grids=Math.max(1.,(double)cut.width*cut.height/544);
        return Math.min(max,Math.max(2,(int)(24/(grids*Math.sqrt(1<<spans)))));
    }

    record View(Game game, Entity actor, Cut cut, List<Entity> source, Map<Integer,Integer> ids,
                String header, int size, int workload) {
        int real(int id) {
            if (id < 1 || id > source.size()) throw new IllegalArgumentException("unknown view actor");
            return source.get(id-1).getId();
        }
        String frame(String role, long seed) {
            var out = BotWire.snapshot(game,actor,"MOVE",role);
            out.append("MOVECTX\t0\t").append(Sides.first(source.getFirst().getGame(),source.getFirst())).append('\n')
                  .append("SEAT\t").append(actor.getId()).append("\nSEED\t").append(seed).append('\n');
            var g=source.getFirst().getGame();
            int[] left={0,0};
            for (var e:source) if(e!=source.getFirst() && MixedUnits.roster(e) && !e.isDone() && !e.isImmobile())
                left[e.isEnemyOf(source.getFirst()) ? 1 : 0]++;
            // Retain the footprint of every visible, omitted blocker, even
            // when its detailed sheet lost the competition for an active slot.
            for (var e:g.getEntitiesVector()) {
                if (ids.containsKey(e.getId()) || !cut.contains(e.getPosition()) || !MixedUnits.live(e)
                      || !MixedUnits.visible(g,e,source.getFirst()) || e.isAirborne() || e.getSwarmTargetId()!=Entity.NONE
                      || e.isAirborneVTOLorWIGE() && e.getElevation()>=2) continue;
                var p=cut.inside(e.getPosition());
                out.append("CONTACT\t1\t").append(e.isEnemyOf(source.getFirst()) ? 1 : 0).append('\t')
                      .append(p.getX()).append('\t').append(p.getY()).append("\t1\n");
            }
            var slots = new StringBuilder("SLOTS");
            var turns=g.getTurnsList();
            for (int i=g.getTurnIndex()+1;i<turns.size() && left[0]+left[1]>0;i++) {
                var t=turns.get(i);
                if (MixedTurns.special(t)) continue;
                if (t instanceof megamek.common.turns.SpecificEntityTurn one && !ids.containsKey(one.getEntityNum())) continue;
                int side=Sides.of(g,t.playerId(),source.getFirst());
                if (left[side]>0) { slots.append('\t').append(side); left[side]--; }
            }
            if (slots.length()>5) out.append(slots).append('\n');
            return LeaguePhysical.withMovementOrders(game,out.append("END\n").toString());
        }
    }

    static View project(Game g, Entity actor, boolean full, boolean start) throws Exception {
        return project(g,actor,full,start,false);
    }

    static View project(Game g, Entity actor, boolean full, boolean start, boolean quick) throws Exception {
        var board=g.getBoard(actor);
        var at=origin(board,actor);
        int reach=Math.max(actor.getRunMP(),actor.getJumpMP());
        var cut=Cut.around(board,at,reach,full);
        if ((long)cut.width*cut.height>16384 || g.getOptions().booleanOption(OptionsConstants.ADVANCED_DOUBLE_BLIND)
              || !board.isGround() || actor.isHidden()) throw new IllegalArgumentException("no open ground view");
        var units=new ArrayList<Contact>();
        int ownRange=range(actor,true);
        long work=paths(actor);
        for (var e:g.getEntitiesVector()) {
            if (e==actor || !MixedUnits.live(e) || e.isHidden() || e.getBoardId()!=actor.getBoardId()) continue;
            boolean located=MixedUnits.visible(g,e,actor);
            if (!located && !BotWire.waiting(g,e,start)) continue;
            var pos=origin(board,e);
            int d=pos.distance(at), stride=e.isDone()?0:Math.max(e.getRunMP(),e.getJumpMP());
            boolean foe=e.isEnemyOf(actor);
            boolean linked=actor.hasAnyC3System() && e.hasAnyC3System() && !foe && actor.onSameC3NetworkAs(e);
            int value=Math.max(0,BotWire.battleValue(e));
            boolean reaches=d<=reach+stride+Math.max(ownRange,range(e,e.getOwnerId()==actor.getOwnerId()));
            // Direct blockers and commitments first. A visible eye that can
            // relay a shot or a linked computer gets a place before a bystander.
            double rank=(linked?500:0)+(e.getDisplacementAttack()!=null?400:0)+(d<=reach+1?180:0)
                  +(reaches?90:0)+(foe?35:0)+(e.isSpotting()?120:0)+(e.isDone()?10:0)
                  +Math.min(20,value/130.)-d;
            units.add(new Contact(e,pos,foe,value,d,rank));
            work+=paths(e);
        }
        units.sort(Comparator.comparingDouble(Contact::priority).reversed().thenComparingInt(c->c.unit.getId()));
        int total=units.size()+1;
        int max=full?48:Math.clamp(Math.round(22.0*Math.pow(2300./Math.max(1,work),0.30)
              *Math.pow(24.0/total,0.18)),7,24);
        if (!full && g.getPhase().isFiring()) max=Math.min(max,Math.clamp(9-(int)Math.log1p(total/24.),6,9));
        boolean bounded = !full && g.getPhase().isMovement() && KitCapabilities.stability();
        if (!full && g.getPhase().isMovement()) {
            // Keep two companies together. Less path work makes room for
            // more committed units while retaining the actor's full ballot.
            // The shorter race can afford a larger roster under the same
            // clock. Estimate only the cost of our own search.
            double capacity=(quick?39.:33.)*Math.pow(4000./Math.max(1,work),quick?0.17:0.20)
                  *Math.pow(40./total,0.10);
            int floor=(int)Math.round(26.-0.65*(total-24));
            max=Math.clamp(Math.max(floor,(int)Math.round(capacity)),7,quick?44:38);
            if (bounded) {
                int layers=bridgeLimit(board,cut,Integer.MAX_VALUE);
                if (layers!=Integer.MAX_VALUE) {
                    // The same layouts are evaluated for the actor and its
                    // replies. Allow about 256 path states per ordinary mover.
                    double load=Math.max(paths(actor),work/(double)total)/256.;
                    max=Math.min(max,(int)(layers/Math.sqrt(Math.max(1.,load))));
                    if (!actor.isDeployed()) max=Math.min(max,layers*544/(cut.width*cut.height));
                }
                if (!actor.isDeployed()) max=Math.min(max,entryLimit(board,cut,actor));
                if (max<2) throw new IllegalArgumentException("work exceeds a two-unit view");
            }
        }
        var selected=new LinkedHashSet<Entity>();
        selected.add(actor);
        // An unplaced reply expands the same entry band as the actor's
        // own move. Keep its outside weight if that search cannot fit.
        var candidates=units.stream().filter(c->!bounded || c.unit.isDeployed() || entryLimit(board,cut,c.unit)>=2)
              .filter(c->cut.contains(c.at) && (MixedUnits.commanded(c.unit)
              || MixedUnits.otherUnit(c.unit) && c.unit.getPosition()!=null && TargetMenu.hasSheet(c.unit))).toList();
        // Match local force proportions before backfilling, so a symmetric
        // field never loses three friends while keeping every enemy.
        int hostile=(int)candidates.stream().filter(Contact::enemy).count();
        int enemies=Math.clamp(Math.round(max*hostile/(double)Math.max(1,candidates.size()+1)),1,max-1);
        for(var c:candidates) if (c.priority>=400 || c.distance<=1 && c.unit.isDeployed()) {
            if (selected.size()>=max-1) break;
            selected.add(c.unit);
        }
        for (boolean enemy:new boolean[]{true,false}) {
            long have=selected.stream().filter(e->actor.isEnemyOf(e)==enemy).count();
            int goal=enemy?enemies:max-enemies;
            for (var c:candidates) {
                if (have>=goal || selected.size()>=max) break;
                if (c.enemy==enemy && selected.add(c.unit)) have++;
            }
        }
        for (var c:candidates) {
            if (selected.size()>=max) break;
            selected.add(c.unit);
        }
        boolean c3 = X6.c3(g);
        // Never split a pending charge, rider or C3 parent chain. Remapping
        // a missing reference to a numerically matching unit would leak state.
        for (int before=-1;before!=selected.size();) {
            before=selected.size();
            for (var e:List.copyOf(selected)) {
                int parent = e.usesCoreC3() && (c3 || e instanceof Mek && e.hasAnyC3System())
                      ? e.designatedC3Master() : Entity.NONE;
                if (parent!=Entity.NONE && (g.getEntity(parent)==null || !MixedUnits.live(g.getEntity(parent))))
                    parent=Entity.NONE; // Wire6 also drops destroyed or absent C3 superiors.
                var pending=e.getDisplacementAttack();
                for(int id:new int[]{parent,e.getSwarmTargetId(),e.getSwarmAttackerId(),
                      pending==null?Entity.NONE:pending.getTargetId()}) {
                    if (id==Entity.NONE) continue;
                    Entity linked=g.getEntity(id);
                    if (linked==null || !MixedUnits.live(linked) || linked.isHidden() || !cut.contains(linked.getPosition()))
                        throw new IllegalArgumentException("link crosses view");
                    selected.add(linked);
                }
            }
            if (selected.size()>48) throw new IllegalArgumentException("dependency overflow");
        }
        if (full && selected.size()!=total) throw new IllegalArgumentException("incomplete reference");
        if (selected.stream().noneMatch(e->e.isEnemyOf(actor))) throw new IllegalArgumentException("no opponent inside cut");
        if (selected.size()==total) {
            var ordered=new ArrayList<>(selected);
            ordered.removeFirst();
            ordered.sort(Comparator.comparingInt(Entity::getId));
            selected.clear(); selected.add(actor); selected.addAll(ordered);
        }
        var ids=new HashMap<Integer,Integer>();
        for(var e:selected) ids.put(e.getId(),ids.size()+1);
        long[][][] outside=new long[2][6][2];
        for (var c:units) if (!selected.contains(c.unit)) {
            var bin=outside[c.enemy?1:0][at.direction(c.at)];
            bin[0]++;
            bin[1]+=c.value;
        }
        var header=new StringBuilder("VIEW2\t").append(total).append('\t').append(Math.clamp(work,1,Integer.MAX_VALUE));
        for (var side:outside) for(var bin:side) for(long n:bin) header.append('\t').append(Math.min(n,0xffffffffL));
        var view=copy(g,cut,selected,ids,actor.getOwnerId());
        return new View(view,view.getEntity(1),cut,List.copyOf(selected),ids,header.append('\n').toString(),total,
              Math.clamp(work,1,Integer.MAX_VALUE));
    }

    @SuppressWarnings("unchecked")
    private static Game copy(Game g,Cut cut,Set<Entity> selected,Map<Integer,Integer> ids,int owner) throws Exception {
        boolean c3 = X6.c3(g);
        if (c3) for (Entity e : selected) if (e.usesCoreC3()) e.designateCoreC3();
        var stream=new ByteArrayOutputStream();
        try (var output=new ObjectOutputStream(stream)) {
            output.writeObject(new ArrayList<>(g.getPlayersList()));
            output.writeObject(new ArrayList<>(selected));
        }
        var view=new Game();
        view.setOptions(g.getOptions());
        view.setBoardDirect(cut.board(g.getBoard(),FieldOrders.unknown(g)));
        view.setPlanetaryConditions(g.getPlanetaryConditions());
        view.setRoundCount(g.getCurrentRound());
        view.setPhase(g.getPhase());
        // A minefield has a persistent identity and may be private. Use
        // original coordinates only. Never invent or reveal a field on a cut.
        var viewer=g.getPlayer(owner);
        for (var it=g.getMinedCoords();it.hasMoreElements();) {
            for (var mine:g.getMinefields(it.nextElement())) {
                // An unseen mine must not even change the choice of planner.
                if (!Wire6.knownMine(viewer,mine)) continue;
                if (cut.x!=0 || cut.y!=0 || cut.width!=g.getBoard().getWidth() || cut.height!=g.getBoard().getHeight())
                    throw new IllegalArgumentException("minefield outside coordinate system");
                view.addMinefield((megamek.common.equipment.Minefield)mine.clone());
            }
        }
        try (var input=new ObjectInputStream(new ByteArrayInputStream(stream.toByteArray()))) {
            for (var p:(List<Player>)input.readObject()) view.addPlayer(p.getId(),p);
            view.setupTeams();
            var entities=(List<Entity>)input.readObject();
            for (var e:entities) {
                // The host range preview and the native packet read this same copy.
                if (c3) e.remapCoreC3(ids);
                e.setId(ids.get(e.getId()));
                if (e.getPosition()!=null) e.setPosition(cut.inside(e.getPosition()),false);
                if (e.getSwarmAttackerId()!=Entity.NONE) e.setSwarmAttackerId(ids.get(e.getSwarmAttackerId()));
                if (e.getSwarmTargetId()!=Entity.NONE) e.setSwarmTargetId(ids.get(e.getSwarmTargetId()));
            }
            var actions=new ArrayList<EntityAction>();
            for (var a:g.getChargesVector()) {
                if (!(a instanceof DisplacementAttackAction hit) || !ids.containsKey(hit.getEntityId())) continue;
                int who=ids.get(hit.getEntityId()), target=ids.get(hit.getTargetId());
                Coords pos=cut.inside(hit.getTargetPos());
                if (hit instanceof DfaAttackAction) actions.add(new DfaAttackAction(who,target,pos));
                else if (hit instanceof ChargeAttackAction charge) {
                    var copy=new ChargeAttackAction(who,hit.getTargetType(),target,pos);
                    copy.setWeapon(charge.getWeapon());
                    actions.add(copy);
                } else throw new IllegalArgumentException("unsupported displacement in view");
            }
            view.setEntitiesVector(entities,actions);
            PrivatePackets.redact(view,owner);
        }
        return view;
    }

    private static final Pattern ENTRY=Pattern.compile("^E(\\d+)\\.(\\d+)\\.([0-5]):");
    private static final Pattern ATTACK=Pattern.compile("([CD])(\\d+)$");
    static String translate(View v,String body) {
        var entry=ENTRY.matcher(body);
        if (entry.find()) body=entry.replaceFirst("E"+(Integer.parseInt(entry.group(1))+v.cut.x)+"."
              +(Integer.parseInt(entry.group(2))+v.cut.y)+"."+entry.group(3)+":");
        var hit=ATTACK.matcher(body);
        return hit.find()?hit.replaceFirst(hit.group(1)+v.real(Integer.parseInt(hit.group(2)))):body;
    }

    // Same passage test as the joined MovePathHandler (Core pp.48 to 50,
    // 224). A friend on the edge can be crossed but never used as a stop.
    static boolean passage(Game g,Entity mover,Coords at,int level,MovePath path) {
        var rules=Game.rulesManager.getRulesMovement();
        int board=mover.getBoardId();
        if (!(mover instanceof Mek) || !rules.isWalkOnEnteredFromOffTheBoard() || at.equals(path.getFinalCoords())) return false;
        for (var resident:g.getEntitiesVector(at,board)) {
            if (resident==mover || resident.isMakingDfa() || !Compute.passageOverlap(g,board,at,mover,level,resident)) continue;
            boolean foe=resident.isEnemyOf(mover);
            if (foe && resident.isHidden()) return false;
            boolean open=foe ? resident instanceof Mek && resident.isImmobile() && rules.canMoveThroughImmobileEnemyMek()
                  : !(resident instanceof megamek.common.units.LargeSupportTank || resident instanceof megamek.common.units.Dropship);
            if (!path.isJumping() && (!open || rules.blockedBySuperheavy(mover,resident))) return false;
        }
        return true;
    }

    static MovePath checked(Game g,Entity actor,View view,String reply) {
        var six=Wire6.answer(reply);
        var f=six.fields();
        if (f.length<8 || !f[0].equals("MOVE") || view.real(Integer.parseInt(f[1]))!=actor.getId()) return null;
        var expected=view.cut.outside(new Coords(Integer.parseInt(f[2]),Integer.parseInt(f[3])));
        int facing=Integer.parseInt(f[4]), cost=Integer.parseInt(f[5]);
        String[] declaration=f[6].split(":");
        int mode=Integer.parseInt(declaration[0]), boost=declaration.length==1?0:Integer.parseInt(declaration[1]);
        for (var local:f[7].split("\\|")) {
            String body=translate(view,local);
            var entry=ENTRY.matcher(body);
            Coords occupied=null;
            int floor=0;
            if (entry.find()) {
                var hex=new Coords(Integer.parseInt(entry.group(1)),Integer.parseInt(entry.group(2)));
                var board=g.getBoard(actor);
                if (!board.isLegalDeployment(hex,actor)) continue;
                int level=six.entryLevel(actor,board.getHex(hex));
                if (actor.isLocationProhibited(hex,actor.getBoardId(),level) || actor.isLocationDeadly(hex,actor.getBoardId())) continue;
                if (Compute.stackingViolation(g,actor,level,hex,actor.getBoardId(),null,actor.climbMode(),false)!=null) {
                    occupied=hex;
                    floor=level;
                }
            }
            var pos=actor.getPosition();
            int old=actor.getFacing(), secondary=actor.getSecondaryFacing(), level=actor.getElevation();
            boolean accepted=false;
            try {
                var path=BotWire.route(g,actor,body,mode==2 && !body.equals("H"),boost,six);
                if (!expected.equals(BotWire.endHex(path)) || path.getFinalFacing()!=facing || path.getMpUsed()!=cost
                      || !path.isMoveLegal() || path.hasActiveMASC()!=((boost&1)!=0)
                      || path.hasActiveSupercharger()!=((boost&2)!=0)
                      || !body.equals("H") && BotWire.mode(path.getLastStepMovementType())!=mode) continue;
                if (!actor.isDeployed() && !path.contains(MoveStepType.DEPLOY)) continue;
                if (occupied!=null) {
                    if (!passage(g,actor,occupied,floor,path)) continue;
                    note("occupied entry passed actor="+actor.getId());
                }
                if (path.contains(MoveStepType.CHARGE) || path.contains(MoveStepType.DFA)) {
                    var last=path.getLastStep();
                    var target=last.getTarget(g);
                    if (!(target instanceof Entity victim) || !victim.isDone() || !victim.isEnemyOf(actor)) continue;
                    int tn=last.getType()==MoveStepType.CHARGE?new ChargeAttackAction(actor,victim).toHit(g,path).getValue()
                          :DfaAttackAction.toHit(g,actor.getId(),victim,path).getValue();
                    if (tn>12 || tn==megamek.common.rolls.TargetRoll.CHECK_FALSE) continue;
                }
                accepted=true;
                return path;
            } catch (IllegalArgumentException refused) {
                note("discarded route "+refused.getMessage());
            } finally {
                if (!accepted && !actor.isDeployed()) {
                    actor.setPosition(pos);
                    actor.setFacing(old);
                    actor.setSecondaryFacing(secondary,false);
                    actor.setElevation(level);
                }
            }
        }
        return null;
    }

    // Supplemental choices in the same legal physical ballot. The push
    // value estimates a displacement, never a second damage packet.
    static void strikes(Game g, Entity a, Entity t, List<MixedUnits.Offer> out) {
        if (!(a instanceof Mek) || !(t instanceof Mek) || t.getPosition().distance(a.getPosition())!=1) return;
        for (var club:a.getClubs()) {
            if (club.isInoperable()) continue;
            var swing=new ClubAttackAction(a.getId(),t.getId(),club,megamek.common.ToHitData.HIT_NORMAL);
            int tn=swing.toHit(g).getValue();
            if (tn<=12) MixedUnits.add(out,t,ClubAttackAction.getDamageFor(a,club,t,false),tn,0,swing);
        }
        if (Wire6.limbBarred(a,Mek.LOC_LEFT_ARM) || Wire6.limbBarred(a,Mek.LOC_RIGHT_ARM)
              || t.hasDisplacementAttack() || a.hasDisplacementAttack()
              || g.getChargesVector().stream().anyMatch(q->q instanceof DisplacementAttackAction d
                    && (d.getTargetId()==t.getId() || d.getTargetId()==a.getId()))) return;
        var push=new PushAttackAction(a.getId(),t.getId(),t.getPosition());
        int tn=push.toHit(g).getValue();
        if (tn>12 || tn==megamek.common.rolls.TargetRoll.CHECK_FALSE) return;
        var next=t.getPosition().translated(a.getFacing());
        var h=g.getBoard(t).getHex(next);
        double gain=h==null ? 0.25*(t.getTotalArmor()+t.getTotalInternal())
              : 1+Math.max(0,g.getHexOf(t).getLevel()-h.getLevel())*t.getWeight()/10.
                +(h.containsAnyTerrainOf(Terrains.FIRE,Terrains.MAGMA,Terrains.WATER)?5:0);
        MixedUnits.add(out,t,gain,tn,0,push);
    }

    /** Map only actual mode changes, once per seat and unit. Do not
     * change the live game while constructing the remaining windows. */
    static void step(Princess bot,String name) throws InterruptedException {
        var g=bot.getGame();
        if (!enabled(g) || !(bot instanceof UnifiedNativeBot seat) || !g.getBoard().isGround()) return;
        int owner=bot.getLocalPlayer().getId(), round=g.getCurrentRound();
        var phase=g.getPhase();
        var pool=new LinkedHashSet<Entity>();
        for (var e:g.getEntitiesVector()) {
            if (e.getOwnerId()==owner && MixedUnits.commanded(e) && MixedUnits.live(e)
                  && (e.isDeployed() && e.getPosition()!=null || BotWire.waiting(g,e,name.equals("Start")))
                  && (e.hasAnyC3System() || e.getEquipment().stream().anyMatch(m->m.getModesCount()>1)
                      || ((Mek)e).hasTSM(true) || e.getCrew().getSlotCount()>1)) pool.add(e);
        }
        var replies=new LinkedHashMap<Entity,String>();
        long until=System.nanoTime()+3_500_000_000L;
        while (!pool.isEmpty() && System.nanoTime()<until) {
            var anchor=pool.getFirst();
            View v=null;
            try {
                v=project(g,anchor,false,name.equals("Start"));
                var frame=Wire6.request(v.game,v.actor,"STEP",seat.nativeRole(),"STEP\t"+name+"\n",
                      name.equals("Ranged") || name.equals("Physical"));
                var result=seat.askNative(seat.verifiedExecutable().toString(),v.header+frame).split("\t");
                if (!result[0].equals("STEP")) throw new IOException("bad step response");
                for (int k=1;k<result.length;k++) {
                    int sep=result[k].indexOf(':');
                    var real=g.getEntity(v.real(Integer.parseInt(result[k].substring(0,sep))));
                    if (real!=null && pool.contains(real) && real.getOwnerId()==owner && v.source.stream().anyMatch(e->e==real))
                        replies.putIfAbsent(real,result[k].substring(sep));
                }
                pool.removeAll(v.source);
            } catch (InterruptedException interrupted) {throw interrupted;}
            catch (Exception | LeagueSeat.Refusal | LinkageError skipped) {note("step "+name+" skip="+skipped);}
            finally {
                pool.remove(anchor);
                if (v!=null) BotWire.release(v.game);
            }
        }
        if (g!=bot.getGame() || g.getPhase()!=phase || g.getCurrentRound()!=round) return;
        for (var row:replies.entrySet()) {
            var e=row.getKey();
            if (e==g.getEntity(e.getId()) && e.getOwnerId()==owner) {
                try {
                    Wire6.applyStep(bot,g,owner,name,"STEP\t"+e.getId()+row.getValue());
                    note("step "+name+" actor="+e.getId());
                } catch (IllegalArgumentException changed) {note("changed step "+changed.getMessage());}
            }
        }
    }

    /** Import the same single-slot proof as LeaguePhysical's mixed turn.
     * A full-board offer remains mandatory, even if the local planner can
     * see a profitable push past the crop edge. */
    static String physical(UnifiedNativeBot bot, Game g, Entity actor, List<MixedUnits.Offer> offers, String prior)
          throws InterruptedException {
        if (!enabled(g) || !FieldOrders.large(g) || !g.getPhase().isPhysical() || g.getPhase().isSimultaneous(g)
              || offers.isEmpty() || !MixedUnits.commanded(actor) || !MixedUnits.mekOpponent(g,actor)
              || g.getChargesVector().stream().anyMatch(PushAttackAction.class::isInstance)
              || LobbyCompatibility.unsupportedIds(g)) return prior;
        var turn=bot.getMyTurn();
        View v=null;
        try {
            if (!prior.equals("-") && !(g.getEntity(offers.get(Integer.parseInt(prior)).target()) instanceof Mek)) return prior;
            v=project(g,actor,false,false);
            var wire=BotWire.snapshot(v.game,v.actor,"PHYS",bot.nativeRole());
            wire.append("PHASE\t1\t").append(g.getCurrentRound()).append("\t0\t0\nUSED\t0\t0\n");
            for (var unit:v.game.getEntitiesVector()) if (MixedUnits.roster(unit))
                wire.append(LeaguePhysical.Pose.read(unit).line(unit.getId()));
            wire.append("POOL\t1\nSEAT\t1\nTURNS\t0\nEND\n");
            String frame=LeaguePhysical.withMovementOrders(v.game,wire.toString());
            String reply=bot.askNative(bot.verifiedExecutable().toString(),frame+frame,"--phase","1,"+g.getCurrentRound()+",0,0,0,0");
            if (turn!=bot.getMyTurn() || g.getEntity(actor.getId())!=actor || !FieldOrders.eligible(bot,actor))
                throw new BlindFire.Stale();
            if (reply.contains("\tV6 ")) return prior;
            String[] f=reply.split("\t");
            if (f.length<6 || !f[0].equals("PHYS") || !f[1].equals("1") || !f[5].equals("0") || f[2].contains(",")) return prior;
            int target=v.real(Integer.parseInt(f[2]));
            for (int i=0;i<offers.size();i++) {
                var offer=offers.get(i);
                if (offer.target()!=target) continue;
                boolean match=switch (offer.action()) {
                    case PushAttackAction push -> f[3].equals("Push");
                    case PunchAttackAction punch -> f[3].equals(punch.getArm()==PunchAttackAction.LEFT?"PunchLeft":"PunchRight");
                    case KickAttackAction kick -> f[3].equals(kick.getLeg()==KickAttackAction.LEFT?"KickLeft":"KickRight")
                          || f[3].equals("KickEither") && f.length==8 && offer.tn()==Integer.parseInt(f[6])
                                && offer.damage()==100*Integer.parseInt(f[7]);
                    case ClubAttackAction club -> f[3].equals("FoundClub") && LeagueTreeClub.found(club.getClub())
                          && f.length==8 && offer.tn()==Integer.parseInt(f[6]) && offer.damage()==100*Integer.parseInt(f[7])
                          || !LeagueTreeClub.found(club.getClub()) && switch(club.getClub().getLocation()) {
                              case Mek.LOC_LEFT_ARM, Mek.LOC_LEFT_TORSO -> f[3].equals("WeaponLeft");
                              case Mek.LOC_RIGHT_ARM, Mek.LOC_RIGHT_TORSO -> f[3].equals("WeaponRight");
                              default -> false;
                          };
                    default -> false;
                };
                if (match) {
                    note("physical actor="+actor.getId()+" kind="+f[3]);
                    return Integer.toString(i);
                }
            }
            return prior;
        } catch (InterruptedException interrupted) {throw interrupted;}
        catch (BlindFire.Stale stale) {throw stale;}
        catch (Exception | LeagueSeat.Refusal | LinkageError skipped) {note("physical menu "+skipped);return prior;}
        finally {if (v!=null) BotWire.release(v.game);}
    }

    // BOT2 projects the body's facing and assumes a fresh choice of
    // posture. The mixed menu knows about turns already committed at TAG.
    static boolean freshPosture(Entity actor) {
        return !actor.getArmsFlipped() && !actor.getAlreadyTwisted()
              && actor.getSecondaryFacing()==actor.getFacing()
              && (actor.isProne() || actor.canChangeSecondaryFacing());
    }

    /** Only the frozen opening position may be the source. Run the ordinary
     * blind planner for this actor and bind every mount to a current legal
     * offer. A partial translation is not an order. The menu's first choice
     * stands for unsupported modes, split targets or a vehicle target. */
    static String volley(UnifiedNativeBot bot,Game frozen,Entity actor,List<MixedUnits.Offer> offers,
                         String prior) throws InterruptedException {
        if (!enabled(bot.getGame()) || !FieldOrders.large(bot.getGame()) || !BlindFire.active(bot.getGame())
              || !MixedUnits.commanded(actor) || offers.isEmpty() || frozen==bot.getGame()
              || frozen!=BlindFire.mixedView(bot.getGame(),actor)) return prior;
        if (!freshPosture(actor)) {
            String state="fixed posture actor="+actor.getId()+" facing="+actor.getFacing()
                  +" secondary="+actor.getSecondaryFacing()+" turned="+actor.getAlreadyTwisted()
                  +" reversed="+actor.getArmsFlipped();
            BlindFire.after(bot.getGame(),()->note(state));
            return prior;
        }
        View v=null;
        try {
            if (!prior.equals("-")) {
                var leader=offers.get(Integer.parseInt(prior.split(",")[0]));
                if (!(frozen.getEntity(leader.target()) instanceof Mek)) return prior;
            }
            v=project(frozen,actor,false,false);
            var a=v.actor;
            var b=BotWire.snapshot(v.game,a,"FIRE",bot.nativeRole());
            for (var w:a.getWeaponList()) {
                int eq=a.getEquipmentNum(w),loc=BotWire.loc(w.getLocation()),slot=BotWire.slot(a,w);
                if (eq<0 || loc<0 || slot<0 || !BotWire.ready(w) || !BotWire.declarable(w)) continue;
                b.append("WEAPON\t").append(eq).append('\t').append(loc).append('\t').append(slot).append("\t1\n");
            }
            b.append("POOL\t1\nSEAT\t1\nPHASE\t1\t").append(frozen.getCurrentRound())
                  .append("\t0\t0\nUSED\t0\t0\nSEED\t").append(bot.planningSeed()).append("\nEND\n");
            String request=LeaguePhysical.withMovementOrders(v.game,b.toString());
            String reply=bot.askNative(bot.verifiedExecutable().toString(),v.header+request+request);
            if (reply.contains("\tV6 ")) return prior;
            String[] f=reply.split("\t",-1);
            if (f.length!=5 && !(f.length==7 && f[5].equals("BIN")) || !f[0].equals("FIRE") || !f[1].equals("1"))
                return prior;
            int target=v.real(Integer.parseInt(f[3])),twist=Integer.parseInt(f[2]);
            var checked=offers;
            var match=matchVolley(actor,offers,target,twist,f);
            if (match==null && (f.length==7 || twist!=0)) {
                checked=MixedUnits.windowLoads(frozen,actor);
                match=matchVolley(actor,checked,target,twist,f);
            }
            if (match==null) {
                BlindFire.after(bot.getGame(),()->note("volley unmatched actor="+actor.getId()+" posture="+twist));
                return prior;
            }
            int heat=0;
            for (int i:match) heat+=checked.get(i).heat();
            int budget=Math.max(0,actor.getHeatCapacity()+4-actor.getHeat()-actor.heatBuildup);
            if (heat>budget) {
                int cost=heat;
                BlindFire.after(bot.getGame(),()->note("volley heat actor="+actor.getId()+" cost="+cost+" budget="+budget+" posture="+twist));
                return prior;
            }
            // Keep every original index intact, including the prior order
            // if any checked step above fails. Recheck exact loads on refresh.
            var chosen=new LinkedHashSet<Integer>();
            for (int i:match) {
                if (checked==offers) chosen.add(i);
                else { chosen.add(offers.size()); offers.add(checked.get(i)); }
            }
            BlindFire.after(bot.getGame(),()->note("volley actor="+actor.getId()+" shots="+chosen.size()+" posture="+twist));
            return chosen.stream().map(Object::toString).collect(java.util.stream.Collectors.joining(","));
        } catch (InterruptedException interrupted) {throw interrupted;}
        catch (Exception | LeagueSeat.Refusal | LinkageError skipped) {
            BlindFire.after(bot.getGame(),()->note("volley menu "+skipped));
            return prior;
        }
        finally { if (v!=null) BotWire.release(v.game); }
    }

    // Keep the worker's shot order. The offered posture is an identity
    // (including flipped arms), never a facing modulo six.
    static LinkedHashSet<Integer> matchVolley(Entity actor, List<MixedUnits.Offer> offers, int target,
                                              int twist, String[] f) {
        var bins=BotWire.namedBins(actor,f.length==7?f[6]:null);
        var chosen=new LinkedHashSet<Integer>();
        for (var token:f[4].split(",")) {
            int eq=Integer.parseInt(token), pick=-1;
            var bin=bins.get(eq);
            // BIN_AUTO omits the entry. The server fires the load already
            // linked to this gun. Never substitute another offered load.
            if (bin==null && actor.getEquipment(eq) instanceof megamek.common.equipment.WeaponMounted gun)
                bin=gun.getLinkedAmmo();
            for (int i=0;i<offers.size();i++) {
                var o=offers.get(i);
                if (o.target()==target && o.twist()==twist && o.action() instanceof WeaponAttackAction shot
                      && shot.getWeaponId()==eq && (bin==null?shot.getAmmoId()==Entity.NONE:actor.getEquipmentNum(bin)==shot.getAmmoId())) {
                    pick=i;break;
                }
            }
            if (pick<0 || !chosen.add(pick)) return null;
        }
        return chosen;
    }

    static MovePath move(UnifiedNativeBot bot, Entity actor) throws InterruptedException {
        var g=bot.getGame();
        if (actor.mpUsed!=0 || g.getPhase().isSimultaneous(g) || !g.getPhase().isMovement()
              || livePaths(g) || specialPath(g,actor)) return null;
        var turn=bot.getMyTurn();
        long begin=System.nanoTime();
        View v=null;
        try {
            v=project(g,actor,false,false,"queen".equals(bot.nativeRole()));
            var request=v.header+v.frame(bot.nativeRole(),bot.planningSeed());
            var reply=bot.askNative(bot.verifiedExecutable().toString(),request);
            if (g!=bot.getGame() || turn!=bot.getMyTurn() || !FieldOrders.eligible(bot,actor)
                  || g.getEntity(actor.getId())!=actor || v.source.stream().anyMatch(e->g.getEntity(e.getId())!=e)) return null;
            var path=checked(g,actor,v,reply);
            note("move actor="+actor.getId()+" roster="+v.size+" kept="+v.source.size()+" work="+v.workload
                  +" ms="+(System.nanoTime()-begin)/1000000+" legal="+(path!=null));
            return path;
        } catch (InterruptedException interrupted) {throw interrupted;}
        catch (Exception | LeagueSeat.Refusal | LinkageError unavailable) {
            note("menu actor="+actor.getId()+" reason="+unavailable);
            return null;
        } finally {
            if (v!=null) BotWire.release(v.game);
        }
    }
}
