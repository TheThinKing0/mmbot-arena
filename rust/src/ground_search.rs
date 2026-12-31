// Joint movement and firing search for a negotiated GROUND 2 seat. Keep a
// single activation order and full, separate Mek and vehicle sheets. The root
// moves are compiled by the client. All subsequent decisions use public state.
use super::{parse_position, R};
use crate::{position_score, queen_plan, search_plan};
use bot_sim::{
    combat,
    hex::{Board, Coord},
    los,
    mech::{Mech, MoveMode},
    other_targets::{resolve, wire},
    rng::Rng,
    unit::*,
    vehicles::{flight, round, rules, sideslip},
};
use move_planner::PublicState;
use std::{collections::HashSet, str::FromStr};

fn num<T: FromStr>(s: &str) -> R<T> {
    s.parse().map_err(|_| "bad ground number".to_string())
}
fn bit(s: &str) -> R<bool> {
    match s {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err("bad ground bit".into()),
    }
}
fn prob(t: i32) -> f64 {
    [36, 35, 33, 30, 26, 21, 15, 10, 6, 3, 1, 0][(t.clamp(2, 13) - 2) as usize] as f64 / 36.
}
#[derive(Clone, Copy)]
enum Sheet {
    Mek(usize),
    Tank(usize),
}
#[derive(Clone)]
struct Fighter {
    id: i32,
    side: u8,
    sheet: Sheet,
    flight: Option<i16>,
    elev: i16,
    at: Coord,
    face: u8,
    done: bool,
    speed: u16,
    tmm: i32,
    mov: i32,
    gun: i32,
    kg: u32,
    cooling: i32,
    heat: i32,
    charging: bool,
    prone: bool,
    guns: Vec<Gun>,
}
#[derive(Clone, Copy)]
struct Gun {
    sponson: bool,
    key: u32,
    long: i32,
    brackets: Option<[i32; 3]>,
    damage: f64,
    heat: i32,
    rear: bool,
}
#[derive(Clone)]
struct Branch {
    meks: Vec<Mech>,
    units: MixedState,
    roster: Vec<Fighter>,
}
#[derive(Clone, Copy, Debug)]
struct Route {
    at: Coord,
    face: u8,
    elev: i16,
    mp: u16,
    dist: u16,
    mov: i32,
    slips: u8,
    drift: Option<sideslip::Risk>,
    hull: bool,
    up: bool,
    charge: Option<(usize, i32)>,
}
#[derive(Clone, Copy, Debug)]
struct Fire {
    target: usize,
    key: u32,
    damage: f64,
    tn: i32,
    heat: i32,
    bin: Option<EquipmentId>,
    spend: u32,
}
#[derive(Clone)]
enum Action {
    Move(Route),
    Shoot([Option<u8>; 2], Vec<Fire>),
    Clear,
}
struct OptionRow {
    actor: usize,
    action: Action,
    prior: f64,
}
struct Search {
    board: Board,
    initial: Branch,
    options: Vec<OptionRow>,
    slots: Vec<u8>,
    declared: Vec<(usize, usize, u32)>,
    moving: bool,
    seed: u64,
}

