//! Core pp.182, 190-191, 194. This is host state, never a thread-local
//! queue. Clone it with the board for a branch, keep it across turn resets.
#[path = "flight6.rs"]
pub mod wire;

use crate::area6::{damage, Blast, Launch};
use crate::armour6::Source;
use crate::combat::{self, WeaponDeclaration};
use crate::hex::{Board, Coord};
use crate::mech::{Mech, Munition, WeaponType, LOC_LA, LOC_RA, LOC_LL, LOC_RL};
use crate::rng::Rng;
use crate::{los, narc6, tag6};

pub const fn launcher(w: WeaponType) -> bool {
    matches!(w, WeaponType::ArrowIV | WeaponType::ClanArrowIV)
}

pub fn load(m: Munition) -> bool {
    matches!(m, Munition::Standard | Munition::Homing)
        || crate::arrow_payload::enabled() && matches!(m, Munition::SmokeIv | Munition::InfernoIv)
}

/// An explicit declaration, kept separate from ordinary unit-target attacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order {
    pub shooter: usize,
    pub mount: usize,
    pub bin: usize,
    pub aim: Coord,
    pub posture: i8,
    pub spotter: Option<usize>,
    /// Its hex is a secondary target: +1 for a standard missile (Core pp.56, 64). Otherwise the guns' targets are.
    pub second: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flight {
    pub shooter: usize,
    pub team: u8,
    /// Thunder IV keeps the firing player even if its launcher leaves the roster.
    pub mine_controller: Option<i32>,
    pub mount: usize,
    pub kind: Munition,
    pub aim: Coord,
    pub launch: Launch,
    pub tn: i32,
}

impl Flight {
    pub fn distant(self) -> bool { self.launch.origin.distance(self.aim) >= 18 }

