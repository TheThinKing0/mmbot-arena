//! Fire choices for the on-board Mek artillery rules. The authority rechecks the
//! selected orders and determines impact against the actual arrival positions.
use crate::{
    alternating_turns as turns,
    area6::{self, Blast, Launch},
    arrow6::{self, Flight, Order},
    combat::WeaponDeclaration as Shot,
    fire_smoke::{self, HexAttack},
    hex::{Board, Coord},
    mech::{Mech, Munition, WeaponType},
    phase_history, spotter_plan,
};

/// Exact distribution of 2d6 and a uniform scatter direction. Keep clipped
/// results and off-board misses in the denominator (Core pp.181–183).
pub fn expected(
    board: &Board,
    ms: &[Mech],
    team: u8,
    launch: Launch,
    aim: Coord,
    // The aim is a unit on a roof.
    roof: bool,
    gun: WeaponType,
    tn: i32,
) -> f32 {
    expected_cached(board,ms,team,launch,aim,roof,gun,tn,&mut [])
}

// Only non-roof Arrow impacts share this table. Shells retain the original path.
fn expected_cached(board:&Board, ms:&[Mech], team:u8, launch:Launch, aim:Coord, roof:bool,
                   gun:WeaponType, tn:i32, cache:&mut [f32]) -> f32 {
    let arrow = arrow6::launcher(gun);
    let distant = arrow && launch.origin.distance(aim) >= 18;
    let impact = |center: Coord| {
        let roof = roof && center == aim;
        let blast = if arrow {
            Blast {
                center,
                damage: 20,
                ring: 10,
                roof,
            }
        } else {
            Blast { roof, ..Blast::shell(center, gun) }
        };
        // A structure that comes down hurts whom it holds (p.136).
        let falls: f32 = blast.structures(board).into_iter().map(|(c, points)|
            crate::bldcalc6::p_destroy(board.bld(c), &[(1.0, points.into())]) * crate::bldcalc6::destroyed_value(board, ms, c, team)).sum();
        // Tanks, squads and platoons count like Meks, on both sides.
        let others: f32 = board.bystanders.iter().flat_map(|e| e.struck(board, ms, team, blast))
            .map(|(friend, loss)| if friend { -1.5 * loss } else { loss }).sum();
        falls + others + ms.iter()
            .map(|m| {
                let loss = f32::from(blast.points(board, m));
                if loss == 0.0 {
                    return 0.0;
                }
                let worth = if arrow {
                    1.0
                } else {
                    crate::armour6::weapon_worth(m, gun, 0)
                };
                loss * worth * if m.team == team { -1.5 } else { 1.0 }
            })
            .sum::<f32>()
    };
    let mut impact = |c| cell_value(board,cache,c,&impact);
    let mut total = 0.;
    let direct = impact(aim);
    for roll in 2..=12i32 {
        let ways = (6 - (roll - 7).abs()) as f32;
        total += ways
            * if roll >= tn {
                direct
            } else {
                (0..6)
                    .map(|dir| impact(launch.scatter(aim, tn - roll, dir, distant)))
                    .sum::<f32>()
                    / 6.
            };
    }
    total / 36.
}

fn grids(board: &Board, ms: &[Mech], team: u8, ring: bool) -> Vec<Coord> {
    let mut out = Vec::new();
    let others = board.bystanders.iter().flat_map(|e| {
        let side = e.beside(ms, team);
        e.sheets.others.iter().filter(move |u| u.alive && !u.doomed && u.team != side).filter_map(|u| u.pose.hex)
    });
    for at in ms
        .iter()
        .filter(|t| t.alive && t.team != team).map(|t| t.pos).chain(others).filter(|&p| board.in_bounds(p))
    {
        out.push(at);
        if ring {
            out.extend(
                (0..6)
                    .map(|dir| at.neighbor(dir))
                    .filter(|&p| board.in_bounds(p)),
            );
        }
    }
    out.sort_unstable_by_key(|p| (p.x, p.y));
    out.dedup();
    out
}

/// Reconsider an ordinary proposal before publication. Prefer the selected
/// unit on ties. The old prefix, named unit spotters and their bins are fixed.
pub(crate) fn cannons(board: &Board, ms: &[Mech], d: &mut Shot) -> Vec<HexAttack> {
    let i = d.attacker_idx;
    let a = &ms[i];
    if !area6::armed(a) || spotter_plan::named(d).is_some() {
        return vec![];
    }
    let own = crate::heat_worth::Own::of(board, a);
    let mut hex = turns::hex_attacks();
    let first = hex.len();
    let mut declared = turns::declared();
    let spots = turns::spot_orders();
    let finders = turns::club_finders();
    for w in 0..a.num_weapons as usize {
        let gun = a.weapons[w].wtype;
        if !area6::cannon(gun) || !a.weapon_ready(w) {
            continue;
        }
        let twist = d.posture();
        let launch = Launch::new(a, w, twist);
        let bit = 1 << w;
        let secondary = d.secondary_weapon_mask & bit != 0;
        let selected = if secondary {
            d.secondary_target_idx
        } else {
            (d.weapon_mask & bit != 0).then_some(d.target_idx)
        };
        // The other guns' heat and that of the cannons already laid on a hex.
        let others = crate::heat6::end_heat(board, a, &if selected.is_some() { spotter_plan::withdraw_weapons(*d, bit) } else { *d })
            + hex[first..].iter().map(|h| i32::from(a.weapons[h.w_idx].wtype.spec().heat)).sum::<i32>();
        let price = own.after(others + i32::from(gun.spec().heat)) - own.after(others) + 0.2;
        let mut value = price;
        let mut keep = false;
        if let Some(t) = selected {
            let plan = spotter_plan::plan_with_hex(board, ms, &declared, &hex, &spots);
            if let Some((tn, ..)) =
                crate::combat::weapon_to_hit_planned(board, ms, i, t, w, twist, secondary, &plan)
            {
                let v = expected(board, ms, a.team, launch, ms[t].pos, area6::on_roof(board, &ms[t]), gun, tn);
                if v > value {
                    keep = true;
                    value = v;
                }
            }
        }
        let mut rest = if selected.is_some() {
            spotter_plan::withdraw_weapons(*d, bit)
        } else {
            *d
        };
        rest.set_posture(twist);
        let Some(bin) = (0..a.num_ammo as usize)
            .filter(|&k| crate::fire6::bin_feeds(a, w, k))
            .filter(|&k| {
                hex[first..]
                    .iter()
                    .filter(|h| h.x6().bin == k as u8 + 1)
                    .count()
                    < a.ammo[k].shots as usize
            })
            .min_by_key(|&k| a.ammo[k].shots)
        else {
            continue;
        };
        let mut best = None;
        declared.push(rest);
        for aim in grids(board, ms, a.team, gun == WeaponType::LongTomCannon) {
            // Where a structure stands, the shot is one at the structure (Core pp.135-136).
            let kind = crate::bldfire6::target_kind(board, aim).unwrap_or_default();
            if !launch.covers(aim) || kind == 0 && !fire_smoke::line_known(board, a, aim) {
                continue;
            }
            let mut h = HexAttack {
                attacker: i,
                w_idx: w,
                hex: aim,
                twist,
                secondary: rest.weapon_mask != 0,
                x6: Default::default(),
            };
            if let Some(old) = hex[first..].first() {
                // One new grid per volley keeps secondary roles and order unambiguous.
                if old.hex != aim {
                    continue;
                }
                h.secondary = old.secondary;
            }
            h.x6_mut().bin = bin as u8 + 1;
            h.x6_mut().kind = kind;
            let direct = if kind == 0 { fire_smoke::hex_sight(board, a, aim) } else { crate::los::structure_los(board, a, aim, crate::bldfire6::left_side(board, a, aim)) }.has_los;
            for spot in 0..=ms.len() {
                if direct != (spot == 0)
                    || spot != 0 && (finders.contains(&(spot - 1)) || ms[spot - 1].team != a.team)
                {
                    continue;
                }
                h.x6_mut().spotter = spot as u8;
                if kind != 0 && spot != 0 {
                    if crate::bldfire6::spotter_mod(board, ms, i, spot - 1, aim).is_none() { continue; }
                    // One that has not declared yet is expected to fire.
                    let firing = |s: usize| hex.iter().any(|x| x.attacker == s) || !declared.iter().any(|x| x.attacker_idx == s && x.weapon_mask | x.secondary_weapon_mask == 0);
                    crate::bldfire6::note_spotters(board, ms, std::slice::from_mut(&mut h), firing);
                }
                hex.push(h);
                let plan = spotter_plan::plan_with_hex(board, ms, &declared, &hex, &spots);
                if spot != 0 && plan.spots[spot - 1] != Some(h.target()) { hex.pop(); continue; }
                if let Some(tn) = fire_smoke::planned_hex(board, a, &h, Some(&plan)) {
                    let v = expected(board, ms, a.team, launch, aim, false, gun, tn);
                    if v > value
                        && phase_history::roles(board, a, ms, &rest, &hex).is_ok()
                        && phase_history::check_volley(a, &rest, &hex).is_ok()
                    {
                        best = Some(h);
                        value = v;
                    }
                }
                hex.pop();
            }
        }
        declared.pop();
        if let Some(h) = best {
            hex.push(h);
            *d = rest;
        } else if !keep
            && selected.is_some()
            && phase_history::roles(board, a, ms, &rest, &hex).is_ok()
        {
            *d = rest;
        }
    }
    let mine = hex.split_off(first);
    // A gun whose damage does not pay for its heat beside the cannons stays silent.
    let cannon = (0..a.num_weapons as usize).any(|w| (d.weapon_mask | d.secondary_weapon_mask) >> w & 1 != 0 && area6::cannon(a.weapons[w].wtype));
    while !mine.is_empty() || cannon {
        let laid = mine.iter().map(|h| i32::from(a.weapons[h.w_idx].wtype.spec().heat)).sum::<i32>();
        let worth = |d: &Shot| {
            let mut all = declared.clone();
            all.push(*d);
            guns(board, ms, d, &all, false).unwrap_or(0.0) - own.after(crate::heat6::end_heat(board, a, d) + laid)
        };
        let now = worth(d);
        let mask = d.weapon_mask | d.secondary_weapon_mask;
        let less = (0..a.num_weapons as usize).filter(|&w| mask >> w & 1 != 0 && !area6::cannon(a.weapons[w].wtype)).map(|w| {
            let twist = d.posture();
            let mut less = spotter_plan::withdraw_weapons(*d, 1 << w);
            less.set_posture(twist);
            (worth(&less), less)
        }).max_by(|x, y| x.0.total_cmp(&y.0));
        match less {
            // A flank shot can survive the last forward gun. The forward
            // hex would then have to lead, changing the price of both shots.
            Some((value, less)) if value > now && phase_history::roles(board, a, ms, &less, &mine).is_ok() => *d = less,
            _ => break,
        }
    }
    mine
}