impl Branch {
    fn index(&self, key: &str) -> R<usize> {
        let id = num::<i32>(key)?;
        self.roster
            .iter()
            .position(|a| a.id == id)
            .ok_or_else(|| "missing ground participant".into())
    }
    fn alive(&self, i: usize) -> bool {
        match self.roster[i].sheet {
            Sheet::Mek(k) => self.meks[k].alive,
            Sheet::Tank(k) => self.units.others[k].alive && !self.units.others[k].doomed,
        }
    }
    fn hp(&self, i: usize) -> f64 {
        if !self.alive(i) {
            return 0.;
        }
        match self.roster[i].sheet {
            Sheet::Mek(k) => f64::from(self.meks[k].total_armor() + self.meks[k].total_internal()),
            Sheet::Tank(k) => {
                let b = &self.units.others[k].body;
                (1..=6)
                    .filter_map(|n| b.location(n))
                    .filter_map(|l| b.section(l))
                    .map(|s| f64::from(s.armor) + f64::from(s.internal))
                    .sum()
            }
        }
    }
    fn vehicle(&self, i: usize) -> Option<&Vehicle> {
        match self.roster[i].sheet {
            Sheet::Tank(k) => self.units.others[k].body.vehicle(),
            _ => None,
        }
    }
    fn can_fire(&self, i: usize) -> bool {
        self.alive(i)
            && !self.roster[i].charging
            && match self.roster[i].sheet {
                Sheet::Mek(k) => !self.meks[k].shutdown && !self.meks[k].pilot_unconscious,
                Sheet::Tank(k) => {
                    let body = &self.units.others[k].body;
                    !matches!(body, Body::Vtol(_, f) if f.crashed_this_turn || f.pending_crash)
                        && body.vehicle().is_some_and(rules::can_fire)
                }
            }
    }
    fn advance(&mut self, board: &Board, i: usize, p: Route) -> R<()> {
        let a = &mut self.roster[i];
        match a.sheet {
            Sheet::Mek(k) => {
                let m = &mut self.meks[k];
                // A simulated reply can leave a building or bridge. The old
                // stand belongs to the old hex, including for pushes (p.135).
                if p.at != m.pos && board.has_bld() {
                    use bot_sim::bld6::{self, BRIDGE, DECK, ROOF};
                    let site = board.site(p.at);
                    let stand = if site.bld.class != 0 && p.elev > 0 {
                        if site.bld.kind == BRIDGE { DECK } else { ROOF }
                    } else {
                        bld6::ground_stand(site)
                    };
                    bld6::stand_on(m, stand);
                }
                m.pos = p.at;
                m.facing = p.face;
                m.moved_this_turn = true;
                m.move_mode = match p.mov {
                    0 => MoveMode::Stationary,
                    1 => MoveMode::Walk,
                    2 => MoveMode::Run,
                    _ => MoveMode::Jump,
                };
                m.hexes_moved = p.dist.min(255) as u8;
                m.movement_heat = bot_sim::build6::movement_heat(m, m.move_mode, m.hexes_moved);
                if p.up {
                    m.prone = false;
                    a.prone = false;
                }
                a.heat += i32::from(m.movement_heat);
            }
            Sheet::Tank(k) => {
                let u = &mut self.units.others[k];
                let pose = Pose {
                    hex: Some(p.at),
                    facing: p.face,
                    elevation: p.elev,
                    ..u.pose
                };
                let mode = match p.mov {
                    0 => Travel::Stationary,
                    1 => Travel::Cruise,
                    _ => Travel::Flank,
                };
                if let Body::Vtol(v, f) = &mut u.body {
                    rules::rotate(v, u.pose.facing, p.face);
                    u.pose=pose;
                    f.airborne=p.elev>0;
                    u.mobility.mode=match (p.mov,f.airborne) {
                        (0,_)=>Travel::Stationary,(1,true)=>Travel::VtolWalk,(2,true)=>Travel::VtolRun,
                        (1,false)=>Travel::Walk,_=>Travel::Run,
                    };
                    u.mobility.mp_spent=p.mp;
                    u.mobility.hexes_moved=p.dist;
                    u.mobility.moved=true;
                    a.flight=Some(p.elev);
                } else {
                    *u = round::move_to(u, pose, mode, p.mp, p.dist)?;
                }
                if let Body::Ground(_, v) = &mut u.body {
                    v.hull_down = p.hull;
                }
            }
        }
        a.at = p.at;
        a.elev = p.elev;
        a.face = p.face;
        a.tmm = rules::tmm(p.dist) as i32 + i32::from(a.flight.is_some() && (p.elev>0 || p.mp>0));
        a.mov = p.mov;
        a.done = true;
        a.charging = p.charge.is_some();
        Ok(())
    }
    fn strike(
        &mut self,
        board: &Board,
        from: usize,
        to: usize,
        damage: u32,
        physical: bool,
        rng: &mut Rng,
    ) {
        let a = &self.roster[from];
        let v = &self.roster[to];
        if damage == 0 || !self.alive(to) {
            return;
        }
        match v.sheet {
            Sheet::Mek(k) => {
                let arc = los::hit_arc(v.at, v.face, a.at);
                if physical {
                    let (loc, rear, tac) = combat::roll_hit_location(arc, rng);
                    combat::apply_damage(
                        board,
                        &mut self.meks[k],
                        loc,
                        rear,
                        damage,
                        tac,
                        false,
                        false,
                        rng,
                    );
                } else {
                    resolve::incoming(board, &mut self.meks[k], arc, &[damage], false, rng);
                }
            }
            Sheet::Tank(k) => {
                let side = rules::presented_side(v.at, v.face, a.at);
                let u = &mut self.units.others[k];
                // Normal groups use the targets lane's location, critical and motive tables.
                // For a protected hull we do not invent an entry direction.
                if u.body.vehicle().is_some_and(|v| v.hull_down) {
                    let loc = if u.body.location(5).is_some() {
                        Location::Turret
                    } else {
                        u.body.location(side).unwrap()
                    };
                    let _ = bot_sim::other_targets::damage(&mut u.body, loc, damage, physical);
                    if u.body.section(loc).is_some_and(|s| s.internal == 0) {
                        u.doomed = true;
                    }
                    return;
                }
                let group = resolve::Group {
                    side,
                    points: damage,
                    physical,
                    armored_motive: false,
                    power: resolve::Power::Other,
                    cargo: false,
                    effective: self.units.options.tacops_vehicle_effective,
                };
                if let Ok(effects) = resolve::group(u, &group, rng) {
                    if matches!(u.body,Body::Vtol(..)) {
                        let h=board.get(v.at);
                        let site=flight::Site{
                            minimum:if h.woods>0 { i16::from(h.woods_top())-i16::from(h.elevation)+1 }else{i16::from(h.water>0)},
                            landing_allowed:h.woods==0 && h.water==0 && !h.rubble && !h.mud && h.magma==0,
                            slip_can_land:h.road || (h.woods==0 && h.water==0 && !h.rough && !h.rubble),
                            water:h.water>0 && h.ice.is_none(),gravity:1.,fusion:false,
                            power:group.power,effective:group.effective,
                        };
                        for &event in &effects.follow_up {
                            if matches!(event,resolve::FollowUp::ForcedLanding|resolve::FollowUp::PilotCheck|resolve::FollowUp::Crash) {
                                let roll=i32::from(rng.roll_2d6());
                                let die=rng.d6();
                                let _=flight::resolve(u,flight::Failure::Hit(event),&site,roll,die,rng);
                            }
                        }
                    }
                    if effects
                        .follow_up
                        .contains(&resolve::FollowUp::HoverSinkCheck)
                        && board.get(v.at).water > 0
                    {
                        u.doomed = true;
                    }
                }
            }
        }
    }
}
fn air_route(f:&[&str],b:&Branch,i:usize,board:&Board)->R<Route> {
    let &[x,y,face,mp,dist,speed,level,path,_los]=f else{return Err("bad V1".into())};
    let Sheet::Tank(k)=b.roster[i].sheet else{return Err("Mek flight".into())};
    let (mp,dist,speed)=(num(mp)?,num(dist)?,num(speed)?);
    let leg=flight::route(&b.units.others[k],num(level)?,path,mp,dist,speed)?;
    let pose=leg.unit.pose;
    let at=Coord::new(num(x)?,num(y)?);
    if !board.in_bounds(at) || Some(at)!=pose.hex || pose.facing!=num::<u8>(face)? {return Err("flight endpoint".into())}
    Ok(Route{at,face:pose.facing,elev:pose.elevation,mp,dist,mov:i32::from(speed),slips:u8::from(leg.slip_risk>0.),drift:None,
        hull:false,up:false,charge:None})
}
fn route(f: &[&str], b: &Branch, i: usize, board: &Board) -> R<Route> {
    let &[x, y, face, mp, dist, mov, _cover, slips, charge, tn, path] = f else {
        return Err("short move".into());
    };
    let a = &b.roster[i];
    let mut at = a.at;
    let mut angle = a.face;
    let mut endpoint = at;
    // M1 has elevations on steps only. A hold or an immediate charge
    // stops on the original level, which need not be zero.
    let mut elev = a.elev;
    let mut up = false;
    let mut hull = b.vehicle(i).is_some_and(|v| v.hull_down);
    let mut reversed = false;
    let mut charged = false;
    if path != "-" {
        for step in path.split(',') {
            if charged {
                return Err("step after charge".into());
            }
            let (what, z) = step.split_once(':').ok_or("bad route")?;
            match what {
                "L" => angle = (angle + 5) % 6,
                "R" => angle = (angle + 1) % 6,
                "F" | "C" => {
                    at = at.neighbor(angle);
                    hull = false;
                    charged = what == "C";
                }
                "B" => {
                    at = at.neighbor((angle + 3) % 6);
                    reversed = true;
                    hull = false;
                }
                "H" if b.vehicle(i).is_some() => hull = true,
                "U" if b.vehicle(i).is_none() => up = true,
                _ => return Err("bad ground path".into()),
            }
            if !board.in_bounds(at) {
                return Err("off board step".into());
            }
            if !charged {
                endpoint = at;
                elev = num(z)?;
            }
        }
    }
    let target = if charged {
        let j = b.index(charge)?;
        if a.side == b.roster[j].side
            || at != b.roster[j].at
            || reversed
            || !b.roster[j].done
            || b.vehicle(i)
                .is_some_and(|v| !rules::can_fire(v) || v.motive.immobilised)
            || b.vehicle(i).is_none() && b.vehicle(j).is_some()
        {
            return Err("bad charge".into());
        }
        Some((j, num(tn)?))
    } else {
        if charge != "-1" {
            return Err("missing charge".into());
        }
        None
    };
    let mov = num(mov)?;
    if at != Coord::new(num(x)?, num(y)?) || angle != num(face)? || !(0..=2).contains(&mov) {
        return Err("inconsistent movement".into());
    }
    Ok(Route {
        at: endpoint,
        face: angle,
        elev,
        mp: num(mp)?,
        dist: num(dist)?,
        mov,
        slips: num(slips)?,
        drift: None,
        hull,
        up,
        charge: target,
    })
}
fn fire(f: &[&str], b: &Branch, i: usize) -> R<Action> {
    let &[target, a, d, shots] = f else {
        return Err("short volley".into());
    };
    if shots == "-" && target == "-1" {
        return Ok(Action::Shoot([None, None], vec![]));
    }
    if !b.can_fire(i) {
        return Err("inactive firer".into());
    }
    let face = |s: &str| -> R<Option<u8>> {
        if s == "-1" {
            Ok(None)
        } else {
            let f = num(s)?;
            if f >= 6 {
                return Err("bad bearing".into());
            }
            Ok(Some(f))
        }
    };
    let faces = [face(a)?, face(d)?];
    let mut salvo = vec![];
    let mut used = HashSet::new();
    for row in shots.split(',') {
        let fields: Vec<_> = row.split(':').collect();
        let &[key, bin, n, tn, power, v, h] = fields.as_slice() else {
            return Err("bad gun".into());
        };
        let j = b.index(v)?;
        let key = num(key)?;
        if b.roster[j].side == b.roster[i].side
            || !used.insert(key)
            || salvo.is_empty() && v != target
        {
            return Err("invalid shot".into());
        }
        let tn = num(tn)?;
        let damage = f64::from(num::<u32>(power)?) / 100.;
        if !(2..=12).contains(&tn) || damage > 1000. {
            return Err("bad shot value".into());
        }
        salvo.push(Fire {
            target: j,
            key,
            tn,
            damage,
            heat: i32::from(num::<u16>(h)?),
            bin: if bin == "-" {
                None
            } else {
                Some(EquipmentId(num(bin)?))
            },
            spend: num(n)?,
        });
    }
    if let Sheet::Tank(k) = b.roster[i].sheet {
        let packet: Vec<_> = salvo
            .iter()
            .map(|s| round::Shot {
                weapon: EquipmentId(s.key),
                bin: s.bin,
                rounds: s.spend,
            })
            .collect();
        round::fire(&b.units.others[k], faces, &packet)?;
    }
    Ok(Action::Shoot(faces, salvo))
}