    pub fn candidates(self, units: &[Mech]) -> Vec<usize> {
        units.iter().enumerate().filter(|(i, m)| m.alive && m.team != self.team
            && m.pos.distance(self.aim) <= 8 && tag6::tagged(units, self.team, *i))
            .map(|(i, _)| i).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Announcement {
    Own(Flight),
    Launching(Flight),
    Public { shooter:usize, mount:usize, kind:Munition, aim:Option<Coord> },
    Incoming { shooter: usize, mount: usize, kind: Munition },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldEvent {
    /// Let the minefield owner roll once per controller, 5+ clears all (p.156).
    Clear(Coord),
    Heavy { team: u8, controller: i32, hex: Coord },
}

#[derive(Clone, Debug, Default)]
pub struct State {
    next: Vec<Flight>,
}

impl State {
    /// One row per missile. Only this team's rows carry the secret hex and firing solution.
    pub fn view(&self, team: u8) -> Vec<Announcement> {
        self.next.iter().map(|&f| if f.team == team { Announcement::Own(f) } else {
            Announcement::Incoming { shooter: f.shooter, mount: f.mount, kind: f.kind }
        }).collect()
    }

    /// Once per Ranged Attack Phase, including an empty turn. Invalid orders
    /// leave state, dice, ammunition and heat untouched. Stable roster indices.
    /// A single eligible target needs no choice. Ambiguous or invalid selections fail before payment.
    pub fn ranged(&mut self, board: &mut Board, ms: &mut [Mech], ordinary: &[WeaponDeclaration],
                  orders: &[Order], rng: &mut Rng, choose: &mut dyn FnMut(Flight, &[usize]) -> Option<usize>)
                  -> Result<Vec<FieldEvent>, &'static str> {
        self.phase(board, ms, ordinary, orders, rng, choose, false)
    }

    pub(crate) fn forecast(rows: &[Announcement]) -> Self {
        let next = rows.iter().filter_map(|r| match r {
            Announcement::Own(f) => Some(*f),
            Announcement::Launching(f) if !f.distant() => Some(*f),
            _ => None,
        }).collect();
        Self { next, ..Self::default() }
    }

    pub fn pending(&self) -> bool { !self.next.is_empty() }

    /// Resolve only after the last alternating declaration. The ordinary
    /// registry owns the order, private bins, accepted postures and hex shots.
    pub fn committed(&mut self, board: &mut Board, ms: &mut [Mech], orders: &[Order], rng: &mut Rng,
                     choose: &mut dyn FnMut(Flight, &[usize]) -> Option<usize>)
                     -> Result<Vec<FieldEvent>, &'static str> {
        use crate::{alternating_turns as turns, phase_history};
        if !phase_history::active(phase_history::history_off()?) { return Err("alternating fire inactive"); }
        phase_history::check_cd_state(board, ms)?;
        let ordinary = turns::declared();
        let hex = turns::hex_attacks();
        for o in orders {
            let d = ordinary.iter().find(|d| d.attacker_idx == o.shooter).ok_or("missing launch turn")?;
            if turns::club_finders().contains(&o.shooter) || turns::spot_orders().iter().any(|p| p.0 == o.shooter)
                || (d.posture() != 0 && d.posture() != o.posture)
                || hex.iter().any(|h| h.attacker == o.shooter && (h.twist != o.posture || h.w_idx == o.mount)) {
                return Err("incompatible Arrow IV commitment");
            }
        }
        self.phase(board, ms, &ordinary, orders, rng, choose, true)
    }

    fn phase(&mut self, board: &mut Board, ms: &mut [Mech], ordinary: &[WeaponDeclaration],
             orders: &[Order], rng: &mut Rng, choose: &mut dyn FnMut(Flight, &[usize]) -> Option<usize>,
             committed: bool) -> Result<Vec<FieldEvent>, &'static str> {
        let launches=Self::solutions(board,ms,ordinary,orders,committed)?;
        let mut locks = Vec::new();
        for f in self.next.iter().chain(launches.iter().filter(|(_,f)|!f.distant()).map(|(_,f)|f)) {
            if f.kind != Munition::Homing {continue;}
            let eligible=f.candidates(ms);
            if eligible.is_empty() {continue;}
            let selected=choose(*f,&eligible).or_else(||(eligible.len()==1).then_some(eligible[0]))
                .filter(|i|eligible.contains(i)).ok_or("missing or ineligible homing choice")?;
            locks.push((*f,selected));
        }
        let mut phase = Phase { launches, due: std::mem::take(&mut self.next), state: self,
            fields: Vec::new(), effects: Vec::new(), locks };
        if committed {
            combat::resolve_committed(board, ms, ordinary, rng, Some(&mut phase));
        } else {
            combat::resolve_fire(board, ms, ordinary, rng, false, Some(&mut phase), None);
        }
        // All simultaneous lines of fire have been read, including late arrivals.
        // Match TWGameManager. Fire contributes to the existing haze before a smoke strike.
        phase.effects.sort_by_key(|(kind, _)| *kind == Munition::SmokeIv);
        for (kind, center) in phase.effects {
            crate::arrow_payload::place(board, kind, center);
        }
        Ok(phase.fields)
    }