/// Same tie-break on the server and in a native request. A more valuable
/// target with less remaining protection is worth the greater chance of a kill.
pub fn lock_value(bv: u32, protection: u32) -> u64 {
    (u64::from(bv) + 1) * 10000 / (u64::from(protection) + 20)
}

pub fn home(ms: &[Mech], eligible: &[usize]) -> Option<usize> {
    eligible.iter().copied().max_by_key(|&i| {
        let m = &ms[i];
        (
            lock_value(m.bv.into(), m.armor.iter().chain(&m.x6().center_leg[..1]).map(|&x| u32::from(x)).sum()),
            std::cmp::Reverse(m.id),
        )
    })
}

fn homing_value(f: Flight, ms: &[Mech]) -> f32 {
    let Some(t) = home(ms, &f.candidates(ms)) else {
        return 0.0;
    };
    let collateral = ms
        .iter()
        .filter(|m| m.alive && m.pos == ms[t].pos && m.team == f.team)
        .count();
    18.75 - 7.5 * collateral as f32
}

/// Chance that `m` is at `at` in the next firing phase, by what it can do in its next move: a Mek that cannot move stays, a prone one
/// mostly, any other goes somewhere within its running MP.
struct Mobility {
    pos: Coord,
    stay: f32,
    reach: i32,
    share: f32,
}

impl Mobility {
    fn of(board: &Board, m: &Mech) -> Self {
        let mp = i32::from(m.effective_run_mp().max(m.effective_jump_mp()));
        let stay = if m.is_immobile() || mp == 0 { 0.9 } else if m.prone { 0.4 } else { 0.1 };
        let reach = if m.prone { (mp - 2).max(1) } else { mp }.min(12);
        let mut hexes = 0;
        for x in (m.pos.x - reach as i16).max(0)..=(m.pos.x + reach as i16).min(board.width - 1) {
            for y in (m.pos.y - reach as i16).max(0)..=(m.pos.y + reach as i16).min(board.height - 1) {
                hexes += i32::from(m.pos.distance(Coord::new(x, y)) <= reach);
            }
        }
        Self { pos: m.pos, stay, reach, share: (1.0 - stay) / hexes.max(1) as f32 }
    }

    fn at(&self, h: Coord) -> f32 {
        if h == self.pos { self.stay + self.share } else if self.pos.distance(h) <= self.reach { self.share } else { 0.0 }
    }
}

/// `expected` for a missile that lands next turn, on Meks that move before it does. Our own side knows the hex and keeps out of it.
fn expected_later(board: &Board, ms: &[Mech], moves: &[Mobility], team: u8, launch: Launch, aim: Coord, tn: i32) -> f32 {
    expected_later_cached(board,ms,moves,team,launch,aim,tn,&mut [])
}

fn cell_value(board:&Board, cache:&mut [f32], c:Coord, value:impl Fn(Coord)->f32) -> f32 {
    if cache.is_empty() {return value(c)}
    if !board.in_bounds(c) {return 0.}
    let slot = &mut cache[board.index(c)];
    if slot.is_nan() { *slot = value(c); }
    *slot
}

fn expected_later_cached(board:&Board, ms:&[Mech], moves:&[Mobility], team:u8, launch:Launch,
                         aim:Coord, tn:i32, cache:&mut [f32]) -> f32 {
    // Another unit is out of the blast if it can move that far. Nobody tells ours of the hex: PrincessFixed moves them.
    let others: Vec<_> = board.bystanders.iter().flat_map(|e| {
        let side = e.beside(ms, team);
        e.sheets.others.iter().filter(|u| u.alive && !u.doomed).filter_map(move |u| {
            let pos = u.pose.hex?;
            let reach = i32::from(u.mobility.current_mp.max(u.mobility.jump_mp).min(12));
            let stay = if reach == 0 { 0.9 } else { 0.2 };
            let go = Mobility { pos, stay, reach, share: (1.0 - stay) / (1 + 3 * reach * (reach + 1)) as f32 };
            Some((go, if u.team == side { -1.5 } else { 1.0 }, [20, 10].map(|n| crate::other_targets::weapons::blast(u, n, false))))
        })
    }).collect();
    let impact = |center: Coord| {
        if !board.in_bounds(center) { return 0.0; }
        others.iter().map(|(go, sign, [full, half])| {
            let ring: f32 = (0..6).map(|dir| go.at(center.neighbor(dir))).sum();
            sign * (full * go.at(center) + half * ring)
        }).sum::<f32>() + ms.iter().zip(moves).filter(|(m, _)| m.alive).map(|(m, go)| {
            if go.pos.distance(center) > go.reach + 1 { return 0.0; }
            let ring: f32 = (0..6).map(|dir| go.at(center.neighbor(dir))).sum();
            (20.0 * go.at(center) + 10.0 * ring) * if m.team == team { -0.5 } else { 1.0 }
        }).sum::<f32>()
    };
    let mut impact = |c| cell_value(board,cache,c,&impact);
    let direct = impact(aim);
    (2..=12i32).map(|roll| {
        (6 - (roll - 7).abs()) as f32 * if roll >= tn { direct } else {
            (0..6).map(|dir| impact(launch.scatter(aim, tn - roll, dir, true))).sum::<f32>() / 6.0
        }
    }).sum::<f32>() / 36.0
}