// Old GROUND 2 frames omitted the accepted movement queue. Only a
// single adjacent order has an unambiguous ordinal. Never infer an order
// between two declarations from the roster or relax the ordinary parser.
pub(super) fn bind_legacy_order(ids: &[i32], units: &[Mech], meta: &mut [Vec<String>]) -> R<()> {
    let mut rows = meta.iter_mut().filter(|r| matches!(r[0].as_str(), "CHARGE" | "CDORDER"));
    let Some(row) = rows.next() else { return Ok(()) };
    let [kind, id, target, dfa, mp] = row.as_slice() else { return Ok(()) };
    if kind != "CHARGE" || rows.next().is_some() { return Ok(()) }
    let a = &units[super::actor_index(ids, id)?];
    let t = &units[super::actor_index(ids, target)?];
    if !a.moved_this_turn || a.pos.neighbor(a.facing) != t.pos {
        return Err("unbound pending movement attack".into());
    }
    *row = vec!["CDORDER".into(), "1".into(), id.clone(), target.clone(),
                dfa.clone(), mp.clone(), t.pos.x.to_string(), t.pos.y.to_string()];
    Ok(())
}

fn read(raw: &str) -> R<Search> {
    let (head, rest) = raw.split_once('\n').ok_or("missing header")?;
    let h: Vec<_> = head.split('\t').collect();
    let &["GROUND", "2", policy, phase] = h.as_slice() else {
        return Err("ground version".into());
    };
    let moving = match phase {
        "MOVE" => true,
        "FIRE" => false,
        _ => return Err("ground phase".into()),
    };
    let (sheets, rest) = rest.split_once("\nBOARD\n").ok_or("missing mixed board")?;
    let (snapshot, menu) = rest.split_once("MENU\n").ok_or("missing ground menu")?;
    let mut rd = std::io::Cursor::new(snapshot.as_bytes());
    #[cfg(not(test))]
    let s = parse_position(&mut rd, true)?;
    #[cfg(test)]
    let s = super::parse_snapshot(&mut rd, std::env::var_os("BOT_TEST_MEKS").unwrap_or_default().into(), true)?;
    if rd.position() != snapshot.len() as u64 || policy != s.policy {
        return Err("ground snapshot mismatch".into());
    }
    let units = wire::read(
        sheets,
        &s.ids.iter().map(|&id| EntityId(id)).collect::<Vec<_>>(),
    )?;
    let mut b = Branch {
        meks: s.units,
        units,
        roster: vec![],
    };
    let mut slots = vec![];
    let mut options = vec![];
    let mut declared = vec![];
    let mut costs = sideslip::PriceCache::default();
    for line in menu
        .strip_suffix("END\n")
        .ok_or("incomplete ground request")?
        .lines()
    {
        let f: Vec<_> = line.split('\t').collect();
        match f.as_slice() {
            ["S2", tail @ ..] if b.roster.is_empty() => {
                for side in tail {
                    slots.push(u8::from(bit(side)?));
                }
            }
            ["R2", id, side, done, speed, tmm, cooling, charging, kg] if options.is_empty() => {
                let id = num::<i32>(id)?;
                if b.roster.iter().any(|a| a.id == id) {
                    return Err("duplicate ground actor".into());
                }
                let (sheet, at, face, gun, prone, heat, mov, team) =
                    if let Some(k) = s.ids.iter().position(|&v| v == id) {
                        let m = &b.meks[k];
                        (
                            Sheet::Mek(k),
                            m.pos,
                            m.facing,
                            m.gunnery,
                            m.prone,
                            i32::from(m.heat),
                            m.attacker_move_mod(),
                            m.team,
                        )
                    } else {
                        let k = b
                            .units
                            .others
                            .iter()
                            .position(|u| u.id.0 == id)
                            .ok_or("unknown vehicle")?;
                        let u = &b.units.others[k];
                        (
                            Sheet::Tank(k),
                            u.pose.hex.ok_or("off board")?,
                            u.pose.facing,
                            u.gunnery,
                            false,
                            0,
                            match u.mobility.mode {
                                Travel::Cruise | Travel::VtolWalk | Travel::Walk => 1,
                                Travel::Flank | Travel::VtolRun | Travel::Run => 2,
                                _ => 0,
                            },
                            u.team,
                        )
                    };
                if !s.b.in_bounds(at) || team != num(side)? {
                    return Err("bad ground actor".into());
                }
                b.roster.push(Fighter {
                    id,
                    side: team,
                    sheet,
                    elev: match sheet {
                        Sheet::Tank(k) => b.units.others[k].pose.elevation,
                        Sheet::Mek(k) => i16::from(bot_sim::bld6::floor(&s.b, &b.meks[k]))
                            - i16::from(s.b.get(at).elevation),
                    },
                    flight:match sheet {
                        Sheet::Tank(k) if matches!(b.units.others[k].body,Body::Vtol(..))=>Some(b.units.others[k].pose.elevation),
                        _=>None,
                    },
                    at,
                    face,
                    done: bit(done)?,
                    speed: num(speed)?,
                    tmm: num(tmm)?,
                    mov,
                    gun: i32::from(gun),
                    kg: num(kg)?,
                    cooling: num(cooling)?,
                    heat,
                    charging: bit(charging)? || matches!(sheet, Sheet::Mek(k) if b.meks[k].charge.is_some()),
                    prone,
                    guns: vec![],
                });
            }
            [tag @ ("G2" | "GS2"), a, key, range, power, heat, rear, extra @ ..] if options.is_empty() => {
                let brackets = match extra {
                    [] => None,
                    ["C3R1",min,short,medium] if s.b.c3.is_some() =>
                        Some([num::<u16>(min)?.into(),num::<u16>(short)?.into(),num::<u16>(medium)?.into()]),
                    _ => return Err("ground range fields".into()),
                };
                let i = b.index(a)?;
                b.roster[i].guns.push(Gun {
                    sponson: *tag == "GS2",
                    key: num(key)?,
                    long: i32::from(num::<u16>(range)?),
                    brackets,
                    damage: f64::from(num::<u16>(power)?),
                    heat: i32::from(num::<u16>(heat)?),
                    rear: bit(rear)?,
                });
            }
            ["D2", a, t, key] if options.is_empty() => {
                if let (Ok(i), Ok(j)) = (b.index(a), b.index(t)) {
                    declared.push((i, j, num(key)?));
                }
            }
            [tag, a, rest @ ..] if options.len() < 65536 => {
                let i = b.index(a)?;
                if b.roster[i].side != 0 || b.roster[i].done {
                    return Err("invalid activation".into());
                }
                let (rest, drift) = match rest.split_last() {
                    Some((field, body)) if field.starts_with("S4=") && !sideslip::PriceCache::enabled() =>
                        (body, None),
                    Some((field, body)) if moving && (field.starts_with("S3=") || field.starts_with("S4=")) => {
                        let Sheet::Tank(k) = b.roster[i].sheet else { return Err("Mek sideslip".into()) };
                        let guns = b.roster[i].guns.iter().map(|g| (g.key, g.damage));
                        (body, Some(costs.read(field, &b.units.others[k], guns)?))
                    }
                    _ => (rest, None),
                };
                let mut action = match (*tag, moving) {
                    ("V1", true) => Action::Move(air_route(rest,&b,i,&s.b)?),
                    ("M1", true) => Action::Move(route(rest, &b, i, &s.b)?),
                    ("F1", false) => fire(rest, &b, i)?,
                    ("J1", false)
                        if rest.is_empty()
                            && b.vehicle(i).is_some_and(|v| {
                                rules::can_fire(v)
                                    && [&v.turret, &v.turret2]
                                        .into_iter()
                                        .flatten()
                                        .any(|t| t.jammed)
                            }) =>
                    {
                        Action::Clear
                    }
                    _ => return Err("invalid ground order".into()),
                };
                if let Some(risk) = drift {
                    let Sheet::Tank(k) = b.roster[i].sheet else { return Err("Mek sideslip".into()) };
                    if !matches!(b.units.others[k].body, Body::Ground(Drive::Hover, _) | Body::Vtol(..)) {
                        return Err("invalid sideslip vehicle".into());
                    }
                    let Action::Move(p) = &mut action else { return Err("non-move sideslip".into()) };
                    p.drift = Some(risk);
                }
                options.push(OptionRow {
                    actor: i,
                    action,
                    prior: 0.,
                });
            }
            _ => return Err("unknown ground row".into()),
        }
    }
    if options.is_empty()
        || !b.roster.iter().any(|a| a.side == 1)
        || b.roster.len() != b.units.others.len() + b.meks.iter().filter(|m| m.alive).count()
    {
        return Err("incomplete ground roster".into());
    }
    Ok(Search {
        board: s.b,
        initial: b,
        options,
        slots,
        declared,
        moving,
        seed: s.round as u64 * 65537 + 0x676e64,
    })
}