    pub fn solutions(board:&Board, ms:&[Mech], ordinary:&[WeaponDeclaration], orders:&[Order], committed:bool)
        -> Result<Vec<(Order,Flight)>, &'static str> {
        let hex=if committed {crate::alternating_turns::hex_attacks()} else {vec![]};
        let standalone=if committed {crate::alternating_turns::spot_orders()} else {vec![]};
        let finders=if committed {crate::alternating_turns::club_finders()} else {vec![]};
        if ms.iter().any(|m|m.team>1) {return Err("Arrow requires two unmixed sides for pod attribution");}
        let plan=crate::spotter_plan::plan_with_hex(board,ms,ordinary,&hex,&standalone);
        Self::solve(board, ms, ordinary, orders, &hex, &finders, &plan)
    }

    // A menu tests many individual orders beside the same declarations. The final
    // combination still goes through solutions, including shared bins and spotters.
    pub(crate) fn solve(board:&Board, ms:&[Mech], ordinary:&[WeaponDeclaration], orders:&[Order],
        hex:&[crate::fire_smoke::HexAttack], finders:&[usize], plan:&combat::SpotPlan)
        -> Result<Vec<(Order,Flight)>, &'static str> {
        let mut launches = Vec::new();
        for (k, &o) in orders.iter().enumerate() {
            let a = ms.get(o.shooter).ok_or("unknown shooter")?;
            if finders.contains(&o.shooter) || !a.alive || a.shutdown || a.pilot_unconscious || a.sensors_blind() || a.charge.is_some()
                || o.mount>=a.num_weapons as usize || o.bin>=a.num_ammo as usize
                || !a.weapon_ready(o.mount) || !launcher(a.weapons[o.mount].wtype)
                || !crate::fire6::bin_feeds(a, o.mount, o.bin)
                || !board.in_bounds(o.aim) || !board.in_bounds(a.pos) || a.pos.distance(o.aim) < 7
                || combat::is_location_submerged(board, a, a.weapons[o.mount].loc as usize) {
                return Err("illegal Arrow IV declaration");
            }
            crate::phase_history::check_posture(a, o.posture)?;
            tag6::check(a, 1 << o.mount, o.posture)?;
            let prior = || orders[..k].iter().filter(move |p| p.shooter == o.shooter);
            if prior().any(|p| p.mount == o.mount || p.posture != o.posture)
                || ordinary.iter().any(|d| d.attacker_idx == o.shooter &&
                    ((d.weapon_mask | d.secondary_weapon_mask) & (1 << o.mount) != 0
                     || (d.weapon_mask | d.secondary_weapon_mask != 0 && d.posture() != o.posture))) {
                return Err("repeated launcher or conflicting posture");
            }
            let bin = a.ammo[o.bin];
            let launch = Launch::new(a, o.mount, o.posture);
            let thunder = bin.munition == Munition::ThunderIv && board.switches.on(crate::equipment_switches::MINES);
            if !(load(bin.munition) || thunder) || !launch.covers(o.aim)
                || prior().filter(|p| p.bin == o.bin).count() >= usize::from(bin.shots) {
                return Err("invalid Arrow IV load, arc or ammunition count");
            }
            if !combat::prone_support(a,&a.weapons[o.mount]) {
                return Err("prone launcher cannot fire");
            }
            if crate::quad6::props_on_arm(a) {
                let mut mask=ordinary.iter().filter(|d| d.attacker_idx==o.shooter)
                    .fold(0u32,|m,d|m|d.weapon_mask|d.secondary_weapon_mask);
                for h in hex.iter().filter(|h|h.attacker==o.shooter) {mask|=1<<h.w_idx;}
                for p in orders.iter().filter(|p|p.shooter==o.shooter && p.mount<a.num_weapons as usize) {mask|=1<<p.mount;}
                let arms:Vec<_>=(0..a.num_weapons as usize).filter(|w|mask>>w&1!=0).collect();
                if crate::phase_history::prone_arm_losses(a,&arms)!=0 {return Err("no common supporting arm");}
            }
            if bin.munition==Munition::Homing && o.spotter.is_some() {return Err("homing needs no spotter");}
            let tn = if bin.munition == Munition::Homing { 4 } else {
                let mut tn = i32::from(a.gunnery) + 4 + a.attacker_move_mod() + a.heat_fire_mod() + crate::mek_c::fire_mod(a)
                    + 2 * i32::from(a.is_tripod() && !a.gunner())
                    + a.sensor_fire_mod() + a.arm_fire_mod(a.weapons[o.mount].limb());
                let sight = los::anonymous(board, a, o.aim, 0);
                if sight.has_los {
                    if o.spotter.is_some() {return Err("direct Arrow with spotter");}
                    tn += sight.modifier - i32::from(sight.target_woods) - i32::from(sight.partial_cover);
                } else {
                    let i = o.spotter.ok_or("no Arrow IV spotter")?;
                    let s = ms.get(i).ok_or("unknown spotter")?;
                    if finders.contains(&i) || plan.spots[i].is_some_and(|t|t!=crate::target6::Target::Clear(o.aim))
                        || i == o.shooter || s.team != a.team || s.ally && !a.ally || !s.alive || s.shutdown || s.pilot_unconscious
                        || !board.in_bounds(s.pos) || s.charge.is_some() || narc6::carries(s, narc6::HAYWIRE)
                        || orders[..k].iter().any(|p| p.spotter == Some(i) && p.aim != o.aim)
                        || s.tagged.is_some_and(|t| ms.get(t).is_none_or(|m| m.pos != o.aim)) {
                        return Err("ineligible Arrow IV spotter");
                    }
                    let sight = los::anonymous(board, s, o.aim, 0);
                    if !sight.has_los {return Err("spotter cannot see the hex");}
                    let firing = ordinary.iter().any(|d| d.attacker_idx == i &&
                        (d.weapon_mask | d.secondary_weapon_mask != 0 || d.x6().outside_attack || d.x6().launches != 0))
                        || hex.iter().any(|h|h.attacker==i) || orders.iter().any(|p| p.shooter == i);
                    tn += 1 + s.spotter_move_mod() + sight.modifier - i32::from(sight.target_woods) - i32::from(sight.partial_cover)
                        + i32::from(firing && s.tagged.is_none() && !crate::equipment_rules::console_active(s));
                }
                tn + i32::from(o.second && !a.gunner()) + i32::from((plan.spots[o.shooter].is_some() || orders.iter().any(|p|p.spotter==Some(o.shooter)))
                    && a.tagged.is_none() && !crate::equipment_rules::console_active(a))
            };
            let mine_controller = thunder.then(|| crate::mines6::controller(a));
            launches.push((o, Flight { shooter: o.shooter, team: a.team, mine_controller, mount: o.mount,
                aim: o.aim, launch, kind: bin.munition, tn }));
        }
        Ok(launches)
    }

    /// Opponents see the close aim, never the private firing solution.
    pub fn prefix(&self, team:u8, board:&Board, ms:&[Mech], orders:&[Order]) -> Result<Vec<Announcement>, &'static str> {
        let mut out=self.view(team);
        // Simultaneous fire keeps the other side's current declarations private.
        let own;
        let orders=if crate::alternating_turns::blind::on() {
            own=orders.iter().copied().filter(|o|ms.get(o.shooter).is_some_and(|a|a.team==team)).collect::<Vec<_>>();
            &own[..]
        } else { orders };
        if orders.is_empty() {return Ok(out);}
        for (_,f) in Self::solutions(board,ms,&crate::alternating_turns::declared(),orders,true)? {
            out.push(if f.team==team { Announcement::Launching(f) }
                else { Announcement::Public {shooter:f.shooter,mount:f.mount,kind:f.kind,aim:(!f.distant()).then_some(f.aim)} });
        }
        Ok(out)
    }

}