/// One launch worth considering: its order without the role, its worth as the primary and as a secondary target.
use crate::arrow_payload::Price;
#[derive(Clone, Debug, PartialEq)]
struct Launchable {
    order: Order,
    kind: Munition,
    primary: Price,
    secondary: Price,
    /// The hex may be the primary target beside the guns' ones (Core p.64).
    may_lead: bool,
    /// The hex lies in the forward arc.
    front: bool,
    /// It does and no target of the guns does: no other target can be the primary one.
    must_lead: bool,
}

// A torso twist, a different set of guns, or another spotter changes the legal
// orders. It does not change which firing lines a shell landing at c can obscure.
struct Position {
    board: Board,
    rules: crate::menu_memo::Rules,
    plain: bool,
    units: Vec<Mech>,
    actor: usize,
    aims: Vec<Coord>,
    forecast: Option<crate::arrow_payload::Forecast>,
    close: Vec<f32>,
    late: Vec<f32>,
    prices: std::collections::HashMap<(usize,i8,Coord,u8,i32),Price>,
    menus: Vec<Menu>,
}

#[derive(PartialEq)]
struct Declaration {
    shot: Shot,
    ordinary: Vec<Shot>,
    hex: Vec<HexAttack>,
    clubs: Vec<usize>,
    spots: Vec<crate::target6::SpotOrder>,
    arrow_spots: Vec<crate::target6::SpotOrder>,
}
struct Menu {
    key: Declaration,
    ways: Vec<Vec<Launchable>>,
}

// The two sides' launchers alternate during a rollout. The same positions recur
// with different dice. Keep only a few full positions on this search thread.
thread_local! {
    static RECENT: std::cell::RefCell<std::collections::VecDeque<Box<Position>>> =
        const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
}

fn launchables(board:&Board, ms:&[Mech], d:&Shot, ordinary:&[Shot]) -> Vec<Vec<Launchable>> {
    let i=d.attacker_idx;
    let rules=crate::menu_memo::rules();
    let key=Declaration {shot:*d, ordinary:ordinary.to_vec(), hex:turns::hex_attacks(), clubs:turns::club_finders(),
        spots:turns::spot_orders(), arrow_spots:turns::arrow_spots()};
    let mut pos=RECENT.with(|cell| {
        let mut recent=cell.borrow_mut();
        let k=recent.iter().rposition(|p| p.actor==i && p.plain==crate::bldcalc6::plain()
            && p.rules==rules && p.units==ms && crate::menu_memo::same_board(&p.board,board))?;
        recent.remove(k)
    }).unwrap_or_else(||Box::new(position(board,ms,i,rules)));
    let out=if let Some(hit)=pos.menus.iter().find(|m| m.key==key) {
        hit.ways.clone()
    } else {
        let ways=options(board,ms,&key,&mut pos);
        if pos.menus.len()<24 {pos.menus.push(Menu{key,ways:ways.clone()});}
        ways
    };
    #[cfg(feature="check_hits")]
    {
        let mut fresh=position(board,ms,i,rules);
        let key=Declaration {shot:*d, ordinary:ordinary.to_vec(), hex:turns::hex_attacks(), clubs:turns::club_finders(),
            spots:turns::spot_orders(), arrow_spots:turns::arrow_spots()};
        assert_eq!(out,options(board,ms,&key,&mut fresh),"stale launcher choices");
    }
    RECENT.with(|cell| {
        let mut recent=cell.borrow_mut();
        if recent.len()==6 {recent.pop_front();}
        recent.push_back(pos);
    });
    out
}

fn position(board:&Board,ms:&[Mech],i:usize,rules:crate::menu_memo::Rules) -> Position {
    let a=&ms[i];
    let mut aims = grids(board, ms, a.team, true);
    aims.extend(board.arrow_locks.iter().filter(|(side,_,_)| *side == a.team).map(|&(_,at,_)|at));
    // A TAG inside minimum range can be acquired from a legal launch grid.
    for dir in 0..6 {
        let pos = (0..7).fold(a.pos, |p, _| p.neighbor(dir));
        if board.in_bounds(pos) && !aims.contains(&pos) {
            aims.push(pos);
        }
    }
    let special = |kind| a.ammo[..a.num_ammo as usize].iter().any(|b| b.munition == kind && b.shots > 0 && !b.destroyed);
    let forecast = (crate::arrow_payload::enabled() && (special(Munition::SmokeIv) || special(Munition::InfernoIv)))
        .then(|| crate::arrow_payload::Forecast::new(board, ms, a.team, true, &mut aims));
    if forecast.is_some() {
        aims.sort_unstable_by_key(|p| (p.x,p.y));
        aims.dedup();
    }
    Position {board:board.clone(), plain:crate::bldcalc6::plain(),rules, units:ms.to_vec(), actor:i, aims, forecast,
        close:vec![f32::NAN;board.hexes.len()],late:vec![f32::NAN;board.hexes.len()],
        prices:Default::default(),menus:Vec::new()}
}