include!("ground_playout.rs");

#[cfg(test)]
mod review_units {
    use super::*;
    const MENU: &str = include_str!("../tests/fixtures/hover.menu");

    #[test]
    fn one_legacy_movement_order_has_a_known_sequence() {
        let ids = [7, 8];
        let board = Board::new_flat(6, 6);
        let mut ms = [Mech::from_template(0, 0, 0), Mech::from_template(1, 1, 0)];
        ms[0].pos = Coord::new(2, 3);
        ms[0].facing = 0;
        ms[0].moved_this_turn = true;
        ms[1].pos = Coord::new(2, 2);
        for dfa in [false, true] {
            ms[0].move_mode = if dfa { MoveMode::Jump } else { MoveMode::Walk };
            ms[0].charge = None;
            let raw: Vec<String> = format!("CHARGE 7 8 {} 3", u8::from(dfa)).split_whitespace().map(str::to_owned).collect();
            let mut meta = [raw.clone(), raw.clone()];
            bind_legacy_order(&ids, &ms, &mut meta).unwrap();
            assert!(super::super::read_charge_orders(&board, &ids, &meta, &mut ms, false).is_err());
            let mut meta = [raw];
            bind_legacy_order(&ids, &ms, &mut meta).unwrap();
            super::super::read_charge_orders(&board, &ids, &meta, &mut ms, false).unwrap();
            assert_eq!(ms[0].charge.unwrap().dfa, dfa);
        }
    }