pub(crate) struct Phase<'a> {
    launches: Vec<(Order, Flight)>,
    due: Vec<Flight>,
    state: &'a mut State,
    fields: Vec<FieldEvent>,
    effects: Vec<(Munition, Coord)>,
    locks: Vec<(Flight,usize)>,
}

impl Phase<'_> {
    pub(crate) fn cannon_impact(&mut self, board: &Board, center: Coord) {
        if board.in_bounds(center) { self.fields.push(FieldEvent::Clear(center)); }
    }

    pub(crate) fn launch(&mut self, ms: &mut [Mech]) {
        for &(o, f) in &self.launches {
            crate::artillery_log::event(|| format!("ART1\tlaunch\t{}\t{}\t{:?}\t{},{}\t{}\t{}\t{}",
                o.shooter,o.mount,f.kind,o.aim.x,o.aim.y,u8::from(f.distant()),o.bin,f.tn));
            let m = &mut ms[o.shooter];
            m.ammo[o.bin].shots -= 1;
            m.weapon_heat_this_turn = m.weapon_heat_this_turn.saturating_add(10);
            crate::cooling6::note_shot(m);
            crate::quad6::turn_turret(m, o.posture);
            m.torso_twist = f.launch.twist;
            m.twisted_in_weapon_phase = f.launch.twist != 0;
            m.arms_reversed = o.posture == combat::ARMS_REVERSED;
            match m.weapons[o.mount].limb() {
                LOC_LA => m.arm_fired_this_turn[0] = true,
                LOC_RA => m.arm_fired_this_turn[1] = true,
                loc @ (LOC_LL | LOC_RL) => m.leg_fired_this_turn[usize::from(loc == LOC_RL)] = true,
                _ => {}
            }
            if f.distant() { self.state.next.push(f); } else { self.due.push(f); }
        }
    }

    /// An Arrow IV's hex is the shooter's primary target.
    pub(crate) fn leads(&self, shooter: usize) -> bool {
        self.launches.iter().any(|(o, _)| o.shooter == shooter && !o.second)
    }

    pub(crate) fn bind(&self,plan:&mut combat::SpotPlan) {
        for (o,_) in &self.launches {
            if let Some(i)=o.spotter {plan.spots[i]=Some(crate::target6::Target::Clear(o.aim));}
        }
    }

    pub(crate) fn land(&mut self, board: &Board, before: &[Mech], ms: &mut [Mech], ledger: &mut crate::bldfire6::Ledger, rng: &mut Rng, actor:Option<usize>) {
        let mut remaining=Vec::new();
        for f in self.due.drain(..) {
            if !match actor {None=>f.distant(),Some(i)=>i==usize::MAX || i==f.shooter} {
                remaining.push(f);
                continue;
            }
            let from = f.launch.origin;
            if f.kind == Munition::Homing {
                let Some(&(_,chosen)) = self.locks.iter().find(|(flight,_)|*flight==f) else {
                    crate::artillery_log::impact(f.shooter,f.mount,"homing",f.aim,None);
                    continue;
                };
                let (t, hit) = homing(board, before, f.team, chosen, rng);
                let target = &before[t];
                crate::artillery_log::impact(f.shooter,f.mount,"homing",f.aim,Some(target.pos));
                if hit {
                    let arc = los::hit_arc(target.pos, target.facing, from);
                    damage(board, ms, f.shooter, t, 20, arc, Source::Ballistic, false, rng);
                }
                Blast { center: target.pos, damage: 5, ring: 0, roof: crate::area6::on_roof(board, target) }
                    .resolve(board, before, ms, f.shooter, from, hit.then_some(t), ledger, rng);
                crate::mines6::clear(board,target.pos,rng);
                self.fields.push(FieldEvent::Clear(target.pos));
                continue;
            }
            let margin = f.tn - i32::from(rng.roll_2d6());
            let center = f.launch.impact(f.aim, margin, f.distant(), rng);
            if f.kind == Munition::ThunderIv {
                crate::artillery_log::impact(f.shooter,f.mount,"thunder",f.aim,Some(center));
                if board.in_bounds(center) {
                    // Live IV6 rows can precede the MINER rows. Old gone1 rows
                    // have only a launcher ID. Keep those estimates separate
                    // from all known players, whose IDs are nonnegative.
                    let controller = f.mine_controller
                        .or_else(|| before.get(f.shooter).map(crate::mines6::controller))
                        .unwrap_or_else(|| -1 - (f.shooter - before.len()) as i32);
                    crate::mines6::heavy(board, f.team, controller, center);
                    self.fields.push(FieldEvent::Heavy { team: f.team, controller, hex: center });
                }
                continue;
            }
            let payload = match f.kind {
                Munition::SmokeIv => "smoke-iv",
                Munition::InfernoIv => "inferno-iv",
                _ => "standard",
            };
            crate::artillery_log::impact(f.shooter,f.mount,payload,f.aim,Some(center));
            if matches!(f.kind, Munition::SmokeIv | Munition::InfernoIv) {
                if board.in_bounds(center) {
                    self.effects.push((f.kind, center));
                    if f.kind == Munition::InfernoIv {
                        for (m, at) in ms.iter_mut().zip(before) {
                            if at.alive && board.in_bounds(at.pos) && at.pos.distance(center) <= 1 && !crate::armour6::fireproof(at) {
                                m.outside_heat = m.outside_heat.saturating_add(10);
                            }
                        }
                    }
                }
                continue;
            }
            if !board.in_bounds(center) { continue; }
            crate::mines6::clear(board,center,rng);
            self.fields.push(FieldEvent::Clear(center));
            Blast { center, damage: 20, ring: 10, roof: false }.resolve(board, before, ms, f.shooter, from, None, ledger, rng);
        }
        self.due=remaining;
    }
}

/// Core p.194: 1-3 hits a uniformly chosen adjacent Nemesis carrier.
/// On 4-6 resolve the intended attack normally (p.190).
fn homing(board:&Board, ms: &[Mech], team:u8, chosen: usize, rng: &mut Rng) -> (usize, bool) {
    // Two hostile sides only. A pod on our side was attached by the enemy.
    let mut pods: Vec<_> = ms.iter().enumerate().filter(|(_, m)| m.alive && m.team==team
        && board.in_bounds(m.pos) && !crate::table6::submerged(board,m)
        && ms[chosen].pos.distance(m.pos) == 1 && narc6::carries(m, narc6::NEMESIS))
        .map(|(i, _)| i).collect();
    pods.sort_by_key(|&i|ms[i].id);
    if !pods.is_empty() && rng.d6() <= 3 {
        return (pods[rng.gen_range(pods.len())], true);
    }
    (chosen, rng.roll_2d6() >= 4)
}