fn options(board:&Board,ms:&[Mech],key:&Declaration,pos:&mut Position) -> Vec<Vec<Launchable>> {
    let d=&key.shot;
    let ordinary=&key.ordinary;
    let i=d.attacker_idx;
    let a=&ms[i];
    let mines = board.switches.on(crate::equipment_switches::MINES)
        && a.ammo[..a.num_ammo as usize].iter().any(|b| b.munition == Munition::ThunderIv && b.shots > 0);
    let known = if mines { board.mines.visible(a.team) } else { Vec::new() };
    let mut mine_aims = Vec::new();
    if mines {
        for enemy in ms.iter().filter(|m| m.alive && m.team != a.team && board.in_bounds(m.pos)) {
            for dir in 0..6 {
                let at = enemy.pos.neighbor(dir);
                if board.in_bounds(at) && board.get(at).water == 0 && !mine_aims.contains(&at) { mine_aims.push(at); }
            }
        }
    }
    let Position {aims,forecast,close,late,prices,..}=pos;
    let plan=spotter_plan::plan_with_hex(board,ms,ordinary,&key.hex,&key.spots);
    if ms.iter().any(|m|m.team>1) {return vec![]}
    let structures: Vec<_> = key.hex.iter().filter(|h| h.attacker == i && h.x6().kind != crate::bldfire6::AT_GROUND).collect();
    let moves: Vec<_> = ms.iter().map(|m| Mobility::of(board, m)).collect();
    let mut out = vec![];
    for mount in (0..a.num_weapons as usize).filter(|&w| arrow6::launcher(a.weapons[w].wtype) && a.weapon_ready(w)) {
        let launch = Launch::new(a, mount, d.posture());
        let mut found: Vec<Launchable> = vec![];
        for kind in [Munition::Standard, Munition::Homing, Munition::ThunderIv, Munition::SmokeIv, Munition::InfernoIv].into_iter().filter(|&k| arrow6::load(k) || mines && k == Munition::ThunderIv) {
            let aims = if kind == Munition::ThunderIv { &mine_aims } else { &aims };
            let Some(bin) = (0..a.num_ammo as usize).filter(|&b| a.ammo[b].munition == kind && crate::fire6::bin_feeds(a, mount, b))
                .min_by_key(|&b| a.ammo[b].shots) else { continue };
            for &aim in aims.iter().filter(|&&p| board.in_bounds(p) && a.pos.distance(p) >= 7 && launch.covers(p)) {
                let seen = crate::los::anonymous(board, a, aim, 0).has_los;
                let spotters = std::iter::once(None).filter(|_| seen || kind == Munition::Homing)
                    .chain((0..ms.len()).filter(|&s| !seen && kind != Munition::Homing && s != i && ms[s].team == a.team).map(Some));
                for spotter in spotters {
                    let order = Order { shooter: i, mount, bin, aim, posture: d.posture(), spotter, second: false };
                    let Ok(solved) = arrow6::State::solve(board, ms, ordinary, &[order], &key.hex,&key.clubs,&plan) else { continue };
                    let f = solved[0].1;
                    let mut worth = |tn: i32| prices.entry((mount,d.posture(),aim,kind as u8,tn)).or_insert_with(|| {
                        if matches!(kind,Munition::SmokeIv | Munition::InfernoIv) {
                            return forecast.as_mut().unwrap().price(kind,launch,aim,tn)
                        }
                        Price::plain(match kind {
                        Munition::ThunderIv => crate::mines6::placement_value(&known,ms,a,aim,6) * crate::combat::prob_2d6(tn) * if f.distant() { 0.55 } else { 1.0 },
                        Munition::Homing => homing_value(f, ms).max(board.arrow_locks.iter()
                            .filter(|(side,at,_)| *side == f.team && at.distance(aim) <= 8)
                            .map(|&(_,at,value)| value as f32 / 100. - 7.5 * ms.iter().filter(|m|m.alive && m.team == f.team && m.pos == at).count() as f32)
                            .fold(0., f32::max)) * if f.distant() { 0.55 } else { 1.0 },
                        _ if f.distant() => expected_later_cached(board, ms, &moves, a.team, f.launch, aim, tn,late),
                        _ => expected_cached(board, ms, a.team, f.launch, aim, false, a.weapons[mount].wtype, tn,close),
                    })}).clone();
                    let primary = worth(f.tn);
                    if primary.value <= 0.0 { continue; }
                    let secondary = if kind == Munition::Homing || a.gunner() { primary.clone() } else { worth(f.tn + 1) };
                    let front = |p| crate::mek_turrets::front(a, d, p);
                    let guns = [(d.weapon_mask != 0).then_some(d.target_idx), d.secondary_target_idx];
                    let guns_front = guns.into_iter().flatten().any(|t| front(ms[t].pos)) || structures.iter().any(|h| front(h.hex));
                    // Preserve the declared primary gun target. A forward launch cannot follow a rear-only volley.
                    if !structures.is_empty() && front(aim) && !guns_front { continue; }
                    let must_lead = front(aim) && !guns_front && guns.iter().any(|t| t.is_some());
                    // The number of a homing missile does not change: it leads only where it must.
                    let may_lead = structures.is_empty() && (must_lead || kind != Munition::Homing && (front(aim) || !guns_front));
                    found.push(Launchable { order, kind, primary, secondary, may_lead, front: front(aim), must_lead });
                }
            }
        }
        out.push(found);
    }
    out
}

/// Expected damage of `d`'s own shots. `led`: an Arrow IV's hex is the primary target, so every gun fires at a secondary one;
/// `None` if that takes a shot past 12, which MegaMek refuses.
fn guns(board: &Board, ms: &[Mech], d: &Shot, ordinary: &[Shot], led: bool) -> Option<f32> {
    let i = d.attacker_idx;
    let plan = spotter_plan::plan_with_hex(board, ms, ordinary, &turns::hex_attacks(), &turns::spot_orders());
    let mut sum = 0.0;
    for w in (0..ms[i].num_weapons as usize).filter(|&w| (d.weapon_mask | d.secondary_weapon_mask) >> w & 1 != 0) {
        let t = if d.weapon_mask >> w & 1 != 0 { d.target_idx } else { d.secondary_for(w).unwrap_or(d.target_idx) };
        let units = crate::fire6::firing(ms, i, w, d.bin[w]);
        let second = led || crate::stealth6::is_secondary(ms, d, t);
        match crate::combat::weapon_to_hit_planned(board, &units, i, t, w, d.posture(), second, &plan) {
            Some((tn, _, indirect)) => sum += crate::combat::prob_2d6(tn) * crate::fire6::expected(board, &units, &units[i], &ms[t], w, d.x6().shots[w], indirect),
            None if led => return None,
            None => {}
        }
    }
    Some(sum)
}

/// The best launches beside `d`, and what guns and missiles together are worth less the cost of the heat, against holding fire.
/// Core pp.56, 64: the shooter names the primary target; every other one takes +1. A homing missile's number does not change.
fn volley(board: &Board, ms: &[Mech], d: &Shot, ordinary: &[Shot], ways: &[Vec<Launchable>], own: &crate::heat_worth::Own) -> (Vec<Order>, f32) {
    let a = &ms[d.attacker_idx];
    let structures = turns::hex_attacks().into_iter().filter(|h| h.attacker == d.attacker_idx && h.x6().kind != crate::bldfire6::AT_GROUND).collect::<Vec<_>>();
    let fires = d.weapon_mask | d.secondary_weapon_mask != 0 || !structures.is_empty();
    let heat = crate::heat6::end_heat(board, a, d) + structures.iter().filter_map(|h| {
        let spec = crate::bldfire6::shot_row(a,h.w_idx,h.x6())?;
        Some(i32::from(spec.heat)*i32::from(crate::bldfire6::rate(a,h.w_idx,h.x6())))
    }).sum::<i32>();
    let idle = own.after(crate::heat6::end_heat(board, a, &Shot::hold(d.attacker_idx)));
    let mut best = (vec![], guns(board, ms, d, ordinary, false).unwrap_or(0.0) - own.after(heat) + idle);
    // The primary target: the guns' own, or one of the hexes.
    let mut leads: Vec<(Option<Coord>, bool)> = vec![(fires.then_some(Coord::new(-1, -1)), false)];
    let mut aims: Vec<(Coord, bool)> = ways.iter().filter_map(|w| w.iter().filter(|x| x.may_lead).max_by(|a, b| a.primary.value.total_cmp(&b.primary.value)))
        .map(|x| (x.order.aim, x.front)).collect();
    aims.dedup();
    leads.extend(aims.into_iter().map(|(p, front)| (Some(p), front)));
    for (lead, front) in leads {
        let led = lead.is_some_and(|p| p.x >= 0);
        if lead.is_none() && ways.iter().flatten().any(|x| x.kind != Munition::Homing) { continue; }
        let mut spent = [0u16; crate::mech::MAX_AMMO_BINS];
        let (mut orders, mut now) = (vec![], heat);
        let Some(mut worth) = guns(board, ms, d, ordinary, led) else { continue };
        let mut prior = Vec::new();
        for way in ways {
            let first = |x: &Launchable| lead == Some(x.order.aim) && x.may_lead;
            let value = |x: &Launchable| if first(x) { x.primary.beside(&prior) } else { x.secondary.beside(&prior) };
            let left = |b: usize| a.ammo[b].shots.saturating_sub(spent[b]);
            // A hex in the forward arc comes before any target outside it.
            let open = |x: &Launchable| lead == Some(x.order.aim) || if led { front || !x.front } else { !x.must_lead };
            let Some((x, gain)) = way.iter().filter(|x| left(x.order.bin) > 0 && open(x))
                .map(|x|(x,value(x))).max_by(|p,q|p.1.total_cmp(&q.1)) else {continue};
            // The last rounds are kept for a better shot.
            let round = 0.4 + 4.0 / f32::from(left(x.order.bin) + 1);
            if gain <= round + own.after(now + 10) - own.after(now) { continue; }
            worth += gain - round;
            let price = if first(x) {&x.primary} else {&x.secondary};
            if let Some(effect)=price.exposure.as_deref() {prior.push(effect);}
            now += 10;
            spent[x.order.bin] += 1;
            orders.push(Order { second: !(lead == Some(x.order.aim) && x.may_lead), ..x.order });
        }
        let total = worth - own.after(now) + idle;
        if !orders.is_empty() && total > best.1 && arrow6::State::solutions(board, ms, ordinary, &orders, true).is_ok() {
            best = (orders, total);
        }
    }
    best
}