    #[test]
    fn hold_keeps_nonzero_level() {
        for z in [-1, 1] {
            let mut s = read(&MENU.replacen("elev=0", &format!("elev={z}"), 1)).unwrap();
            let Action::Move(path) = s.options[0].action else { panic!() };
            assert_eq!(path.mp, 0);
            s.initial.advance(&s.board, 0, path).unwrap();
            assert_eq!(s.initial.units.others[0].pose.elevation, z);
        }
    }

    #[test]
    fn reply_leaves_its_old_structure() {
        use bot_sim::bld6::{INSIDE, ROOF, DECK, UNDER, GROUND};
        let mut s = read(MENU).unwrap();
        let b = &mut s.initial;
        let Action::Move(path) = s.options[1].action else { panic!() };
        let mut m = Mech::from_template(0, 0, 0);
        m.pos = b.roster[0].at;
        s.board.bld_mut(m.pos).class = bot_sim::bld6::LIGHT;
        b.roster[0].sheet = Sheet::Mek(0);
        b.meks.push(m);
        for stand in [INSIDE, ROOF, DECK, UNDER] {
            b.meks[0].pos = m.pos;
            b.meks[0].x6_mut().stand = stand;
            b.advance(&s.board, 0, path).unwrap();
            assert_eq!(b.meks[0].x6().stand, GROUND);
        }
    }

    #[test]
    fn a_tank_fires_from_the_deck_above_water() {
        use bot_sim::{bld6, x6::Bld};
        let mut s = read(&MENU.replacen("elev=0", "elev=1", 1)).unwrap();
        let b = &s.initial;
        let at = b.roster[0].at;
        s.board.get_mut(at).water = 2;
        *s.board.bld_mut(at) = Bld { kind: bld6::BRIDGE, deck: 1, class: bld6::HEAVY, ..Default::default() };
        assert_eq!(forecast(&s.board, b, 0, 1, &b.roster[0], &b.roster[1]).len(), 2);
    }

    #[test]
    fn a_crashed_vtol_has_no_return_fire_in_either_forecast() {
        use bot_sim::other_targets::forecast::{Battery, choose};
        let mut s = read(MENU).unwrap();
        let b = &mut s.initial;
        let unit = &mut b.units.others[1];
        let mut hull = unit.body.vehicle().unwrap().clone();
        hull.turret2 = None;
        unit.mounts.truncate(1);
        unit.mounts[0].location = Location::Front;
        b.roster[1].flight = Some(0);
        for crashed in [false, true] {
            let flight = Flight { crashed_this_turn: crashed, ..Default::default() };
            b.units.others[1].body = Body::Vtol(hull.clone(), flight);
            let u = &b.units.others[1];
            let t = &b.roster[0];
            let reply = choose(&s.board, u, &Battery::from_sheet(u), (t.at, 0), false, 0, |_| false);
            assert_eq!(reply.is_some_and(|r| r.expected > 0.), !crashed);
            assert_eq!(forecast(&s.board, b, 1, 0, &b.roster[1], t).is_empty(), crashed);
        }
    }