fn launches_now(ms: &[Mech], i: usize) -> bool {
    let a = &ms[i];
    a.weapons[..a.num_weapons as usize].iter().any(|w| arrow6::launcher(w.wtype))
        && !turns::club_finders().contains(&i) && !turns::spot_orders().iter().any(|p| p.0 == i)
        && (crate::arrow_payload::enabled() || !turns::hex_attacks().iter().any(|h| h.attacker == i && h.x6().kind != crate::bldfire6::AT_GROUND))
}

/// Value of the guns and launches beside a separately priced building attack.
/// The building menu has already charged for the heat of its own weapons.
pub(crate) fn value(board: &Board, ms: &[Mech], d: &Shot) -> f32 {
    let mut ordinary = turns::declared();
    ordinary.push(*d);
    let a = &ms[d.attacker_idx];
    let own = crate::heat_worth::Own::of(board,a);
    let ways = launchables(board,ms,d,&ordinary);
    let base = volley(board,ms,d,&ordinary,&[],&own).1;
    let joined = volley(board,ms,d,&ordinary,&ways,&own).1;
    let idle = crate::heat6::end_heat(board,a,&Shot::hold(d.attacker_idx));
    guns(board,ms,d,&ordinary,false).unwrap_or_default() + own.after(idle)
        - own.after(crate::heat6::end_heat(board,a,d)) + joined - base
}

/// The launches beside the declaration `d`. Never consults the other seat's secret solution: the caller supplies only its own
/// declaration and the public board. With no launch worth its heat and its round, none.
pub fn arrows(board: &Board, ms: &[Mech], d: &Shot) -> Vec<Order> {
    let i = d.attacker_idx;
    if d.has_more() || !launches_now(ms, i) { return vec![]; }
    let mut ordinary = turns::declared();
    if !ordinary.iter().any(|x| x.attacker_idx == i) { ordinary.push(*d); }
    let own = crate::heat_worth::Own::of(board, &ms[i]);
    volley(board, ms, d, &ordinary, &launchables(board, ms, d, &ordinary), &own).0
}

/// Before the declaration goes out: the torso twist and the guns that go best with the launchers. `d` stays as it is unless another
/// volley with a missile in it is worth more.
pub(crate) fn join(board: &Board, ms: &[Mech], d: &mut Shot) {
    let i = d.attacker_idx;
    let a = &ms[i];
    if d.has_more() || !launches_now(ms, i) || spotter_plan::named(d).is_some() { return; }
    let made = turns::declared();
    let own = crate::heat_worth::Own::of(board, a);
    let value = |d: &Shot| {
        let mut ordinary = made.clone();
        ordinary.push(*d);
        (ordinary, d.weapon_mask | d.secondary_weapon_mask)
    };
    let mut best: Option<(f32, Shot)> = None;
    let postures: Vec<i8> = if a.is_quad() || crate::mek_turrets::independent(a) { vec![d.posture()] } else { crate::quad6::twists(a).to_vec() };
    for twist in postures {
        if crate::tag6::check(a, 1, twist).is_err() && twist != d.posture() { continue; }
        let mut turned = *d;
        turned.set_posture(twist);
        if twist != d.posture() {
            let (ordinary, mask) = value(&turned);
            let plan = spotter_plan::plan_with_hex(board, ms, &ordinary, &turns::hex_attacks(), &turns::spot_orders());
            let lost = (0..a.num_weapons as usize).filter(|&w| mask >> w & 1 != 0).filter(|&w| {
                let t = if turned.weapon_mask >> w & 1 != 0 { turned.target_idx } else { turned.secondary_for(w).unwrap_or(turned.target_idx) };
                crate::combat::weapon_to_hit_planned(board, &crate::fire6::firing(ms, i, w, turned.bin[w]), i, t, w, twist,
                    crate::stealth6::is_secondary(ms, &turned, t), &plan).is_none()
            }).fold(0u32, |m, w| m | 1 << w);
            if lost != 0 {
                turned = spotter_plan::withdraw_weapons(turned, lost);
                turned.set_posture(twist);
            }
        }
        let mut ways = None;
        // With all the guns, then without the one whose loss leaves the best volley, for as long as that helps.
        let mut kept = turned;
        let mut last = f32::MIN;
        loop {
            let (ordinary, mask) = value(&kept);
            let ways = ways.get_or_insert_with(|| launchables(board, ms, &kept, &ordinary));
            let (orders, total) = volley(board, ms, &kept, &ordinary, ways, &own);
            if kept == *d { best = best.filter(|b| b.0 > total).or(Some((total, *d))); }
            else if !orders.is_empty() && best.as_ref().is_none_or(|b| total > b.0 + 0.5) { best = Some((total, kept)); }
            if total <= last { break; }
            last = total;
            let next = (0..a.num_weapons as usize).filter(|&w| mask >> w & 1 != 0).map(|w| {
                let mut less = spotter_plan::withdraw_weapons(kept, 1 << w);
                less.set_posture(twist);
                let (ordinary, _) = value(&less);
                (volley(board, ms, &less, &ordinary, ways, &own).1, less)
            }).max_by(|x, y| x.0.total_cmp(&y.0));
            let Some((_, less)) = next else { break };
            kept = less;
        }
    }
    if let Some((_, chosen)) = best { *d = chosen; }
}

/// What the Arrow IV launchers of `hyp`, a pose after a move, can be expected to do from there, as the salvo search says it for the
/// other guns: the best enemy seven hexes away or more in any arc a torso twist gives, for as many launchers as the heat allows.
/// A homing missile counts as far as a TAG of our side can reach that enemy.
/// `moved`: enemies placed elsewhere by the caller's forecast.
pub fn pose(board: &Board, ms: &[Mech], i: usize, hyp: &Mech, moved: &[(usize, Mech)]) -> f32 {
    let ready = |w: usize| arrow6::launcher(hyp.weapons[w].wtype) && hyp.weapon_ready(w)
        && (0..hyp.num_ammo as usize).any(|b| crate::fire6::bin_feeds(hyp, w, b));
    if hyp.num_weapons == 0 || !(0..hyp.num_weapons as usize).any(ready) { return 0.0; }
    let (base, cooling) = crate::queen_planner::heat_base_and_cooling(board, hyp);
    let most = ((cooling - base + 8) / 10).max(0) as usize;
    let twists: &[i8] = if hyp.prone || hyp.is_quad() { &[0] } else { &[0, -1, 1] };
    let own = i32::from(hyp.gunnery) + 4 + hyp.attacker_move_mod() + hyp.heat_fire_mod() + hyp.sensor_fire_mod();
    let loaded = |w: usize, kind| (0..hyp.num_ammo as usize).any(|b| hyp.ammo[b].munition == kind && crate::fire6::bin_feeds(hyp, w, b));
    let tags = if (0..hyp.num_weapons as usize).any(|w| ready(w) && loaded(w, Munition::Homing)) { TagReach::of(ms, i, hyp) } else { None };
    let mut best = 0.0f32;
    for (k, base_enemy) in ms.iter().enumerate().filter(|(k, m)| *k != i && m.alive && m.team != hyp.team) {
        let enemy = moved.iter().find(|x| x.0 == k).map_or(base_enemy, |x| &x.1);
        let dist = hyp.pos.distance(enemy.pos);
        if dist < 7 { continue; }
        let standard = if dist >= 18 { 2.5 } else {
            let los = crate::los::anonymous(board, hyp, enemy.pos, 0);
            let p = crate::combat::prob_2d6(own + los.modifier - i32::from(los.target_woods) - i32::from(los.partial_cover));
            if los.has_los { 20.0 * p + 5.0 * (1.0 - p) } else { 0.0 }
        };
        let homing = tags.as_ref().map_or(0.0, |t| 18.75 * crate::combat::prob_2d6(4) * t.chance(board, k, enemy) * if dist >= 18 { 0.55 } else { 1.0 });
        if standard.max(homing) <= 0.0 { continue; }
        for &twist in twists {
            let mut each: Vec<f32> = (0..hyp.num_weapons as usize).filter(|&w| ready(w) && Launch::new(hyp, w, twist).covers(enemy.pos))
                .map(|w| f32::max(if loaded(w, Munition::Standard) { standard } else { 0.0 }, if loaded(w, Munition::Homing) { homing } else { 0.0 })).collect();
            each.sort_by(|a, b| b.total_cmp(a));
            best = best.max(each.iter().take(most).sum());
        }
    }
    best
}