    #[test]
    fn water_surface_and_damaged_crew() {
        let hover = MENU.replacen("drive=TRACKED","drive=HOVER",1);
        let mut s = read(&hover).unwrap();
        let b = &s.initial;
        let (a, t) = (&b.roster[0], &b.roster[1]);
        for water in [0, 1, 2] {
            s.board.get_mut(a.at).water = water;
            assert!(!forecast(&s.board, b, 0, 1, a, t).is_empty());
        }
        let loss = |raw: &str| {
            let s = read(raw).unwrap();
            let Action::Move(mut path) = s.options[0].action else {panic!()};
            path.slips = 0;
            let safe = s.rank_move(&s.initial, 0, path);
            path.slips = 1;
            safe - s.rank_move(&s.initial, 0, path)
        };
        let penalty = hover.replacen("penalty=0","penalty=1",1);
        let wounded = penalty.replacen("driver=0","driver=1",1).replacen("commander=0","commander=1",1);
        assert!((loss(&wounded) / loss(&penalty) - 26. / 10.).abs() < 0.00001);
    }

    #[test]
    fn right_sponson_reaches_aft() {
        let fixed = MENU.replacen("W1\t10\t0\tloc=5","W1\t10\t0\tloc=2",1);
        for (prefix, expected) in [("G2", false), ("GS2", true)] {
            let s = read(&fixed.replacen("G2\t10\t0", &format!("{prefix}\t10\t0"), 1)).unwrap();
            let b = &s.initial;
            let mut a = b.roster[0].clone();
            a.face = 0;
            assert_eq!(forecast(&s.board,b,0,1,&a,&b.roster[1]).iter().any(|q|q.key==0),expected);
        }
    }

    #[test]
    fn unjam_or_take_a_better_shot() {
        let jam = include_str!("../tests/fixtures/turret.menu");
        let pick = super::super::target_policy::attack;
        assert_eq!(pick(jam).unwrap(), "PICK\t10\tJ1");
        assert!(pick(&jam.replace("jam=1", "jam=0")).is_err());
        let shot = jam.replace("\nEND\n", "\nO1\t11\t2000\t2\t0\tW1\t1\t2\t-1\t0\t0\nEND\n");
        assert_eq!(pick(&shot).unwrap(), "PICK\t10\t0");
    }
}