/// The TAG carriers of one side, one of them placed at the pose in question.
struct TagReach {
    units: Vec<Mech>,
    carriers: Vec<usize>,
    mover: usize,
}

impl TagReach {
    fn of(ms: &[Mech], i: usize, hyp: &Mech) -> Option<Self> {
        let carriers: Vec<usize> = ms.iter().enumerate()
            .filter(|&(j, m)| m.team == hyp.team && crate::tag6::takes_turn(if j == i { hyp } else { m })).map(|(j, _)| j).collect();
        if carriers.is_empty() { return None; }
        let mut units = ms.to_vec();
        units[i] = *hyp;
        Some(Self { units, carriers, mover: i })
    }

    /// That one of them hits `enemy`, unit `k`, with TAG: from where it stands, or, another unit than the mover, half as likely at
    /// long range from where it can still go.
    fn chance(&self, board: &Board, k: usize, enemy: &Mech) -> f32 {
        let mut units = std::borrow::Cow::Borrowed(&self.units[..]);
        if units[k].pos != enemy.pos { units.to_mut()[k] = *enemy; }
        1.0 - self.carriers.iter().map(|&j| {
            let m = &units[j];
            let mounts: Vec<usize> = (0..m.num_weapons as usize).filter(|&w| m.weapons[w].wtype.is_tag() && m.weapon_ready(w)).collect();
            let twists: &[i8] = if m.prone || m.is_quad() { &[0] } else { &[0, -1, 1] };
            let now = mounts.iter().flat_map(|&w| twists.iter().map(move |&t| (w, t)))
                .filter_map(|(w, t)| crate::tag6::to_hit(board, &units, j, k, w, t)).min().map_or(0.0, crate::combat::prob_2d6);
            let reach = mounts.iter().map(|&w| m.weapons[w].wtype.spec().long_range).max().unwrap_or(0) + i32::from(m.effective_run_mp());
            let later = if j != self.mover && m.pos.distance(enemy.pos) <= reach { 0.5 * crate::combat::prob_2d6(i32::from(m.gunnery) + 4) } else { 0.0 };
            1.0 - f32::max(now, later)
        }).product::<f32>()
    }
}

fn homing_ready(m: &Mech) -> bool {
    m.alive
        && !m.shutdown
        && !m.pilot_unconscious
        && (0..m.num_weapons as usize).any(|w| {
            arrow6::launcher(m.weapons[w].wtype)
                && m.weapon_ready(w)
                && (0..m.num_ammo as usize).any(|b| {
                    m.ammo[b].munition == Munition::Homing && crate::fire6::bin_feeds(m, w, b)
                })
        })
}

pub fn needs_tag(board: &Board, ms: &[Mech], team: u8) -> bool {
    board.incoming.iter().any(|row|matches!(row,arrow6::Announcement::Own(f) if f.team==team && f.kind==Munition::Homing))
        || ms.iter().any(|m| m.team==team && homing_ready(m))
}

/// Marginal damage made available by designating this enemy. On arrival even
/// an empty or destroyed launcher can have a live missile in the air.
pub fn designation(board: &Board, ms: &[Mech], team: u8, target: usize) -> f32 {
    if !needs_tag(board, ms, team) || crate::tag6::tagged(ms, team, target) {
        return 0.;
    }
    let pos = ms[target].pos;
    let due = board
        .incoming
        .iter()
        .filter(|row| {
            matches!(row,arrow6::Announcement::Own(f)
        if f.team==team && f.kind==Munition::Homing && f.aim.distance(pos)<=8)
        })
        .count();
    let ready = ms
        .iter()
        .filter(|m| m.team == team && homing_ready(m) && m.pos.distance(pos) <= 25)
        .count();
    let friends = ms
        .iter()
        .filter(|m| m.alive && m.team == team && m.pos == pos)
        .count();
    (18.75 - 7.5 * friends as f32).max(0.) * (due as f32 + 0.75 * ready as f32)
}

/// Value only visible information. An unseen standard aim is a reason to
/// avoid bunching up. It is never replaced with a secretly recorded hex.
pub fn exposure(board: &Board, ms: &[Mech], i: usize, mover: &Mech) -> f32 {
    use arrow6::Announcement::*;
    let tagged = ms
        .iter()
        .any(|m| m.team != mover.team && m.tagged == Some(i));
    let clustered = ms
        .iter()
        .enumerate()
        .any(|(j, m)| j != i && m.team == mover.team && m.alive && mover.pos.distance(m.pos) <= 1);
    board
        .incoming
        .iter()
        .map(|row| match row {
            Own(f) if f.team == mover.team && f.kind == Munition::Standard => {
                crate::combat::prob_2d6(f.tn)
                    * f32::from(
                        Blast {
                            center: f.aim,
                            damage: 20,
                            ring: 10,
                            roof: false,
                        }
                        .points(board, mover),
                    )
            }
            Incoming {
                kind: Munition::Homing,
                ..
            }
            | Public {
                kind: Munition::Homing,
                ..
            } if tagged => 18.75,
            Public {
                kind: Munition::Standard,
                aim: Some(center),
                ..
            } => {
                0.42 * f32::from(
                    Blast {
                        center: *center,
                        damage: 20,
                        ring: 10,
                        roof: false,
                    }
                    .points(board, mover),
                )
            }
            Incoming {
                kind: Munition::Standard,
                ..
            }
            | Public {
                kind: Munition::Standard,
                aim: None,
                ..
            } if clustered => 2.0,
            _ => 0.0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mech::{EngineType, LOC_LT, LOC_RT};
    fn scene(gun: WeaponType) -> (Board, Vec<Mech>) {
        turns::clear();
        let mut a = Mech::new_empty(
            0,
            0,
            0,
            "gun",
            100,
            1000,
            false,
            EngineType::Standard,
            false,
            4,
            0,
            25,
            [60; 11],
            [true; 2],
            [true; 2],
        );
        a.pos = Coord::new(6, 18);
        a.gunnery = 4;
        let mut target = a;
        target.id = 1;
        target.team = 1;
        target.pos = Coord::new(6, 10);
        a.add_weapon(gun, LOC_RT, false);
        a.add_ammo(gun, LOC_LT, 1);
        (Board::new_flat(20, 28), vec![a, target])
    }

    #[test]
    fn inferno_packets_share_the_outside_cap_including_an_incoming_missile() {
        use crate::arrow_payload::Forecast;
        let (mut b, mut ms)=scene(WeaponType::ArrowIV);
        let aim=ms[1].pos;
        ms[1].add_weapon(WeaponType::PPC,LOC_RT,false).unwrap();
        ms[1].heat=18;
        ms[1].active_heat_sinks=10;
        ms[1].outside_heat=5;
        b.arrow_after=Some(0);
        let launch=Launch::new(&ms[0],0,0);
        let mut m=Forecast::new(&b,&ms,0,true,&mut vec![]);
        let shot=m.price(Munition::InfernoIv,launch,aim,2);
        assert!(shot.value>0.);
        let paid=shot.exposure.as_deref().unwrap();
        assert!(shot.beside(&[paid]).abs()<0.001,"do not buy the same ten heat twice");
        assert_eq!(m.worth(Munition::SmokeIv,launch,aim,2),0.);
        let flight=Flight {shooter:0,team:0,mine_controller:None,mount:0,kind:Munition::InfernoIv,aim,launch,tn:2};
        b.incoming=vec![arrow6::Announcement::Launching(flight)];
        let mut known=Forecast::new(&b,&ms,0,true,&mut vec![]);
        assert!(known.worth(Munition::InfernoIv,launch,aim,2).abs()<0.001);
        b.incoming=vec![arrow6::Announcement::Incoming{shooter:1,mount:0,kind:Munition::InfernoIv}];
        let mut hidden=Forecast::new(&b,&ms,0,true,&mut vec![]);
        assert_eq!(hidden.worth(Munition::InfernoIv,launch,aim,2),shot.value);
    }

    #[test]
    fn smoke_iv_split_sight_along_the_north_edge_stays_on_the_board() {
        let (b,mut ms) = scene(WeaponType::ArrowIV);
        ms[0].pos = Coord::new(0,0);
        ms[1].pos = Coord::new(12,0);
        let mut aims = vec![];
        let _forecast = crate::arrow_payload::Forecast::new(&b,&ms,0,true,&mut aims);
        assert!(aims.len() > 2);
        assert!(aims.into_iter().all(|at| b.in_bounds(at)));
    }

    #[test]
    fn smoke_iv_saves_a_disarmed_lance_and_spares_our_clear_shot() {
        let (b,mut ms) = scene(WeaponType::ArrowIV);
        // A damaged pair, one side without guns. The only useful fire is across this lane.
        for m in &mut ms { m.base_walk = 1; m.gunnery = 2; }
        ms[0].ammo[0].munition = Munition::SmokeIv;
        ms[0].ammo[0].shots = 5;
        ms[1].facing = 3;
        for _ in 0..3 { ms[1].add_weapon(WeaponType::PPC, LOC_RT, false); }
        let aim = ms[1].pos;
        let mut aims = vec![];
        let mut forecast = crate::arrow_payload::Forecast::new(&b,&ms,0,true,&mut aims);
        let launch = Launch::new(&ms[0],0,0);
        let saved = forecast.worth(Munition::SmokeIv,launch,aim,5);
        assert!(saved > 1.0, "incoming fire prevented {saved}");
        let mut last = b.clone();
        last.arrow_after = Some(0);
        let mut final_turn = crate::arrow_payload::Forecast::new(&last, &ms, 0, true, &mut vec![]);
        assert_eq!(final_turn.worth(Munition::SmokeIv, launch, aim, 5), 0.);
        crate::arrow_payload::test_payloads(|| {
            assert!(!arrows(&b,&ms,&Shot::hold(0)).is_empty());
            assert!(arrows(&last, &ms, &Shot::hold(0)).is_empty());
        });
        ms[1].num_weapons = 0;
        for _ in 0..3 { ms[0].add_weapon(WeaponType::PPC, LOC_RT, false); }
        let mut forecast = crate::arrow_payload::Forecast::new(&b,&ms,0,true,&mut aims);
        let lost = forecast.worth(Munition::SmokeIv,launch,aim,5);
        assert!(lost < 0., "own fire prevented {lost}");
        crate::arrow_payload::test_payloads(|| {
            assert!(arrows(&b,&ms,&Shot::hold(0)).is_empty());
        });
    }

    #[test]
    fn inferno_iv_lands_once_and_does_not_clear_mines_or_deal_standard_damage() {
        crate::arrow_payload::test_payloads(|| {
            let (mut b, mut ms) = scene(WeaponType::ArrowIV);
            ms[0].ammo[0].munition = Munition::InfernoIv;
            ms[0].gunnery = 0;
            let aim = ms[1].pos;
            let order = Order { shooter:0, mount:0, bin:0, aim, posture:0, spotter:None, second:false };
            let mut state = arrow6::State::default();
            let mut rng = (1..100).map(crate::rng::Rng::new).find(|r| {let mut copy = *r; copy.roll_2d6() >= 4}).unwrap();
            let before = ms[1].armor;
            let events = state.ranged(&mut b,&mut ms,&[],&[order],&mut rng,&mut |_,_| None).unwrap();
            assert!(events.is_empty() && !state.pending());
            assert_eq!(ms[1].armor,before);
            assert_eq!(ms[1].outside_heat,10);
            assert_eq!(ms[0].weapon_heat_this_turn,10);
            assert_eq!(b.hexes.iter().filter(|h| h.inferno_iv == 3).count(),7);
        });
    }

    #[test]
    fn homing_iv_accepts_a_public_lock_only_from_our_side() {
        let (mut b, mut ms) = scene(WeaponType::ArrowIV);
        ms[0].ammo[0].munition = Munition::Homing;
        b.arrow_locks.push((1,ms[1].pos,1875));
        assert!(arrows(&b,&ms,&Shot::hold(0)).is_empty());
        b.arrow_locks[0].0 = 0;
        assert_eq!(arrows(&b,&ms,&Shot::hold(0)).len(),1);
        fire_smoke::end_turn(&mut b);
        assert!(b.arrow_locks.is_empty());
    }

    #[test]
    fn trimming_guns_keeps_a_primary_for_the_forward_cannon_shot() {
        let (b, mut ms) = scene(WeaponType::SniperCannon);
        ms[0].add_weapon(WeaponType::MediumLaser, LOC_LT, false);
        ms[0].add_weapon(WeaponType::LargeLaser, crate::mech::LOC_RA, false);
        let mut flank = ms[1];
        (flank.id, flank.pos) = (2, Coord::new(9, 18));
        ms.push(flank);
        ms[1].hexes_moved = 10;
        let mut d = Shot::hold(0);
        (d.target_idx, d.weapon_mask) = (1, 2);
        (d.secondary_target_idx, d.secondary_weapon_mask) = (Some(2), 4);
        let hex = cannons(&b, &ms, &mut d);
        assert_eq!(hex.len(), 1);
        assert!(hex[0].secondary && hex[0].hex == ms[1].pos);
        phase_history::roles(&b, &ms[0], &ms, &d, &hex).unwrap();
    }

    #[test]
    fn grid_choice_prices_every_direction_and_can_decline() {
        let (b, mut ms) = scene(WeaponType::SniperCannon);
        let mut d = Shot::hold(0);
        let rows = cannons(&b, &ms, &mut d);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].hex, ms[1].pos);
        let launch = Launch::new(&ms[0], 0, 0);
        let score = |units: &[Mech]| {
            expected(
                &b,
                units,
                0,
                launch,
                units[1].pos,
                false,
                WeaponType::SniperCannon,
                6,
            )
        };
        let clear = score(&ms);
        let mut friend = ms[1];
        friend.id = 2;
        friend.team = 0;
        friend.pos.y -= 1;
        ms.push(friend);
        assert!(score(&ms) < clear, "risk from scatter even with no ring");
        ms[2].pos = ms[1].pos;
        assert!(cannons(&b, &ms, &mut d).is_empty());
    }

    /// Two launchers, ten sinks: a cool Mek fires both, one at heat 29 neither.
    #[test]
    fn a_hot_mek_keeps_its_missiles() {
        for (heat, most, least) in [(0, 2, 1), (29, 0, 0)] {
            let (b, mut ms) = scene(WeaponType::ClanArrowIV);
            ms[0].add_weapon(WeaponType::ClanArrowIV, LOC_LT, false);
            ms[0].active_heat_sinks = 10;
            ms[0].heat = heat;
            let n = arrows(&b, &ms, &Shot::hold(0)).len();
            assert!((least..=most).contains(&n), "{heat}: {n}");
        }
    }

    /// Core pp.56, 64: a standard Arrow IV at a second target takes +1; a homing one's number is fixed.
    #[test]
    fn a_secondary_hex_costs_one() {
        let (b, mut ms) = scene(WeaponType::ClanArrowIV);
        let tn = |ms: &[Mech], second| arrow6::State::solutions(&b, ms, &[], &[Order { shooter: 0, mount: 0, bin: 0, aim: ms[1].pos, posture: 0, spotter: None, second }], true).unwrap()[0].1.tn;
        assert_eq!(tn(&ms, true), tn(&ms, false) + 1);
        ms[0].ammo[0].munition = Munition::Homing;
        assert_eq!(tn(&ms, true), tn(&ms, false));
    }

    /// Core p.64: a homing hex in the forward arc is the primary target when the guns' target lies outside it, and the guns take +1.
    #[test]
    fn a_homing_hex_ahead_costs_a_side_gun_one() {
        let (b, mut ms) = scene(WeaponType::ClanArrowIV);
        ms[0].ammo[0].munition = Munition::Homing;
        ms[0].add_weapon(WeaponType::MediumLaser, crate::mech::LOC_RA, false);
        ms[0].tagged = Some(1);
        let mut side = ms[1];
        (side.id, side.pos) = (2, Coord::new(9, 18));
        ms.push(side);
        let mut d = Shot::hold(0);
        (d.target_idx, d.weapon_mask) = (2, 2);
        for (at, second) in [(Coord::new(9, 18), false), (Coord::new(6, 14), true)] {
            ms[2].pos = at;
            let orders = arrows(&b, &ms, &d);
            assert_eq!(orders.len(), 1, "{at:?}");
            assert_eq!(orders[0].second, second, "{at:?}");
        }
        // At 12 the +1 would take the shot past 12: gun or missile, not both.
        ms[2].pos = Coord::new(9, 18);
        while guns(&b, &ms, &d, &[d], true).is_some() { ms[0].gunnery += 1; }
        assert!(guns(&b, &ms, &d, &[d], false).unwrap() > 0.0);
        assert!(arrows(&b, &ms, &d).is_empty());
    }

    /// In the movement value a homing missile counts by the TAG of its side and by how far that reaches.
    #[test]
    fn a_homing_launcher_needs_a_tag_in_reach() {
        let (_, mut ms) = scene(WeaponType::ClanArrowIV);
        let b = Board::new_flat(20, 60);
        let value = |ms: &[Mech]| pose(&b, ms, 0, &ms[0], &[]);
        let standard = value(&ms);
        ms[0].ammo[0].munition = Munition::Homing;
        assert!(standard > 0.0);
        assert_eq!(value(&ms), 0.0);
        let mut friend = ms[1];
        (friend.id, friend.team, friend.pos) = (2, 0, Coord::new(6, 14));
        friend.add_weapon(WeaponType::TAG, LOC_RT, false);
        friend.has_tag = true;
        ms.push(friend);
        let near = value(&ms);
        ms[2].pos = Coord::new(6, 30);
        let far = value(&ms);
        ms[2].pos = Coord::new(6, 58);
        assert!(near > far && far > 0.0 && value(&ms) == 0.0, "{near} {far}");
    }

    /// A unit bound to one hex spots no other; one bound to a hex we do not know spots none.
    #[test]
    fn a_bound_spotter_names_no_other_hex() {
        use crate::target6::Target;
        let (_, mut ms) = scene(WeaponType::ClanArrowIV);
        let mut b = Board::new_flat(20, 28);
        for x in 0..20 { b.get_mut(Coord::new(x, 15)).elevation = 6; }
        let mut friend = ms[1];
        (friend.id, friend.team, friend.pos) = (2, 0, Coord::new(6, 13));
        ms.push(friend);
        let free = arrows(&b, &ms, &Shot::hold(0));
        assert_eq!(free[0].spotter, Some(2));
        let with = |t| {
            let _bound = turns::arrow_spots_scoped(&[(2, t)]);
            arrows(&b, &ms, &Shot::hold(0))
        };
        assert_eq!(with(Target::Clear(free[0].aim)).len(), free.len());
        assert!(with(Target::Unknown).is_empty());
        let other = free[0].aim.neighbor(0);
        assert!(with(Target::Clear(other)).iter().all(|o| o.aim == other));
        // The side's own prefix carries them, the other side's does not.
        let _bound = turns::arrow_spots_scoped(&[(2, Target::Unknown)]);
        for (team, none) in [(0, true), (1, false)] {
            let prefix = phase_history::capture_prefix(&ms, team);
            let n = phase_history::with_prefix(&b, &prefix, || arrows(&b, &ms, &Shot::hold(0))).len();
            assert_eq!(n == 0, none);
        }
    }

    /// An enemy outside the forward arc: the torso turns for the launcher, and the twist stays with a volley of missiles alone.
    #[test]
    fn the_torso_turns_for_a_launcher() {
        let (b, mut ms) = scene(WeaponType::ClanArrowIV);
        ms[1].pos = Coord::new(15, 16);
        assert!(arrows(&b, &ms, &Shot::hold(0)).is_empty());
        let mut d = Shot::hold(0);
        join(&b, &ms, &mut d);
        assert_ne!(d.posture(), 0);
        assert_eq!(arrows(&b, &ms, &d).len(), 1);
        let d = phase_history::publish(&b, &mut ms, Shot::hold(0), &[Shot::hold(0)], crate::equipment_rules::BinPolicy::Drain);
        assert_ne!(d.posture(), 0);
        turns::clear();
    }

    /// A missile that lands next turn: worth most at a Mek that cannot leave, little at a fast one.
    #[test]
    fn a_distant_shot_counts_what_the_target_can_do() {
        let (_, mut ms) = scene(WeaponType::ClanArrowIV);
        let b = Board::new_flat(20, 40);
        ms[0].pos = Coord::new(6, 36);
        let launch = Launch::new(&ms[0], 0, 0);
        let mut worth = |walk: u8, shutdown: bool| {
            ms[1].base_walk = walk;
            ms[1].shutdown = shutdown;
            let moves: Vec<_> = ms.iter().map(|m| Mobility::of(&b, m)).collect();
            expected_later(&b, &ms, &moves, 0, launch, ms[1].pos, 8)
        };
        let (still, slow, fast) = (worth(4, true), worth(2, false), worth(8, false));
        assert!(still > 2.0 * slow && slow > 1.5 * fast, "{still} {slow} {fast}");
    }

    #[test]
    fn chooses_a_clear_empty_grid_between_occupants() {
        let (mut b, mut ms) = scene(WeaponType::LongTomCannon);
        // Three nonadjacent occupants share one empty grid, worth 30 vs 20.
        let center = Coord::new(6, 9);
        ms[1].pos = center.neighbor(0);
        for dir in [2, 4] {
            let mut other = ms[1];
            other.id = ms.len() as u8;
            other.pos = center.neighbor(dir);
            ms.push(other);
        }
        ms[0].gunnery = 0;
        let mut d = Shot::hold(0);
        let rows = cannons(&b, &ms, &mut d);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].hex, Coord::new(6, 9));
    }

    #[test]
    fn tag_inside_minimum_and_redacted_warning() {
        use arrow6::Announcement::*;
        let (mut b, mut ms) = scene(WeaponType::ClanArrowIV);
        ms[0].ammo[0].munition = Munition::Homing;
        ms[1].pos.y = 16;
        ms[0].tagged = Some(1);
        let orders = arrows(&b, &ms, &Shot::hold(0));
        assert_eq!(orders.len(), 1);
        assert!(orders[0].aim.distance(ms[0].pos) >= 7 && orders[0].aim.distance(ms[1].pos) <= 8);
        b.incoming.push(Incoming {
            shooter: 0,
            mount: 0,
            kind: Munition::Homing,
        });
        assert!(exposure(&b, &ms, 1, &ms[1]) > 0.0);
        ms[0].tagged = None;
        assert_eq!(exposure(&b, &ms, 1, &ms[1]), 0.);
        assert!(arrows(&b, &ms, &Shot::hold(0)).is_empty());
    }
}
