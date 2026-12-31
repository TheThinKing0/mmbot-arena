//! Declaration histories: what each side may see, validation of proposals and commitments, and phase resolution on
//! private copies.
use crate::{alternating_turns, combat, fire_smoke, equipment_rules, hex::Board, mech::Mech, rng::Rng, spotter_plan, game_rules};
use combat::WeaponDeclaration as Shot;
use crate::charge_dfa::{down, pending, targeted};

pub const INTERFACE: &str = "public-history";

/// Read after the host has set the options of the game.
pub fn active(turned_off: bool) -> bool {
    !turned_off && alternating_turns::on() && game_rules::on(game_rules::SPOTTER_CHOICE) && game_rules::on(game_rules::NAMED_BIN)
        && game_rules::on(game_rules::PLAYER_CHOICES) && game_rules::on(game_rules::CLUB_ATTACKS) && game_rules::on(game_rules::FIRE_AND_SMOKE)
}

pub fn history_off() -> Result<bool, &'static str> {
    match std::env::var("BOT_HISTORY_OFF") {
        Ok(v) if v == "1" => Ok(true),
        Ok(v) if v == "0" => Ok(false),
        Err(std::env::VarError::NotPresent) => Ok(false),
        _ => Err("BOT_HISTORY_OFF must be 0 or 1"),
    }
}

/// `plan` may hold only the caller's own forecast. Returns a shot not yet published; never call it on a recorded
/// declaration.
pub fn publish(board: &Board, mechs: &mut [Mech], proposal: Shot, plan: &[Shot],
               bins: equipment_rules::BinPolicy) -> Shot {
    assert!(active(false), "declarations must alternate");
    let i = proposal.attacker_idx;
    let team = mechs[i].team;
    assert!(plan.iter().all(|p| mechs[p.attacker_idx].team == team), "foreign forecast");
    let proposal = crate::loads::commit(mechs, proposal);
    let proposal = settled(board, mechs, proposal);
    check_volley(&mechs[i],&proposal,&[]).expect("invalid pending volley");
    let prefix = alternating_turns::declared();
    assert!(alternating_turns::fire_pool(mechs, team, &prefix).contains(&i), "invalid or repeated actor");
    let mut side: Vec<_> = prefix.iter().copied().filter(|p| mechs[p.attacker_idx].team == team).collect();
    let n = side.len();
    side.push(proposal);
    spotter_plan::assign_fixed(board, mechs, &mut side, n);
    without_impossible(board, mechs, &mut side, n);
    let mut d = side[n];
    // A hex shot of a unit that lost its last shot at a unit still needs the posture taken with TAG.
    crate::tag6::pose(&mechs[i], &mut d);
    alternating_turns::commit_extras(board, mechs, &mut d, plan);
    // A bot proposal that loses its last shot keeps no target or twist, unless a hex shot still needs the twist.
    if d.weapon_mask | d.secondary_weapon_mask == 0 {
        let twist=if alternating_turns::hex_attacks().iter().any(|h|h.attacker==i) || d.posture()!=0 && !crate::artillery_plan::arrows(board,mechs,&d).is_empty() {d.posture()} else {0};
        let kept=d.x6().without_shots();
        d = Shot::hold(i);
        *d.x6_mut() = kept;
        d.set_posture(twist);
    }
    check_volley(&mechs[i],&d,&alternating_turns::hex_attacks()).expect("invalid committed volley");
    let named = std::mem::replace(&mut d.bin, combat::NO_BIN);
    equipment_rules::declare_bins(mechs, &mut d, bins);
    crate::fire6::keep_munitions(&mechs[i], &mut d, &named);
    assert_eq!(prefix, alternating_turns::declared(), "earlier declarations changed");
    if crate::multi_fire::enabled() && !alternating_turns::hex_attacks().iter().any(|h| h.attacker == i) {
        let spots = spotter_plan::plan_with_hex(board, mechs, &side, &alternating_turns::hex_attacks(),
            &alternating_turns::spot_orders());
        crate::multi_fire::refine(board, mechs, &mut d, &spots);
    }
    alternating_turns::declare(d);
    d
}

/// Proposal `d` with everything named that its unit has to name, as `publish` completes it: the posture taken with TAG, a legal
/// split at active stealth armour, rates, levels, charging weapons and the bins of several munitions. `check_volley` accepts of
/// new equipment what this gives. Unchanged for a unit of release 0.1.3 at such units.
pub fn settled(board:&Board, ms:&[Mech], mut d:Shot) -> Shot {
    let Some(a)=ms.get(d.attacker_idx) else {return d};
    if !crate::fire6::settles(a) && d.x6_empty() && d.secondary_target_idx.is_none_or(|t|ms.get(t).is_none_or(Mech::x6_empty))
        && ms.get(d.target_idx).is_none_or(Mech::x6_empty) {
        return d;
    }
    let before=d;
    let loaded=crate::loads::switched(ms,d.attacker_idx,d.other_load);
    let ms=&loaded[..];
    let a=&ms[d.attacker_idx];
    if check_posture(a,d.posture()).is_err() {d.set_posture(0);}
    crate::tag6::pose(a,&mut d);
    crate::mek_turrets::settle(ms, &mut d);
    crate::stealth6::settle_split(ms,&mut d);
    crate::fire6::settle(board,ms,&mut d);
    crate::tag6::pose(a,&mut d); // a volley withdrawn whole has lost it
    // A spotter is named for an indirect volley only.
    if d!=before && spotter_plan::named(&d).is_some() && spotter_plan::indirect_volleys(board,ms,&d).is_empty() {
        spotter_plan::set_named(&mut d,None);
    }
    d
}

/// Of two targets, whether the second one is primary: only it is in the forward arc (Core p.64).
fn second_is_primary(a:&Mech, ms:&[Mech], d:&Shot) -> bool {
    if a.gunner() {return false;}
    let front=|t:usize| crate::mek_turrets::front(a,d,ms[t].pos);
    d.secondary_target_idx.is_some_and(|t|!front(d.target_idx)&&front(t))
}

pub(crate) fn hex_is_primary(a:&Mech, ms:&[Mech], d:&Shot, hex:&[fire_smoke::HexAttack]) -> bool {
    if a.gunner() || d.weapon_mask==0 || !hex.iter().any(|x|x.attacker==d.attacker_idx) {return false;}
    let front=|p| crate::mek_turrets::front(a,d,p);
    let second=d.secondary_target_idx.filter(|_|d.secondary_weapon_mask & !d.weapon_mask != 0);
    !front(ms[d.target_idx].pos) && !second.is_some_and(|t|front(ms[t].pos))
        && !(d.has_more() && d.groups(ms).iter().any(|g|front(ms[g.0].pos))) && hex.iter().any(|x|x.attacker==d.attacker_idx && front(x.hex))
}

/// Core p.64. The same target roles are used at import and when the
/// committed dice are rolled. A hex and its occupant are distinct targets.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Roles {
    primary_hex: Option<crate::target6::Target>,
    swapped: bool,
}
impl Roles {
    pub(crate) fn unit_secondary(self, second: bool) -> bool {
        self.primary_hex.is_some() || second != self.swapped
    }
}

pub(crate) fn roles(board:&Board, a:&Mech, ms:&[Mech], d:&Shot, hex:&[fire_smoke::HexAttack])
    -> Result<Roles,&'static str> {
    let owns = || hex.iter().filter(|h| h.attacker == d.attacker_idx);
    let first = owns().next();
    let units = d.weapon_mask != 0;
    let swapped = units && d.secondary_weapon_mask != 0 && second_is_primary(a, ms, d);
    let Some(first) = first else { return Ok(Roles { primary_hex:None, swapped }); };
    let front = |p| crate::mek_turrets::front(a,d,p);
    let one = units && front(ms[d.target_idx].pos);
    let two = d.secondary_target_idx.is_some_and(|i| d.secondary_weapon_mask != 0 && front(ms[i].pos));
    let any = owns().any(|h| front(h.hex));
    let explicit = crate::area6::armed(a);
    // Keep the original single-ignition policy for the unextended game.
    if !explicit {
        // Core p.64. With the extended hex menu the sole forward
        // target may be a hex even after two or more rear units.
        let multi_hex = board.switches.on(crate::equipment_switches::HEX_SHOTS) && crate::multi_fire::enabled();
        let leads = !units || (d.secondary_target_idx.is_none() || multi_hex) && hex_is_primary(a,ms,d,hex);
        return Ok(Roles { primary_hex: leads.then_some(first.target()), swapped });
    }
    let primary_hex = owns().find(|h| !h.secondary).map(|h| h.target());
    if primary_hex.is_none() && !units
        || owns().any(|h| h.secondary == (primary_hex == Some(h.target())))
        || (one || two || any) && !primary_hex.and_then(|t|t.hex()).map_or(one || two, front) {
        return Err("invalid hex role or target");
    }
    Ok(Roles { primary_hex, swapped })
}

/// Withdraws the shots of `side[n]`, a proposal after its side's declarations, that need more than 12. The planners do
/// not count the +1 of a unit that already spots this turn (Core p.70).
fn without_impossible(board:&Board, ms:&[Mech], side:&mut [Shot], n:usize) {
    loop {
        let plan=spotter_plan::plan_with_hex(board,ms,side,&alternating_turns::hex_attacks(),&alternating_turns::spot_orders());
        let d=side[n];
        let i=d.attacker_idx;
        let a=&ms[i];
        let swapped=second_is_primary(a,ms,&d);
        let mut lost=0;
        for w in 0..a.num_weapons as usize {
            let bit=1u32<<w;
            let secondary=d.secondary_weapon_mask&bit!=0;
            if !secondary && d.weapon_mask&bit==0 {continue;}
            let t=if secondary {d.secondary_for(w).expect("missing target")} else {d.target_idx};
            let penalized = if d.has_more() { crate::stealth6::is_secondary(ms, &d, t) } else { secondary != swapped };
            let shots=crate::ac6::shots(a,w,&d);
            let units=crate::fire6::firing(ms,i,w,d.bin[w]);
            match combat::weapon_to_hit_planned(board,&units,i,t,w,d.posture(),penalized,&plan) {
                Some((tn,_,_)) if tn<=12 && tn+crate::special6::level_mod(a,w,d.x6().level[w])>12 => {
                    // A Bombast laser below the level that the spotting unit cannot hit with.
                    let level=(1..d.x6().level[w]).rev().find(|&l|tn+crate::special6::level_mod(a,w,l)<=12).unwrap_or(1);
                    side[n].x6_mut().level[w]=level;
                }
                Some((tn,cover,ind)) if tn<=12 => if d.aim[w]!=combat::AIM_NONE
                    && !matches!(combat::aimed_shot(board,&units[i],&units[t],w,d.aim[w],shots,tn,cover,ind),combat::AimedShot::At(..)) {
                    side[n].aim[w]=combat::AIM_NONE;
                },
                _ => lost|=bit,
            }
        }
        if lost==0 {return;}
        let mut kept=spotter_plan::withdraw_weapons(side[n],lost);
        if !spotter_plan::indirect_volleys(board,ms,&kept).is_empty() {
            spotter_plan::set_named(&mut kept,spotter_plan::named(&d));
        }
        side[n]=kept;
    }
}

/// Declaration fields for a host that serializes complete commitments.
pub fn extras(actor: usize) -> (Vec<fire_smoke::HexAttack>, bool) {
    (alternating_turns::hex_attacks().into_iter().filter(|h| h.attacker == actor).collect(),
     alternating_turns::club_finders().contains(&actor))
}

pub fn resolve(board: &mut Board, mechs: &mut [Mech], declared: &[Shot], rng: &mut Rng) {
    resolve_with_targets(board, mechs, declared, rng);
}

pub fn resolve_with_targets(board: &mut Board, mechs: &mut [Mech], declared: &[Shot], rng: &mut Rng)
    -> crate::other_targets::round::Charges {
    assert!(active(false), "only alternating declarations can be resolved here");
    check_cd_state(board,mechs).expect("invalid displacement state");
    assert!(declared.iter().all(|d|mechs[d.attacker_idx].charge.is_none()),"displacement actor firing");
    combat::resolve_declared_weapon_phase(board, mechs, declared, rng)
}

/// Policy input, separate from the authority's record. Capture once before scoring and pass the same value to all
/// workers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prefix {
    flights: Vec<crate::arrow6::Announcement>,
    /// Our own units bound to a hex for an Arrow IV. The other side does not learn the hex (Core p.182).
    arrow_spots: Vec<crate::target6::SpotOrder>,
    observer: u8,
    loser: Option<u8>,
    shots: Vec<Shot>,
    hex: Vec<fire_smoke::HexAttack>,
    clubs: Vec<usize>,
    standalone: Vec<crate::target6::SpotOrder>,
    turns: [usize; 2],
    dealt: Option<alternating_turns::Dealt>,
    options: game_rules::RulesOptions,
    stages: (u16, u32, u32),
}

impl Prefix {
    pub fn flights(&self) -> &[crate::arrow6::Announcement] { &self.flights }
    pub fn with_flights(mut self, rows: Vec<crate::arrow6::Announcement>) -> Self {
        assert!(rows.iter().all(|row| match row {
            crate::arrow6::Announcement::Own(f) | crate::arrow6::Announcement::Launching(f) => f.team == self.observer,
            crate::arrow6::Announcement::Public { .. } => true,
            crate::arrow6::Announcement::Incoming { .. } => true,
        }), "foreign flight solution");
        self.flights = rows;
        self
    }
    pub fn with_arrow_spots(mut self, rows: Vec<crate::target6::SpotOrder>) -> Self {
        self.arrow_spots = rows;
        self
    }
    pub fn observer(&self) -> u8 { self.observer }
    pub fn declared(&self) -> &[Shot] { &self.shots }
    pub fn hex_attacks(&self) -> &[fire_smoke::HexAttack] { &self.hex }
    pub fn club_finders(&self) -> &[usize] { &self.clubs }
    pub fn standalone_spotters(&self) -> &[crate::target6::SpotOrder] { &self.standalone }
    pub fn turns_used(&self) -> [usize; 2] { self.turns }
    pub fn dealt(&self) -> Option<alternating_turns::Dealt> { self.dealt }
    pub fn options(&self) -> game_rules::RulesOptions { self.options }
}

/// Opponent actions carry only public shots and bindings; ammunition links and hidden holds are left out.
pub fn capture_prefix(mechs: &[Mech], observer: u8) -> Prefix {
    capture_with_spots(mechs, observer, &alternating_turns::spot_orders())
}

/// `standalone`: units with a public spot action of their own, each with its target. A zero mask alone does not
/// identify one.
pub fn capture_with_spots(mechs:&[Mech], observer:u8, standalone:&[crate::target6::SpotOrder]) -> Prefix {
    assert!(observer < 2);
    let mut hex=alternating_turns::hex_attacks();
    for h in &mut hex {
        let a = &mechs[h.attacker];
        if a.team != observer && h.x6().bin != 0 {
            let shown = crate::fire6::announced_hex(a, h);
            if h.x6().bin != shown { h.x6_mut().bin = shown; }
        }
    }
    let clubs=alternating_turns::club_finders();
    let mut turns=[0;2];
    let mut shots=Vec::new();
    for mut d in alternating_turns::declared() {
        let actor=d.attacker_idx;
        let team=mechs[actor].team;
        turns[team as usize]+=1;
        if team!=observer {
            let mask=d.weapon_mask | d.secondary_weapon_mask;
            if mask==0 {
                let twist=d.torso_twist;
                let x6=d.x6().without_shots();
                if twist==0 && x6==Default::default() && !hex.iter().any(|x|x.attacker==actor) && !clubs.contains(&actor)
                    && !standalone.iter().any(|s|s.0==actor) {
                    continue;
                }
                d=Shot::hold(actor);
                d.torso_twist=twist;
                *d.x6_mut()=x6;
            } else {
                d.bin=crate::fire6::announced(&mechs[actor],&d);
                for w in 0..crate::mech::MAX_WEAPONS {
                    if mask & (1<<w)==0 { d.aim[w]=combat::AIM_NONE; }
                }
                if !d.x6_empty() {
                    let mut x=d.x6_mut();
                    for w in 0..crate::mech::MAX_WEAPONS {
                        if mask & (1<<w)==0 { x.clear_mode(w); }
                    }
                }
                let name=spotter_plan::named(&d);
                d.single_mask &= mask;
                spotter_plan::set_named(&mut d,name);
                if d.secondary_weapon_mask==0 { d.secondary_target_idx=None; }
                if d.weapon_mask==0 {
                    d.target_idx=d.secondary_target_idx.take().expect("missing target");
                    d.weapon_mask=d.secondary_weapon_mask;
                    d.secondary_weapon_mask=0;
                }
            }
        }
        shots.push(d);
    }
    let stages=(crate::move_rules::current_mask(),crate::attack_rules::current_mask(),game_rules::mask());
    let actors: Vec<_> = shots.iter().filter_map(|d|standalone.iter().find(|s|s.0==d.attacker_idx).copied()).collect();
    assert_eq!(actors.len(),standalone.len(),"missing or duplicate standalone spotter");
    let dealt = alternating_turns::blind::schedule(mechs, observer);
    if dealt.is_some() {
        assert_eq!(turns[1-observer as usize], 0, "mixed histories in a private firing turn");
    }
    let mut arrow_spots = alternating_turns::arrow_spots();
    arrow_spots.retain(|s| mechs[s.0].team == observer);
    Prefix {flights:vec![], arrow_spots, observer, loser:None, shots, hex, clubs, standalone:actors, turns, dealt, options:game_rules::options(), stages}
}

/// Start a forecast in the Movement Phase with no attack declarations. An outstanding charge or DFA can
/// still be cancelled or become an automatic miss after the Ranged Attack Phase.
pub fn movement_prefix(board: &Board, mechs: &[Mech], observer: u8, loser: u8) -> Result<Prefix, &'static str> {
    check_boundary(mechs)?;
    if observer > 1 || loser > 1 || !active(history_off()?) {
        return Err("invalid movement context");
    }
    check_cd_state(board, mechs)?;
    let _registry = alternating_turns::scoped(&[], &[], &[], &[]);
    Ok(capture_prefix(mechs, observer).for_initiative(loser))
}

/// Installs observer-safe state for a policy call. Nested guards restore the earlier thread-local values, also on
/// failure.
pub fn with_prefix<T>(board:&Board, prefix:&Prefix, f:impl FnOnce()->T) -> T {
    let _guard = enter_prefix(board, prefix);
    f()
}

fn enter_prefix(board:&Board, prefix:&Prefix) -> impl Sized + 'static {
    let _rules=crate::move_rules::scoped(prefix.stages.0);
    let _attack_scope=crate::attack_rules::scoped(prefix.stages.1);
    let _game_scope=game_rules::scoped(prefix.stages.2,prefix.options);
    let _model=crate::los::scoped(board);
    let _heat=fire_smoke::scoped(board);
    let _registry=alternating_turns::scoped_with_arrows(&prefix.shots,&prefix.hex,&prefix.clubs,&prefix.standalone,&prefix.arrow_spots);
    // Tuple fields drop in order.
    (_registry, _heat, _model, _game_scope, _attack_scope, _rules)
}

/// Applies tentative actions in order to a copy of the roster. Enemy actions are limited by the public activation
/// count; hidden holds are never guessed.
pub fn resolve_first(board:&Board, mechs:&mut [Mech], prefix:&Prefix, proposals:&[Shot],
                     policies:[equipment_rules::BinPolicy;2], rng:&mut Rng) -> Vec<Shot> {
    // For a combined forecast that includes earlier actors. Only the phase API puts ignition on the caller's board.
    first_volley(&mut board.clone(), mechs, prefix, proposals, policies, rng, false).shots
}

/// Result of this branch only. Modelled private bins must not be published.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstVolley {
    pub shots: Vec<Shot>,
    pub hex: Vec<fire_smoke::HexAttack>,
    pub finders: Vec<usize>,
    pub ignited: Vec<crate::hex::Coord>,
}

/// Resolves the modelled turn sequence, holds included, on private copies. The order comes from public initiative and
/// counts. The caller refreshes los::set_model_board after ignition.
#[must_use]
pub fn resolve_first_phase(board:&mut Board, mechs:&mut [Mech], prefix:&Prefix, proposals:&[Shot],
                           policies:[equipment_rules::BinPolicy;2], rng:&mut Rng) -> FirstVolley {
    // A rejected input leaves no partial pickup, board update or consumed die.
    let mut b=board.clone();
    let mut ms=mechs.to_vec();
    let mut r=*rng;
    let done=first_volley(&mut b,&mut ms,prefix,proposals,policies,&mut r,true);
    *board=b;
    mechs.copy_from_slice(&ms);
    *rng=r;
    done
}

fn first_volley(board:&mut Board, mechs:&mut [Mech], prefix:&Prefix, proposals:&[Shot],
                policies:[equipment_rules::BinPolicy;2], rng:&mut Rng, strict:bool) -> FirstVolley {
        let _guard = enter_prefix(board, prefix);
        let mut remaining=[0usize;2];
        for m in mechs.iter().filter(|m|alternating_turns::fire_turn_taker(m)) {
            remaining[m.team as usize]+=1;
        }
        for t in 0..2 {
            assert!(!strict || prefix.turns[t] <= remaining[t], "stale first-volley turn counts");
            remaining[t]=remaining[t].saturating_sub(prefix.turns[t]);
        }
        let mut known=prefix.shots.clone();
        for d in &mut known {
            let t=mechs[d.attacker_idx].team;
            if t!=prefix.observer {
                let named=d.bin;
                equipment_rules::declare_bins(mechs,d,policies[t as usize]);
                crate::fire6::keep_munitions(&mechs[d.attacker_idx],d,&named);
            }
        }
        let _assigned=alternating_turns::scoped_with_arrows(&known,&prefix.hex,&prefix.clubs,&prefix.standalone,&prefix.arrow_spots);
        let mut pending=Vec::new();
        for &d in proposals {
            let i=d.attacker_idx;
            let t=mechs[i].team as usize;
            if remaining[t]==0 || !alternating_turns::fire_turn_taker(&mechs[i]) ||
               known.iter().chain(&pending).any(|p|p.attacker_idx==i) { continue; }
            remaining[t]-=1;
            pending.push(d);
        }
        if strict {
            check_pending_order(mechs,prefix,&pending);
            assert_eq!(pending.len(), proposals.len(), "invalid or duplicate first-volley proposal");
            assert_eq!(remaining, [0,0], "incomplete first volley: supply explicit holds");
        }
        for (k,&d) in pending.iter().enumerate() {
            let t=mechs[d.attacker_idx].team;
            let forecast:Vec<_>=pending[k..].iter().copied()
                .filter(|p|mechs[p.attacker_idx].team==t).collect();
            check_proposal(mechs,&d).expect("unsupported first-volley proposal");
            publish(board,mechs,d,&forecast,policies[t as usize]);
        }
        let final_shots=alternating_turns::declared();
        let hex = alternating_turns::hex_attacks();
        let finders = alternating_turns::club_finders();
        assert!(final_shots.starts_with(&known) && hex.starts_with(&prefix.hex)
                && finders.starts_with(&prefix.clubs), "first volley changed a commitment");
        if prefix.flights.is_empty() {
            resolve(board,mechs,&final_shots,rng);
        } else {
            // The authority alone has the opposing grid. Forecast only own
            // known arrivals, cloned anew for each branch of this volley.
            let mut state = crate::arrow6::State::forecast(&prefix.flights);
            let targets=mechs.to_vec();
            state.committed(board,mechs,&[],rng,&mut |_,eligible| crate::artillery_plan::home(&targets,eligible)).expect("invalid flight forecast");
        }
        let ignited = fire_smoke::end_ranged_phase(board);
        FirstVolley { shots:final_shots, hex, finders, ignited }
}

/// Import a history seen on the wire. Public counts come from the client's turn list; own orders include holds.
pub fn capture_wire(mechs:&[Mech], observer:u8, standalone:&[crate::target6::SpotOrder],
                    used:[usize;2]) -> Result<Prefix,&'static str> {
    if observer>1 { return Err("observer out of range"); }
    let shots=alternating_turns::declared();
    let mut indices=std::collections::BTreeSet::new();
    for d in &shots {
        let i=d.attacker_idx;
        if i>=mechs.len() || mechs[i].team>1 || !indices.insert(i) || !alternating_turns::fire_turn_taker(&mechs[i]) {
            return Err("invalid or duplicate declaration actor");
        }
    }
    for (n,&(i,_)) in standalone.iter().enumerate() {
        if standalone[..n].iter().any(|s|s.0==i) || !shots.iter().any(|d|d.attacker_idx==i) {
            return Err("standalone spotter without a declaration of its own");
        }
    }
    let mut p=capture_with_spots(mechs,observer,standalone);
    let own=observer as usize;
    if p.turns[own]!=used[own] {return Err("missing own history");}
    for t in 0..2 {
        let eligible=mechs.iter().filter(|m|m.team as usize==t && alternating_turns::fire_turn_taker(m)).count();
        if used[t]<p.turns[t] || used[t]>eligible {return Err("inconsistent activation count");}
    }
    p.turns=used;
    Ok(p)
}

// Freshness data for the current client state; none of it belongs in Prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PublicPhase {
    pub session: u64,
    pub round: u32,
    pub observer: u8,
    pub loser: u8,
    pub used: [usize; 2],
    /// The host's own turn order, if it is not that of two sides with one player each.
    pub dealt: Option<alternating_turns::Dealt>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finder {
    Tree(usize),
    /// A severed limb.
    Limb(usize),
    /// A girder from rubble.
    Girder(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct PublicHistory<'a> {
    pub phase: PublicPhase,
    pub actor_ids: &'a [u32],
    pub shots: &'a [Shot],
    pub hex: &'a [fire_smoke::HexAttack],
    pub finders: &'a [Finder],
    /// Units that spot by an order of their own, with or without shots, each with its target.
    pub standalone: &'a [crate::target6::SpotOrder],
}

/// Equality witness for validation. Sample it from the current client, never from the incoming request.
#[derive(Clone, PartialEq, Eq)]
pub struct PublicBinding {
    orders:Vec<PublicCd>,
    phase: PublicPhase,
    ids: Vec<u32>,
    roster: Vec<String>,
    mines: Vec<crate::mines6::Field>,
    board: (i16, i16, crate::hex::Hexes, crate::equipment_switches::EquipmentSwitches),
    /// The structures of the board; `None` where it has none.
    structures: Option<crate::x6::BoardX6>,
    lines: Vec<(u8,crate::hex::Coord,u8)>,
    rules: game_rules::RulesOptions,
    masks: (u16,u32,u32),
    shots: Vec<Shot>,
    hex: Vec<fire_smoke::HexAttack>,
    finders: Vec<Finder>,
    standalone: Vec<crate::target6::SpotOrder>,
}

fn public_roster(m: &Mech) -> String {
    // Keep the original key for records without weather.
    let mut key = format!("{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
        (m.id, m.team, m.template_id, m.name_buf, m.name_len, m.tonnage, m.bv, m.is_clan),
        (m.pos,m.facing,m.prone,m.shutdown,m.alive,m.move_mode,m.hexes_moved,m.movement_heat,m.heat),
        (m.gunnery,m.piloting,m.pilot_hits,m.pilot_unconscious,m.cockpit,m.engine_hits,m.gyro_hits,m.sensor_hits),
        (m.armor,m.internal,(m.melee_weapon,m.claw),m.arm_has_hand,m.arm_has_lower,m.arm_shoulder_hit,m.arm_upper_hit,m.hull_breaches),
        (&m.weapons[..m.num_weapons as usize],m.crit_counts,m.crits),
        (((m.base_walk,m.base_jump,m.active_heat_sinks,m.active_jump_jets,m.charge.filter(|_|live_cd(m)).map(|o|(o.target_idx,o.target_pos,o.from,o.dfa,o.mp_spent)),m.limbs_left,
         &m.ammo[..m.num_ammo as usize],(m.crew2.hits,m.crew2.unconscious,m.crew2.ko_this_round),m.leg_breached,m.torso_twist,m.arms_reversed),
         (m.crit_hit,m.outside_heat,m.leg_hip_hit,m.leg_upper_lower_hits,m.leg_foot_hit,m.walk_on,m.twisted_in_weapon_phase),
         (m.max_armor,m.max_internal,m.leg_heat_sinks,m.boosters,
          m.used_minimum_movement,m.life_support_hit,m.pilot_ko_this_round,m.mwin),
         (m.ams,m.ams_ammo,m.ams_shots_this_turn,m.has_tsm,m.has_ecm,m.has_bap,
          m.has_stealth_armor,m.stealth_active,m.has_targeting_computer,m.narc_attached,m.has_tag),
         (m.engine_type,m.double_heat_sinks,m.has_case,m.has_case_ii,m.vr_pod,m.console_seat,
          m.leg_fired_this_turn,m.arm_fired_this_turn,m.weapon_heat_this_turn,m.damage_taken_this_phase))),
        m.x6());
    if m.weather != Default::default() {
        key.push_str(&format!("|{:?}", m.weather));
    }
    key
}

fn names_munitions_only(ms:&[Mech], d:&Shot) -> bool {
    ms.get(d.attacker_idx).is_some_and(|m| {
        let public=crate::fire6::announced(m,d);
        d.bin.iter().zip(&public).all(|(&bin,&shown)|bin==combat::BIN_AUTO || bin==shown)
    })
}

pub fn bind_public(board:&Board, mechs:&[Mech], h:PublicHistory<'_>) -> Result<PublicBinding,&'static str> {
    let n=mechs.len();
    check_boundary(mechs)?;
    if n==0 || n>crate::mech::MOST_UNITS || h.actor_ids.len()!=n || h.phase.observer>1 || h.phase.loser>1
        || h.phase.round==0 || h.shots.len()>n || h.finders.len()>n || h.standalone.len()>n
        || h.hex.len()>n*crate::mech::MAX_WEAPONS || h.phase.used.iter().any(|&x|x>n)
        || board.width<=0 || board.height<=0 || board.hexes.len()!=board.width as usize*board.height as usize {
        return Err("invalid public frame dimensions or phase");
    }
    for (i,m) in mechs.iter().enumerate() {
        if m.team>1 || m.facing>=6 || (m.alive && !board.in_bounds(m.pos))
            || h.actor_ids[..i].contains(&h.actor_ids[i]) || mechs[..i].iter().any(|u|u.id==m.id)
            || m.num_weapons as usize>m.weapons.len() || m.num_ammo as usize>m.ammo.len()
            || m.crit_counts.iter().zip(&m.crits).any(|(&count,row)|count as usize>row.len())
            || m.weapons[..m.num_weapons as usize].iter().any(|w|w.loc as usize>=m.internal.len())
            || m.ammo[..m.num_ammo as usize].iter().any(|a|a.loc as usize>=m.internal.len()) {
            return Err("invalid public roster or actor mapping");
        }
    }
    // The public hex row never contains the owner's physical bin.
    if !crate::target6::representable(h.hex) { return Err("conflicting public spotters"); }
    // A bin may stand for the munition of the shot, which is announced (Core p.56), and for nothing else.
    if h.shots.iter().any(|s|s.bin!=combat::NO_BIN && !names_munitions_only(mechs,s)) {return Err("private bin in public declaration");}
    for h in h.hex {
        let m = mechs.get(h.attacker).ok_or("unknown hex shooter")?;
        if h.w_idx >= m.num_weapons as usize { return Err("invalid hex mount"); }
        if h.x6().bin != 0 && h.x6().bin != crate::fire6::announced_hex(m, h) {
            return Err("private bin in public hex declaration");
        }
    }
    check_cd_state(board,mechs)?;
    Ok(PublicBinding {
        orders:ordered_cd(mechs),
        phase:h.phase, ids:h.actor_ids.to_vec(), roster:mechs.iter().map(public_roster).collect(),
        mines:board.mines.visible(h.phase.observer),
        lines:board.hex_lines.clone(),
        board:(board.width,board.height,board.hexes.clone(),board.switches), structures:board.structures_of().cloned(), rules:game_rules::options(),
        masks:(crate::move_rules::current_mask(),crate::attack_rules::current_mask(),game_rules::mask()),
        shots:h.shots.to_vec(), hex:h.hex.to_vec(), finders:h.finders.to_vec(), standalone:h.standalone.to_vec(),
    })
}

fn validate_order(ms:&[Mech], h:PublicHistory<'_>) -> Result<(),&'static str> {
    let p=h.phase;
    if alternating_turns::blind::on() && (p.dealt != alternating_turns::blind::schedule(ms,p.observer)
        || p.used[1-p.observer as usize] != 0) { return Err("foreign blind declaration"); }
    let turns=alternating_turns::fire_turns_as(p.dealt,ms,p.loser);
    if p.dealt.is_some() && (0..2).any(|t|turns.iter().filter(|&&k|k==t).count()
        !=ms.iter().filter(|m|m.team==t && alternating_turns::fire_turn_taker(m)).count()) {
        return Err("dealt turns differ from the units");
    }
    let elapsed=turns.get(..p.used[0]+p.used[1]).ok_or("too many public turns")?;
    if elapsed.iter().filter(|&&t|t==0).count()!=p.used[0] {return Err("wrong public turn counts");}
    let mut at=0;
    for &team in elapsed {
        if let Some(d)=h.shots.get(at) {
            let actor=ms.get(d.attacker_idx).ok_or("unknown actor")?;
            if team==actor.team {
                if !alternating_turns::fire_turn_taker(actor) || h.shots[..at].iter().any(|x|x.attacker_idx==d.attacker_idx) {
                    return Err("ineligible or repeated actor");
                }
                at+=1;
                continue;
            }
        }
        if team==p.observer {return Err("missing own declaration");}
    }
    if at!=h.shots.len() {return Err("declaration outside observed turn order");}
    Ok(())
}

fn validate_public_shot(board:&Board, ms:&[Mech], prior:&[Shot], hex:&[fire_smoke::HexAttack], orders:&[crate::target6::SpotOrder])
    -> Result<(),&'static str> {
    let d=prior.last().ok_or("missing declaration")?;
    let i=d.attacker_idx;
    let a=&ms[i];
    let mask=d.weapon_mask|d.secondary_weapon_mask;
    let twist=d.posture();
    if check_posture(a,twist).is_err() || mask >> a.num_weapons !=0 || d.weapon_mask&d.secondary_weapon_mask!=0
        || (d.single_mask & !(mask | if crate::mek_b_records::wide() { 0 } else { 63 << 24 })) != 0 {
        return Err("invalid public firing fields");
    }
    let enemy=|t:usize| ms.get(t).is_some_and(|u|u.alive && u.team!=a.team);
    if !d.valid_groups(ms.len()) || d.has_more() && d.groups(ms).iter().any(|g| !enemy(g.0) || (g.2 && crate::stealth6::no_secondary(&ms[g.0]))) {
        return Err("invalid extra target");
    }
    if (mask==0 && d.target_idx!=i) || (mask!=0 && (d.weapon_mask==0 || !enemy(d.target_idx)))
        || d.secondary_target_idx.is_some()!=(d.secondary_weapon_mask!=0)
        || d.secondary_target_idx.is_some_and(|t|t==d.target_idx || !enemy(t)) {
        return Err("inconsistent targets");
    }
    let mut mounts=mask;
    let own_hex:Vec<_>=hex.iter().filter(|x|x.attacker==i).collect();
    if !crate::target6::representable(hex) { return Err("conflicting spotters for one shooter and target"); }
    let roles=roles(board,a,ms,d,hex)?;
    let legacy = !crate::area6::armed(a);
    for x in &own_hex {
        if legacy && !board.switches.on(crate::equipment_switches::HEX_SHOTS)
            && !own_hex.iter().any(|h| h.x6().saturation) && !board.has_bld() && (d.secondary_target_idx.is_some() || x.target() != own_hex[0].target() ||
                      x.secondary == (roles.primary_hex == Some(x.target()))) {
            return Err("invalid hex role or target");
        }
        if x.w_idx>=a.num_weapons as usize || mounts&(1<<x.w_idx)!=0 ||
            x.twist!=twist || !a.weapon_ready(x.w_idx)
            // Inferno missiles may be fired at a hex to light it, whatever the switch (Core pp.123, 192).
            || !(if x.x6().kind==crate::bldfire6::AT_GROUND {crate::heat6::hex_weapon(board.switches, a.weapons[x.w_idx].wtype) || x.x6().saturation || crate::munition6::burns_hex(a, x) || crate::mines6::order(a,x)}
                else {crate::bldfire6::may_attack(a.weapons[x.w_idx].wtype)})
            || !board.in_bounds(x.hex) {
            return Err("invalid repeated or unsupported hex commitment");
        }
        let structure = x.x6().kind!=crate::bldfire6::AT_GROUND;
        if x.x6().saturation && (structure || x.x6().ignite || x.x6().spotter!=0 || !crate::area6::apollo(a,x.w_idx)) {
            return Err("invalid Apollo saturation order");
        }
        if (x.binding().is_none() || structure) && x.x6().spot_line!=0 || structure && (x.x6().line!=0 || x.x6().ignite) {
            return Err("spotter line without spotter");
        }
        if legacy {
            // Core p.64: of several hexes the first leads, one in the forward arc if there is any.
            let first = own_hex[0].hex;
            let led = mask != 0 && !hex_is_primary(a,ms,d,hex);
            if !led && crate::mek_turrets::front(a,d,x.hex) && !crate::mek_turrets::front(a,d,first) {
                return Err("primary hex outside the forward arc");
            }
            if x.secondary != (led || x.hex != first) {return Err("invalid hex role or target");}
        } else if !structure {
            for (viewer,line) in std::iter::once((a,x.x6().line)).chain(x.binding()
                .and_then(|k|ms.get(k.spotter)).map(|m|(m,x.x6().spot_line))) {
                if line!=board.hex_side(viewer,x.hex) || (line!=0)!=crate::target6::split(board,viewer.pos,x.hex) {
                    return Err("missing or changed anonymous sight line");
                }
            }
        }
        if x.x6().spotter!=0 && x.x6().kind!=crate::bldfire6::AT_GROUND {
            let s=usize::from(x.x6().spotter)-1;
            if crate::bldfire6::spotter_mod(board,ms,i,s,x.hex).is_none()
                || hex.iter().any(|y|y.x6().spotter==x.x6().spotter && y.hex!=x.hex) {
                return Err("invalid spotter of a structure");
            }
        }
        mounts |= 1<<x.w_idx;
    }
    if !crate::target6::valid_sequence(d,mounts) { return Err("invalid public mount order"); }
    // Core cannon packets are grouped before reservation on the server.
    // Legacy equipment history still permits an oversubscribed burst.
    match check_volley(a,d,hex) {
        Err(e) if e!=OVERCOMMITTED || !legacy => return Err(e),
        _ => {}
    }
    if !legacy && !crate::target6::grouped(d,hex) {return Err("noncontiguous accepted targets");}
    let indirect=spotter_plan::indirect_volleys(board,ms,d);
    let plan=spotter_plan::plan_with_hex(board,ms,prior,hex,orders);
    // Earlier spotting affects admission. Later naming affects only execution; the committed attack, heat and arm use
    // stay.
    for h in &own_hex {
        if h.x6().spotter!=0 && plan.spots.get(usize::from(h.x6().spotter)-1).copied().flatten()!=Some(h.target()) {
            return Err("the spotter of a hex spots another target");
        }
        // Core p.72: an announced shot above twelve misses. Check geometry
        // and binding without the planner's cutoff, just as for unit shots.
        crate::attack_rules::uncapped(|| fire_smoke::planned_in(board,ms,a,h,Some(&plan)))
            .ok_or("illegal hex attack or missing spotter")?;
    }
    if d.x6().outside_target != 0 {
        let t = usize::from(d.x6().outside_target) - 1;
        if spotter_plan::named(d).is_some() || !d.groups(ms).iter().any(|g| g.0 == t)
            || indirect.iter().any(|&(other, _)| other != t) {
            return Err("invalid outside spotter binding");
        }
    } else if let Some(s)=spotter_plan::named(d) {
        if s>=ms.len() || indirect.len()!=1 || plan.spots[s]!=Some(crate::target6::Target::Unit(indirect[0].0))
            || plan.indirect_mod(i,indirect[0].0).is_none() {
            return Err("invalid or conflicting named spotter");
        }
    } else if indirect.iter().any(|&(_, mask)| crate::mek_mortars::required(a, mask) != 0) {return Err("missing spotter");}
    for w in 0..crate::mech::MAX_WEAPONS {
        let bit=1u32<<w;
        if mask&bit==0 {
            if d.aim[w]!=combat::AIM_NONE {return Err("aim on unused mount");}
            continue;
        }
        let single=d.single_mask&bit!=0;
        if !a.weapon_ready(w) || (single && !combat::is_rapid_fire(&a.weapons[w].wtype.spec())) {
            return Err("unavailable weapon or invalid rate");
        }
        let secondary=d.secondary_weapon_mask&bit!=0;
        let t=if secondary {d.secondary_for(w).ok_or("missing target")?} else {d.target_idx};
        let is_secondary = if d.has_more() { roles.primary_hex.is_some() || crate::stealth6::is_secondary(ms,d,t) } else { roles.unit_secondary(secondary) };
        // A shot that needs more than 12 may be declared. It misses (Core p.72).
        // Validate the announced munition, as resolve_fire does (Core pp.70,191-193).
        let view=crate::fire6::firing(ms,i,w,d.bin[w]);
        let (tn,cover,ind)=crate::attack_rules::uncapped(||
                combat::weapon_to_hit_planned(board,&view,i,t,w,twist,is_secondary,&plan))
            .ok_or("illegal target at declaration")?;
        let tn=tn+crate::special6::level_mod(a,w,d.x6().level[w])
            +4*i32::from(d.x6().saturation>>w&1!=0 && ms[t].is_immobile());
        if d.aim[w]!=combat::AIM_NONE && (d.aim[w]>=8 || combat::declared_aim(board,&view[i],&ms[t],w,d.aim[w],
                crate::ac6::shots(a,w,d),tn,cover,ind)==combat::AimedShot::None) {
            return Err("invalid aim at declaration");
        }
    }
    Ok(())
}

pub fn import_public(board:&Board, mechs:&mut [Mech], expected:&PublicBinding, h:PublicHistory<'_>)
    -> Result<Imported,&'static str> {
    if !active(history_off()?) {return Err("committed fire is inactive");}
    if &bind_public(board,mechs,h)?!=expected {return Err("public history is stale or belongs to another view");}
    validate_order(mechs,h)?;
    let _arrows = alternating_turns::arrow_spots_scoped(&[]);
    let _model=crate::los::scoped(board);
    let _heat=fire_smoke::scoped(board);
    let mut scratch=mechs.to_vec();
    let mut end=0;
    let mut ns=0;
    let mut clubs=vec![];
    for (ordinal,d) in h.shots.iter().enumerate() {
        let i=d.attacker_idx;
        let begin=end;
        while h.hex.get(end).is_some_and(|x|x.attacker==i) {end+=1;}
        let order=h.standalone.get(ns).copied().filter(|s|s.0==i);
        let spot=order.is_some();
        if let Some((_,target))=order {
            if !target.valid(board,mechs) {return Err("unknown spot target");}
            // One target per turn (Core p.62), also for a unit that an earlier volley named.
            let plan=spotter_plan::plan_with_hex(board,&scratch,&h.shots[..ordinal],&h.hex[..begin],&h.standalone[..ns]);
            if plan.spots[i].is_some_and(|t|t!=target) {return Err("spotter already has another target");}
            ns+=1;
        }
        let found=h.finders.get(clubs.len()).filter(|&&f|matches!(f,Finder::Tree(k)|Finder::Limb(k)|Finder::Girder(k) if k==i));
        if spot || found.is_some() {
            // The torso may be turned from firing TAG in the phase before.
            let idle=Shot{torso_twist:d.torso_twist, ..Shot::hold(i)};
            if found.is_some() && (spot || begin!=end || *d!=idle) {return Err("conflicting extras");}
        } else if scratch[i].team!=h.phase.observer && begin==end && d.weapon_mask==0
            && d.secondary_weapon_mask==0 && d.posture()==0 {
            if d.x6().without_shots()==Default::default() {return Err("invisible opposing hold");}
        }
        if let Some(&source)=found {
            use crate::mech::MeleeWeapon::{Club, None as Unarmed, TreeClub};
            // MegaMek takes a limb before a girder, and a girder before a tree. It also let a 'Mech that lost an arm take one, against Core p.79; no
            // swing is possible with it.
            let limb=equipment_rules::limb_in_hex(&scratch,scratch[i].pos);
            // A unit on a roof or a deck reaches neither a tree nor a girder on the ground.
            let ground=(!crate::bldhit6::aloft(board,&scratch[i])).then(||equipment_rules::terrain_club(board,scratch[i].pos)).flatten();
            scratch[i].melee_weapon[crate::mech::HELD]=match (source,limb) {
                _ if scratch[i].melee_weapon[crate::mech::HELD]!=Unarmed => return Err("the unit already has a club"),
                (Finder::Limb(_),Some((unit,k))) => {
                    scratch[unit].limbs_left[k]=None;
                    Club
                }
                (Finder::Tree(_),None) if ground==Some(TreeClub) => TreeClub,
                (Finder::Girder(_),None) if ground==Some(Club) => Club,
                _ => return Err("no such club in the hex"),
            };
            clubs.push(i);
        }
        validate_public_shot(board,&scratch,&h.shots[..=ordinal],&h.hex[..end],&h.standalone[..ns])?;
    }
    if h.hex.iter().any(|x| x.x6().spotter != 0 && clubs.contains(&(usize::from(x.x6().spotter)-1))) {
        return Err("a unit cannot spot a hex and pick up a club");
    }
    if end!=h.hex.len() || ns!=h.standalone.len() || clubs.len()!=h.finders.len() {
        return Err("unknown, duplicate or out-of-order extra");
    }
    if h.shots.iter().any(|d|spotter_plan::named(d).is_some_and(|s|clubs.contains(&s))) {
        return Err("a unit cannot both spot and pick up a club");
    }
    let _guard=alternating_turns::scoped(h.shots,h.hex,&clubs,h.standalone);
    let result=capture_wire(&scratch,h.phase.observer,h.standalone,h.phase.used)?;
    let roster=expected.ids.iter().zip(&scratch)
        .map(|(&id,m)|(id,m.team,public_roster(m))).collect();
    mechs.copy_from_slice(&scratch);
    let mut prefix=result.for_initiative(h.phase.loser);
    prefix.dealt=h.phase.dealt;
    Ok(Imported{prefix,roster,orders:expected.orders.clone()})
}

/// Restore the observer's own recorded orders. No bin is accepted from the wire.
pub fn restore_own_bins(import:&Imported, ms:&[Mech], own:&[Shot]) -> Result<Prefix,&'static str> {
    restore_own_bins_with_hex(import, ms, own, &[])
}

/// Restore private hex links only after binding the public load. The linked bin must supply that exact load.
pub fn restore_own_bins_with_hex(import: &Imported, ms: &[Mech], own: &[Shot], links: &[(usize, usize, u8)])
    -> Result<Prefix, &'static str> {
    check_boundary(ms)?;
    if import.roster.len()!=ms.len() || ms.iter().zip(&import.roster).any(|(m,(_,team,state))|
        m.team!=*team || m.num_weapons as usize>m.weapons.len() || m.num_ammo as usize>m.ammo.len()
        || public_roster(m)!=*state) { return Err("post-import roster changed"); }
    let prefix=&import.prefix;
    let _moves=crate::move_rules::scoped(prefix.stages.0);
    let _attacks=crate::attack_rules::scoped(prefix.stages.1);
    let _game=game_rules::scoped(prefix.stages.2,prefix.options);
    validate_links(ms)?;
    if ordered_cd(ms)!=import.orders || ms.iter().any(|m|m.charge.is_some_and(|o|o.mp_spent==0)){
        return Err("stale displacement order");
    }
    let mut result=prefix.clone();
    let mut at=0;
    for d in &mut result.shots {
        let m=ms.get(d.attacker_idx).ok_or("a unit is missing from the roster")?;
        if m.team!=prefix.observer {continue;}
        let exact=own.get(at).ok_or("missing own commitment")?;
        at+=1;
        let mut visible=*exact;
        visible.bin=if d.bin==combat::NO_BIN {combat::NO_BIN} else {crate::fire6::announced(m,exact)};
        if visible!=*d {return Err("own commitment mismatch");}
        d.bin=exact.bin;
        for (w,&bin) in exact.bin.iter().enumerate() {
            let fired=(d.weapon_mask|d.secondary_weapon_mask)&(1<<w)!=0;
            if fired && crate::area6::ambiguous(m,w) {
                // TWGameManager.visibleArrows removes the preferred cannon bin
                // even for teammates. Keep the already verified public load.
                if m.ally && crate::stability() && bin == combat::BIN_AUTO {
                    d.bin[w] = visible.bin[w];
                    continue;
                }
                if bin >= m.num_ammo || !crate::fire6::bin_feeds(m,w,usize::from(bin)) {return Err("missing or invalid own cannon bin");}
                continue;
            }
            let options=if fired {equipment_rules::bin_options(m,w)} else {vec![]};
            // Core pp.56,72. The chooser groups equivalent bins. A real commitment
            // may link any of them, even if the menu would have named another slot.
            if fired && bin < m.num_ammo && crate::fire6::special(m)
                && crate::fire6::bin_feeds(m, w, bin.into()) && equipment_rules::bin_option_of(m, w, bin.into()).is_some() {
                continue;
            }
            if options==[bin] {
                // The only bin, named without need: Princess Fixed always names one.
                d.bin[w]=combat::BIN_AUTO;
            } else if (options.len()>=2 && !options.contains(&bin)) ||
                (options.len()<2 && bin!=combat::BIN_AUTO) {return Err("invalid own bin");}
        }
    }
    if at!=own.len() {return Err("extra or opposing private order");}
    for (k, &(i, w, bin)) in links.iter().enumerate() {
        let m = ms.get(i).ok_or("unknown private hex shooter")?;
        let h = result.hex.iter_mut().find(|h| h.attacker == i && h.w_idx == w).ok_or("no matching hex shot")?;
        if m.team != prefix.observer || links[..k].iter().any(|&(a, gun, _)| (a, gun) == (i, w))
            || !crate::fire6::bin_feeds(m, w, bin.into())
            || crate::fire6::munition(m, w, bin) != crate::fire6::munition(m, w, h.x6().bin.checked_sub(1).unwrap_or(combat::BIN_AUTO)) {
            return Err("invalid private hex link");
        }
        h.x6_mut().bin = bin + 1;
    }
    for h in &result.hex {
        let m = &ms[h.attacker];
        if m.team == prefix.observer && crate::area6::ambiguous(m,h.w_idx)
            && !(m.ally && crate::stability()) && !links.iter().any(|&(i,w,_)| i == h.attacker && w == h.w_idx) {
            return Err("missing own cannon bin");
        }
    }
    Ok(result)
}

// For validation only: it cannot be built from a policy's Prefix. Do not implement Debug, Serialize or public fields.
pub struct Imported {
    orders:Vec<PublicCd>,
    prefix: Prefix,
    // State after club pickups, by local roster index. Recheck PublicBinding against a new client sample before
    // submitting.
    roster: Vec<(u32, u8, String)>,
}

impl std::ops::Deref for Imported {
    type Target=Prefix;
    fn deref(&self)->&Prefix { &self.prefix }
}

impl Imported {
    pub fn into_prefix(self) -> Prefix { self.prefix }
}

impl Prefix {
    /// Attach the publicly known initiative loser, once.
    pub fn for_initiative(mut self, loser:u8)->Self {
        assert!(loser<2 && self.loser.is_none_or(|v|v==loser), "conflicting public initiative");
        self.loser=Some(loser);
        self
    }
    pub fn initiative_loser(&self) -> Option<u8> { self.loser }
}

/// Call before scoring open proposals, with the real public roster.
pub fn check_proposal(ms:&[Mech], d:&Shot) -> Result<(),&'static str> {
    let actor=ms.get(d.attacker_idx).ok_or("unknown proposal actor")?;
    if actor.charge.is_some() {return Err("displacement actor cannot propose fire");}
    check_posture(actor,d.posture())?;
    if !d.valid_groups(ms.len()) || d.attacker_idx>=ms.len() || d.target_idx>=ms.len()
        || d.secondary_target_idx.is_some_and(|t|t>=ms.len()) {
        return Err("invalid proposal index");
    }
    Ok(())
}

fn remaining_order(ms:&[Mech], p:&Prefix, loser:u8) -> Option<Vec<u8>> {
    let turns=alternating_turns::fire_turns_as(p.dealt,ms,loser);
    let n=p.turns.iter().sum::<usize>();
    let prior=turns.get(..n)?;
    if prior.iter().filter(|&&t|t==0).count()!=p.turns[0] {return None;}
    let mut at=0;
    for &t in prior {
        if let Some(d)=p.shots.get(at) {
            if ms.get(d.attacker_idx)?.team==t {at+=1;continue;}
        }
        if t==p.observer {return None;}
    }
    (at==p.shots.len()).then(||turns[n..].to_vec())
}

fn check_pending_order(ms:&[Mech], p:&Prefix, pending:&[Shot]) {
    let mut expected=None;
    for loser in [0,1] {
        if p.loser.is_some_and(|v|v!=loser) {continue;}
        if let Some(turns)=remaining_order(ms,p,loser) {
            if let Some(other)=&expected {
                assert_eq!(other,&turns,"bind initiative before resolving ambiguous order");
            }
            expected=Some(turns);
        }
    }
    let turns=expected.expect("not a possible public turn sequence");
    assert_eq!(turns.len(),pending.len(),"pending count mismatch");
    for (&side,d) in turns.iter().zip(pending) {
        assert_eq!(ms.get(d.attacker_idx).map(|m|m.team),Some(side),"wrong pending actor order");
    }
}

pub(crate) const OVERCOMMITTED:&str="shared ammunition overcommitted";

/// Cut an open proposal down to the rounds left (Core p.72): fire a rapid-fire weapon at one shot or withdraw a
/// weapon, whichever keeps the most expected damage. A proposal that fits is returned as `settled` gives it.
pub fn fit_ammo(board:&Board, ms:&[Mech], mut d:Shot) -> Shot {
    if ms.get(d.attacker_idx).is_none() {return d;}
    d=settled(board,ms,d);
    let loaded=crate::loads::switched(ms,d.attacker_idx,d.other_load);
    let a=&loaded[d.attacker_idx];
    while check_volley(a,&d,&[])==Err(OVERCOMMITTED) {
        let fired=d.weapon_mask|d.secondary_weapon_mask;
        let asks=|w:usize|if fired>>w&1==0 || !crate::table6::draws_ammo(a,w) {0}
            else {u32::from(crate::ac6::shots(a,w,&d))};
        let n=a.num_weapons as usize;
        let mut best:Option<(f32,Shot)>=None;
        for w in (0..n).filter(|&w|asks(w)>0) {
            let kind=crate::table6::ammo_type(a,w);
            let sum:u32=(0..n).filter(|&k|crate::table6::ammo_type(a,k)==kind).map(asks).sum();
            if sum<=u32::from(a.ammo_for(kind)) {continue;}
            let mut open=vec![];
            if asks(w)>1 && combat::is_rapid_fire(&kind.spec()) {
                open.push(Shot{single_mask:d.single_mask|1<<w, ..d});
            }
            let mut fewer=spotter_plan::withdraw_weapons(d,1<<w);
            if !spotter_plan::indirect_volleys(board,ms,&fewer).is_empty() {
                spotter_plan::set_named(&mut fewer,spotter_plan::named(&d));
            }
            open.push(fewer);
            for x in open {
                let value=alternating_turns::declaration_value(board,ms,&x);
                if best.is_none_or(|(v,_)|value>v) {best=Some((value,x));}
            }
        }
        let Some((_,x))=best else {return d};
        d=x;
    }
    d
}

/// Checks the rounds of all declared shots together, against the state before any is spent. A Streak that may fail to
/// lock still counts.
pub fn check_volley(a:&Mech, d:&Shot, hex:&[fire_smoke::HexAttack]) -> Result<(),&'static str> {
    let loaded=crate::loads::switched(std::slice::from_ref(a),0,d.other_load);
    let a=&loaded[0];
    check_posture(a,d.posture())?;
    let mut mounts=d.weapon_mask|d.secondary_weapon_mask;
    if a.num_weapons as usize>a.weapons.len() || a.num_ammo as usize>a.ammo.len()
        || mounts>>a.num_weapons!=0 || d.weapon_mask&d.secondary_weapon_mask!=0 {
        return Err("invalid aggregate mount mask");
    }
    if !crate::target6::representable(hex) {return Err("conflicting hex spotters");}
    let mut hex_shots=vec![];
    // The volley with the rates and loads of the hex shots.
    let mut all=*d;
    for h in hex.iter().filter(|h|h.attacker==d.attacker_idx) {
        if h.w_idx>=a.num_weapons as usize || mounts&(1<<h.w_idx)!=0 {
            return Err("invalid or repeated hex weapon");
        }
        if h.x6.clear_mines && !crate::mines6::can_clear(a.weapons[h.w_idx].wtype, crate::mines6::kind(a, h)) {
            return Err("mine clearance requires 15 points of missile damage");
        }
        mounts|=1<<h.w_idx;
        hex_shots.push(crate::heat6::order(a,h,&mut all)?);
    }
    let launches=d.x6().launches;
    if launches!=0 && (launches>>a.num_weapons!=0 || launches&mounts!=0 ||
        (0..a.num_weapons as usize).any(|w|launches>>w&1!=0 && !crate::arrow6::launcher(a.weapons[w].wtype))) {
        return Err("invalid committed launcher");
    }
    if !crate::target6::valid_sequence(d,mounts) {return Err("invalid mount order");}
    crate::tag6::check(a,mounts,d.posture())?;
    let mut arm=None;
    for w in 0..a.num_weapons as usize {
        if mounts&(1<<w)==0 {continue;}
        let weapon=a.weapons[w];
        let loc=weapon.loc as usize;
        if loc>=a.internal.len() || !a.weapon_ready(w) {return Err("unavailable mount");}
        if crate::quad6::props_on_arm(a) && weapon.arm().is_some() {
            if arm.is_some_and(|v|v!=weapon.limb()) {return Err("prone volley needs a free supporting arm");}
            arm=weapon.arm();
        }
        if crate::table6::draws_ammo(a,w) {
            let rounds=crate::table6::ammo_type(a,w);
            let requested:u32=(0..a.num_weapons as usize).filter(|&k|
                mounts&(1<<k)!=0 && crate::table6::draws_ammo(a,k) && crate::table6::ammo_type(a,k)==rounds)
                .map(|k|u32::from(crate::ac6::shots(a,k,&all))).sum();
            if requested>u32::from(a.ammo_for(rounds)) {return Err(OVERCOMMITTED);}
        }
    }
    crate::special6::check(a,&all,mounts)?;
    let volley=Shot {single_mask:all.single_mask, ..*d};
    crate::fire6::check_with(a,&volley,&hex_shots)
}

/// Mask of the weapons, listed in declaration order, that a prone attacker cannot fire because it already declared a
/// shot from its other arm (Core p.67). An impossible shot still counts as declared.
pub fn prone_arm_losses(a:&Mech, order:&[usize]) -> u32 {
    use crate::mech::{LOC_LA, LOC_RA};
    let (mut seen,mut lost)=([false;2],0);
    if !crate::quad6::props_on_arm(a) {return 0;}
    for &w in order {
        let arm=match a.weapons[w].limb() {LOC_LA=>0,LOC_RA=>1,_=>continue};
        if seen[1-arm] {lost|=1<<w;}
        seen[arm]=true;
    }
    lost
}

/// The volley without those shots. None when that would change which unit spots for it.
pub fn without_losses(board:&Board, ms:&[Mech], d:Shot, lost:u32) -> Option<Shot> {
    let mut kept=spotter_plan::withdraw_weapons(d,lost);
    if spotter_plan::named(&d).is_some() {
        if spotter_plan::indirect_volleys(board,ms,&kept).len()!=spotter_plan::indirect_volleys(board,ms,&d).len() {return None;}
        spotter_plan::set_named(&mut kept,spotter_plan::named(&d));
    }
    Some(kept)
}

pub(crate) fn check_posture(m:&Mech,twist:i8) -> Result<(),&'static str> {
    if (m.is_quad() || m.is_tripod()) && twist!=0 {return if crate::quad6::twists(m).contains(&twist) {Ok(())} else {Err("invalid posture")};}
    if twist==0 || (!m.prone && (matches!(twist,-1|1)
        || (twist==combat::ARMS_REVERSED && m.can_reverse_arms()))) {Ok(())}
    else {Err("invalid posture")}
}

/// The accepted posture stands even if the weapons were refused.
pub fn publish_posture(ms:&[Mech], actor:usize, twist:i8) -> Result<Shot,&'static str> {
    if !active(history_off()?) || twist==0 {return Err("expected accepted posture action");}
    let m=ms.get(actor).ok_or("unknown posture actor")?;
    check_posture(m,twist)?;
    crate::tag6::check(m,0,twist)?;
    if !alternating_turns::fire_turn_taker(m) || alternating_turns::declared().iter().any(|x|x.attacker_idx==actor) {
        return Err("ineligible or repeated posture actor");
    }
    let mut d=Shot::hold(actor);
    d.set_posture(twist);
    alternating_turns::declare(d);
    Ok(d)
}

/// Check the public roster before masking committed actors or choosing a proposal.
pub fn check_planning(board:&Board, ms:&[Mech], p:&Prefix) -> Result<(),&'static str> {
    check_plan_side(board,ms,p,p.observer)
}

/// For callers about to forecast the opponent. Never use private opposing orders here.
pub fn check_model_planning(board:&Board, ms:&[Mech], p:&Prefix) -> Result<(),&'static str> {
    check_plan_side(board,ms,p,1-p.observer)
}

fn check_plan_side(board:&Board, ms:&[Mech], p:&Prefix, team:u8) -> Result<(),&'static str> {
    check_boundary(ms)?;
    with_prefix(board,p,||check_cd_geometry(board,ms))?;
    if p.standalone.is_empty() {return Ok(());}
    if p.standalone.iter().any(|s|s.0>=ms.len())
        || p.declared().iter().any(|d| d.attacker_idx>=ms.len() || d.target_idx>=ms.len()
            || d.secondary_target_idx.is_some_and(|i|i>=ms.len())) {
        return Err("invalid planning roster");
    }
    with_prefix(board,p,|| {
        let count=ms.iter().filter(|m|m.team==team && alternating_turns::fire_turn_taker(m)).count();
        let used=p.turns[team as usize];
        if used>count {return Err("stale planning roster");}
        Ok(())
    })
}

/// One physical phase on the caller's branch: units declare in turn order, then all attacks resolve once. The scoped
/// registry is discarded even on error.
pub fn physical_continuation(board:&mut Board, mechs:&mut [Mech], loser:u8, rng:&mut Rng)
    -> Result<Vec<combat::PhysicalDeclaration>,&'static str> {
    use combat::PhysicalKind as Kind;
    if game_rules::physical_no_cap() || crate::attack_rules::no_cap() {
        return Err("uncapped eligibility context outside physical turn enumeration");
    }
    if loser>1 || mechs.iter().any(|m|m.team>1) {return Err("invalid physical initiative");}
    check_cd_state(board,mechs)?;
    let _registry=alternating_turns::scoped(&[],&[],&[],&[]);
    let mut actions=Vec::new();
    let mut turns=Vec::new();
    for team in physical_turns(board,mechs,loser,1-loser) {
        let prefix=project_physical_with_postures(board,mechs,team,loser,&actions,&turns)?;
        let pool=prefix.pool(board,mechs);
        if pool.is_empty() {return Err("missing physical actor");}
        let candidates:Vec<_>=pool.iter().map(|&i|
            choose_physical_after(board,mechs,&prefix,i)).collect::<Result<_,_>>()?;
        let d=candidates[alternating_turns::pick_physical(&candidates)];
        if !matches!(d.kind,Kind::None|Kind::Kick|Kind::MuleKick|Kind::PunchLeft|Kind::PunchRight|Kind::PunchBoth|Kind::Push|Kind::MeleeLeft|Kind::MeleeRight|Kind::Club) {
            return Err("unsupported physical action");
        }
        if selected_twist(mechs,&d) {turns.push(d.attacker_idx);}
        alternating_turns::declare_physical(d);
        actions.push(d);
    }
    resolve_physical_with_postures(board,mechs,loser,&actions,&turns,rng)?;
    alternating_turns::clear();
    Ok(actions)
}

use combat::{PhysicalDeclaration as Phys, PhysicalKind as Kind};

/// Accepted public physical events and the observer's own orders.
#[derive(Clone)]
pub struct PhysicalPrefix {
    stages:(u16,u32,u32),
    options:game_rules::RulesOptions,
    observer:u8,
    loser:u8,
    used:[usize;2],
    dealt:Option<alternating_turns::Dealt>,
    rows:Vec<Phys>,
    postures:Vec<usize>,
}

// Thread settings only; they add nothing to the observation.
impl std::fmt::Debug for PhysicalPrefix {
    fn fmt(&self, f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        f.debug_struct("PhysicalPrefix").field("observer",&self.observer)
            .field("loser",&self.loser).field("used",&self.used)
            .field("rows",&self.rows).field("postures",&self.postures).finish()
    }
}

impl PhysicalPrefix {
    fn enter_rules(&self)->impl Sized+'static {
        let r3=crate::move_rules::scoped(self.stages.0);
        let r4=crate::attack_rules::scoped(self.stages.1);
        let r5=game_rules::scoped(self.stages.2,self.options);
        (r5,r4,r3)
    }
    pub fn observer(&self)->u8 {self.observer}
    pub fn turns_used(&self)->[usize;2] {self.used}
    pub fn declared(&self)->&[Phys] {&self.rows}
    pub fn postures(&self)->&[usize] {&self.postures}
    pub fn initiative_loser(&self)->u8 {self.loser}
    pub fn pool(&self, board:&Board,ms:&[Mech])->Vec<usize> {
        let _rules=self.enter_rules();
        physical_pool(board,ms,self.observer,&self.rows)
    }
    pub fn is_up(&self,board:&Board,ms:&[Mech],actor:usize)->bool {
        let _rules=self.enter_rules();
        self.next(board,ms)==Some(self.observer) && self.pool(board,ms).contains(&actor)
    }
    fn next(&self,board:&Board,ms:&[Mech])->Option<u8> {
        self.dealt.map_or_else(||physical_turns(board,ms,self.loser,1-self.loser),alternating_turns::Dealt::sides)
            .get(self.used[0]+self.used[1]).copied()
    }
}

/// Installs the projected ledger only.
pub fn with_physical_prefix<T>(p:&PhysicalPrefix, f:impl FnOnce()->T)->T {
    let _rules=p.enter_rules();
    let _guard=alternating_turns::scoped(&[],&[],&[],&[]);
    for &d in p.declared() {alternating_turns::declare_physical(d);}
    f()
}

fn physical_frame(board:&Board,ms:&[Mech],observer:u8,loser:u8)->Result<Vec<u8>,&'static str>{
    check_boundary(ms)?;
    if game_rules::physical_no_cap() || crate::attack_rules::no_cap() {
        return Err("uncapped eligibility context outside physical turn enumeration");
    }
    if observer>1 || loser>1 || ms.is_empty() || ms.len()>crate::mech::MOST_UNITS || !active(history_off()?)
        || board.width<=0 || board.height<=0 || board.hexes.len()!=board.width as usize*board.height as usize {
        return Err("invalid physical frame");
    }
    for (i,m) in ms.iter().enumerate() {
        if m.team>1 || m.facing>=6 || (m.alive && !board.in_bounds(m.pos))
            || ms[..i].iter().any(|a|a.id==m.id) {return Err("invalid physical roster");}
    }
    check_settled_cd(board,ms)?;
    Ok(physical_turns(board,ms,loser,1-loser))
}

fn push_open(prior:&[Phys],i:usize,t:usize)->bool {
    // Core p.83: limits on a common target, and on a pushing unit that is already being displaced.
    !prior.iter().any(|d|d.attacker_idx==i || (d.kind==Kind::Push
        && (d.attacker_idx==t || d.target_idx==i || d.target_idx==t)))
}

pub fn push_to_hit_after(board:&Board,ms:&[Mech],p:&PhysicalPrefix,i:usize,t:usize)->Option<i32>{
    let _rules=p.enter_rules();
    let (a,b)=(ms.get(i)?,ms.get(t)?);
    if a.team!=p.observer || a.team==b.team || !push_open(&p.rows,i,t) {return None;}
    cd_push_hit(board,ms,i,t)
}

/// A swing with a club found on the field, a tree or a limb (Core pp.77, 79). Not in or at a building where the board has no
/// structures to tell the levels by; with them p.136 bars no physical attack.
pub fn found_club_tn(board:&Board, a:&Mech, b:&Mech, twist:i8)->Option<i32>{
    use crate::mech::MeleeWeapon::{Club, TreeClub};
    if a.team==b.team || crate::charge_dfa::airborne(b)
        || !a.alive || !b.alive || !board.in_bounds(a.pos) || !board.in_bounds(b.pos)
        || !matches!(a.melee_weapon[crate::mech::HELD],TreeClub|Club)
        || !board.has_bld() && (board.get(a.pos).building_class!=0 || board.get(b.pos).building_class!=0) {return None;}
    combat::melee_to_hit(board,a,b,crate::mech::HELD,twist)
}

/// Attacks for which a unit may twist its torso first in the Physical Attack Phase.
fn arm_attack(kind:Kind)->bool {
    matches!(kind,Kind::PunchLeft|Kind::PunchRight|Kind::PunchBoth|Kind::MeleeLeft|Kind::MeleeRight|Kind::Club)
}

fn check_action(board:&Board,ms:&[Mech],prior:&[Phys],d:Phys,posture:bool)->Result<(),&'static str>{
    let (i,t,tw)=(d.attacker_idx,d.target_idx,d.physical_twist);
    let a=ms.get(i).ok_or("unknown physical actor")?;
    let b=ms.get(t).ok_or("unknown physical target")?;
    if prior.iter().any(|p|p.attacker_idx==i) || !physical_turn_eligible(board,ms,i) {
        return Err("duplicate or ineligible physical actor");
    }
    if a.twist_limit(tw)!=tw || ((a.twisted_in_weapon_phase || a.arms_reversed || a.is_quad()) && tw!=a.torso_twist) {
        return Err("illegal physical orientation");
    }
    if arm_attack(d.kind) && posture!=(tw!=a.torso_twist) {
        return Err("missing or spurious posture marker");
    }
    if posture && (!(matches!(d.kind,Kind::None|Kind::Kick) || arm_attack(d.kind))
               || tw==a.torso_twist
               || a.twisted_in_weapon_phase || a.arms_reversed) {
        return Err("unsupported physical posture event");
    }
    if d.kind==Kind::None {
        if i!=t || (!posture && tw!=a.torso_twist) {
            return Err("ambiguous physical hold");
        }
        return Ok(());
    }
    if d.x6().toward!=0 {
        if d.kind==Kind::Kick && !posture && tw!=a.torso_twist {return Err("illegal physical declaration");}
        return crate::bldhit6::check(board,i,a,&d);
    }
    if a.team==b.team || !b.alive || crate::charge_dfa::airborne(b) {return Err("invalid physical target or event");}
    // Core p.236. Check a named leg in the same torso facing as the
    // attack, including the other seat's already accepted twist and kick.
    let mut turned=*a;
    if a.is_tripod() && posture {turned.torso_twist=tw;}
    crate::melee6::check(board,&turned,b,&d)?;
    let punch=|arm|combat::punch_to_hit_with_twist(board,a,b,arm,tw).is_some();
    let valid=match d.kind {
        Kind::Push=>tw==a.torso_twist && push_open(prior,i,t) && cd_push_hit(board,ms,i,t).is_some(),
        Kind::Kick|Kind::MuleKick=>(posture || tw==a.torso_twist) && crate::quad6::declared_kick(board,&turned,b,d.kind).is_some(),
        Kind::PunchLeft=>punch(0),
        Kind::PunchRight=>punch(1),
        Kind::PunchBoth=>punch(0)&&punch(1),
        Kind::Club=>found_club_tn(board,a,b,tw).is_some(),
        Kind::MeleeLeft|Kind::MeleeRight=>combat::melee_to_hit_on(board,a,b,d.kind.weapon().unwrap(),tw,d.table).is_some(),
        _=>return Err("unsupported physical action"),
    };
    if !valid {return Err("illegal physical declaration");}
    Ok(())
}

#[cfg(test)]
#[test]
fn accepted_tripod_kick_replays_the_twist_before_checking_the_named_leg() {
    let board=Board::new_flat(16,17);
    let mut ms=[Mech::from_template(0,0,0),Mech::from_template(1,1,0)];
    ms[0].pos=crate::hex::Coord::new(6,8);
    ms[0].facing=3;
    ms[0].x6_mut().entity_kind=crate::big_meks::TRIPOD;
    ms[0].x6_mut().big_version=1;
    ms[0].x6_mut().center_leg=[56,28,56,0,0,0,63];
    ms[1].pos=crate::hex::Coord::new(7,7);
    let mut kick=Phys{attacker_idx:0,target_idx:1,kind:Kind::Kick,physical_twist:-1,
        table:combat::PhysTable::Full,x6:Default::default()};
    kick.x6_mut().leg=1;
    assert_eq!(check_action(&board,&ms,&[],kick,true),Ok(()));
    assert!(check_action(&board,&ms,&[],kick,false).is_err());
    ms[0].leg_fired_this_turn[0]=true;
    assert!(check_action(&board,&ms,&[],kick,true).is_err());
    kick.x6_mut().leg=2;
    assert_eq!(check_action(&board,&ms,&[],kick,true),Ok(()));
}

pub fn project_physical(board:&Board,ms:&[Mech],observer:u8,loser:u8,accepted:&[Phys])
    ->Result<PhysicalPrefix,&'static str>{
    project_physical_with_postures(board,ms,observer,loser,accepted,&[])
}

/// An event marker must come from an accepted action, never from a tentative posture or a done flag.
pub fn project_physical_with_postures(board:&Board,ms:&[Mech],observer:u8,loser:u8,accepted:&[Phys],
                                       postures:&[usize])->Result<PhysicalPrefix,&'static str>{
    let schedule=physical_frame(board,ms,observer,loser)?;
    if accepted.len()>schedule.len() {return Err("excess physical orders");}
    let mut used=[0,0];
    let mut visible=vec![];
    for (k,&d) in accepted.iter().enumerate() {
        let i=d.attacker_idx;
        let team=schedule[k];
        if ms.get(i).map(|a|a.team)!=Some(team) {return Err("wrong physical turn");}
        let posture=postures.contains(&i);
        check_action(board,ms,&accepted[..k],d,posture)?;
        used[team as usize]+=1;
        if team==observer || d.kind!=Kind::None || posture {visible.push(d);}
    }
    import_physical_with_postures(board,ms,observer,loser,used,None,&visible,postures)
}

pub fn import_physical(board:&Board,ms:&[Mech],observer:u8,loser:u8,used:[usize;2],visible:&[Phys])
    ->Result<PhysicalPrefix,&'static str>{
    import_physical_with_postures(board,ms,observer,loser,used,None,visible,&[])
}

/// Decoder for an authenticated public frame. The caller supplies the counts of earlier turns.
pub fn import_physical_with_postures(board:&Board,ms:&[Mech],observer:u8,loser:u8,used:[usize;2],
                                     dealt:Option<alternating_turns::Dealt>,visible:&[Phys],postures:&[usize])->Result<PhysicalPrefix,&'static str>{
    let schedule=physical_frame(board,ms,observer,loser)?;
    // Two enemies of the bot can fight each other, so the host may deal the enemy more turns than two sides would have.
    let schedule=dealt.map_or(schedule,alternating_turns::Dealt::sides);
    let n=used[0].checked_add(used[1]).ok_or("physical count overflow")?;
    let turns=schedule.get(..n).ok_or("stale physical counts")?;
    if turns.iter().filter(|&&t|t==0).count()!=used[0] || visible.len()>n {
        return Err("physical schedule mismatch");
    }
    let (mut at,mut marker)=(0,0);
    for &team in turns {
        if let Some(&d)=visible.get(at) {
            let i=d.attacker_idx;
            if ms.get(i).ok_or("unknown physical actor")?.team==team {
                let posture=postures.get(marker)==Some(&i);
                if d.kind==Kind::None && !posture && team!=observer {return Err("private enemy hold");}
                // An enemy's push of another enemy is not judged, but nobody else may push either of them.
                let among=d.kind==Kind::Push && team!=observer && ms.get(d.target_idx).is_some_and(|t|t.team==team);
                // MegaMek lets a player declare a blow that needs more than 12, such as the second of two punches.
                let judge=||check_action(board,ms,&visible[..at],d,posture);
                if !among {if team==observer {judge()} else {game_rules::physical_uncapped(judge)}?;}
                marker+=usize::from(posture);
                at+=1;
                continue;
            }
        }
        if team==observer {return Err("missing own physical order");}
    }
    if at!=visible.len() || marker!=postures.len() {return Err("unmatched physical history");}
    Ok(PhysicalPrefix{observer,loser,used,dealt,rows:visible.to_vec(),postures:postures.to_vec(),
        stages:(crate::move_rules::current_mask(),crate::attack_rules::current_mask(),game_rules::mask()),options:game_rules::options()})
}

pub fn choose_physical_after(board:&Board,ms:&[Mech],p:&PhysicalPrefix,i:usize)->Result<Phys,&'static str>{
    let _rules=p.enter_rules();
    if !p.is_up(board,ms,i) {
        return Err("not a pending physical actor");
    }
    let view=attack_view(ms)?;
    let d=crate::bot::best_physical_prior(board,&view,i,Some(p)).0;
    check_action(board,ms,&p.rows,d,selected_twist(ms,&d))?;
    Ok(d)
}

/// Compares two independently sampled client frames.
#[derive(Clone,PartialEq,Eq)]
pub struct PhysicalBinding {
    state:PublicBinding,
    spotting:Vec<bool>,
    actions:Vec<(usize,usize,Kind,i8,crate::x6::PhysicalX6)>,
    postures:Vec<usize>,
}

pub fn bind_physical(board:&Board,ms:&[Mech],phase:PublicPhase,actor_ids:&[u32],
                     visible:&[Phys],postures:&[usize])->Result<PhysicalBinding,&'static str>{
    let state=bind_public(board,ms,PublicHistory{phase,actor_ids,shots:&[],hex:&[],finders:&[],standalone:&[]})?;
    import_physical_with_postures(board,ms,phase.observer,phase.loser,phase.used,phase.dealt,visible,postures)?;
    Ok(PhysicalBinding{state,spotting:ms.iter().map(|m|m.spotting).collect(),actions:visible.iter().map(|d|
        (d.attacker_idx,d.target_idx,d.kind,d.physical_twist,*d.x6())).collect(),postures:postures.to_vec()})
}

pub fn import_physical_bound(board:&Board,ms:&[Mech],expected:&PhysicalBinding,phase:PublicPhase,
                             actor_ids:&[u32],visible:&[Phys],postures:&[usize])
    ->Result<PhysicalPrefix,&'static str>{
    if &bind_physical(board,ms,phase,actor_ids,visible,postures)?!=expected {
        return Err("stale physical frame");
    }
    import_physical_with_postures(board,ms,phase.observer,phase.loser,phase.used,phase.dealt,visible,postures)
}

/// Validate a complete phase before any debit, damage or die. An invalid packet is not a request to choose again.
pub fn resolve_physical_accepted(board:&mut Board,ms:&mut[Mech],loser:u8,accepted:&[Phys],rng:&mut Rng)
    ->Result<(),&'static str>{
    resolve_physical_with_postures(board,ms,loser,accepted,&[],rng)
}

pub fn resolve_physical_with_postures(board:&mut Board,ms:&mut[Mech],loser:u8,accepted:&[Phys],
                                       postures:&[usize],rng:&mut Rng)->Result<(),&'static str>{
    let schedule=physical_frame(board,ms,loser,loser)?;
    if accepted.len()!=schedule.len() {return Err("incomplete physical phase");}
    project_physical_with_postures(board,ms,loser,loser,accepted,postures)?;
    let _guard=alternating_turns::scoped(&[],&[],&[],&[]);
    check_cd_state(board,ms)?;
    // Apply each physical twist once. It does not count as a twist in the weapon phase.
    for d in accepted.iter().filter(|d|postures.contains(&d.attacker_idx)) {
        ms[d.attacker_idx].torso_twist=d.physical_twist;
    }
    // MegaMek resolves ordinary attacks first, then pushes, each in declaration order. Activations keep their
    // original order.
    let mut schedule=accepted.to_vec();
    schedule.sort_by_key(|d|d.kind==Kind::Push);
    if ms.iter().any(|m|m.charge.is_some()) {
        combat::resolve_physical_committed(board,ms,&schedule,rng);
    } else {
        combat::resolve_physical_phase(board,ms,&schedule,rng);
    }
    Ok(())
}

fn check_boundary(ms:&[Mech])->Result<(),&'static str>{
    if ms.iter().any(|m|m.alive && (m.pending_con_roll || m.crew2.pending_con)) {
        return Err("unresolved consciousness at attack phase boundary");
    }
    Ok(())
}

pub fn attack_view(ms:&[Mech])->Result<Vec<Mech>,&'static str>{
    check_boundary(ms)?;
    validate_links(ms)?;
    let mut view=ms.to_vec();
    project_orders(&mut view);
    for m in &mut view {
        m.moved_this_turn=true;
        m.attack_crit_start=0;
        m.total_damage_dealt=0;
        m.pending_con_roll=false;
        m.crew2.pending_con=false;
    }
    Ok(view)
}

/// During FIRE only accepted attacks and spot actions establish spotting.
pub fn fire_view(ms:&[Mech])->Result<Vec<Mech>,&'static str>{
    let mut view=attack_view(ms)?;
    for m in &mut view {m.spotting=false;}
    Ok(view)
}

/// Only for the attack this side has chosen. Recorded histories need their own ordered event markers.
pub fn selected_twist(ms:&[Mech],d:&Phys)->bool {
    (arm_attack(d.kind) || d.kind==Kind::Kick && ms.get(d.attacker_idx).is_some_and(Mech::is_tripod))
        && ms.get(d.attacker_idx).is_some_and(|a|a.torso_twist!=d.physical_twist)
}

// A pending displacement is a movement order, not a second physical attack.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct PublicCd {
    pub actor:usize,
    pub target:usize,
    pub dfa:bool,
}

fn validate_links(ms:&[Mech])->Result<(),&'static str>{
    if ms.is_empty() || ms.len()>crate::mech::MOST_UNITS {return Err("invalid displacement roster");}
    for (i,a) in ms.iter().enumerate(){
        if a.team>1 || ms[..i].iter().any(|m|m.id==a.id) {return Err("invalid displacement mapping");}
        let Some(o)=a.charge else {continue;};
        if !game_rules::on(game_rules::CHARGE_DFA_ORDER) || !crate::attack_rules::on(if o.dfa {crate::attack_rules::DFA}else{crate::attack_rules::CHARGES}) {
            return Err("inactive displacement path");
        }
        let t=ms.get(o.target_idx).ok_or("unknown displacement target")?;
        if t.id!=o.target_id || o.seq==0 || o.seq as usize>ms.len()
            || a.mwin.is_some() || !a.moved_this_turn || (o.forced_miss && !o.dfa && !down(a))
            || (o.cancelled && (o.dfa || o.forced_miss)) {
            return Err("invalid displacement order");
        }
        if ms[..i].iter().any(|m|m.charge.is_some_and(|prev|prev.seq==o.seq)) {
            return Err("duplicate movement sequence");
        }
        if live_cd(a) && (live_cd(t) || targeted(&ms[..i], o.target_idx)) {
            return Err("conflicting displacement target");
        }
    }
    Ok(())
}

pub fn check_cd_state(board:&Board,ms:&[Mech])->Result<(),&'static str>{
    if ms.iter().any(|m|m.charge.is_some_and(|o|o.mp_spent==0)){
        return Err("redacted displacement supplied as authority");
    }
    check_cd_geometry(board,ms)
}

fn check_cd_geometry(board:&Board,ms:&[Mech])->Result<(),&'static str>{
    validate_links(ms)?;
    if board.width<=0 || board.height<=0 || board.hexes.len()!=board.width as usize*board.height as usize {
        return Err("invalid displacement board");
    }
    for a in ms {
        if a.facing>=6 || (a.alive && !board.in_bounds(a.pos)){return Err("invalid displacement position");}
        let Some(o)=a.charge else {continue;};
        if !board.in_bounds(o.from) || !board.in_bounds(o.target_pos) || o.from.distance(o.target_pos)!=1 {
            return Err("invalid displacement geometry");
        }
        let t=&ms[o.target_idx];
        if live_cd(a) {
            // A domino effect (Core p.114) can move the attacker or its target after the declaration. The order then stands until
            // the Ranged Attack Phase ends; with only the target moved, until it misses (`charge_dfa::target_left`).
            let displaced=crate::attack_rules::on(crate::attack_rules::CANCEL_IF_MOVED) && (a.pos!=o.from || t.pos!=o.target_pos);
            if !displaced && (a.pos!=o.from || t.pos!=o.target_pos || (a.pos.neighbor(a.facing)!=t.pos && !charger_down(a))) {
                return Err("a charge or DFA no longer matches the movement");
            }
            if o.dfa!=(a.move_mode==crate::mech::MoveMode::Jump)
                || (!o.dfa && !matches!(a.move_mode,crate::mech::MoveMode::Walk|crate::mech::MoveMode::Run)) {
                return Err("invalid displacement mode");
            }
        }
    }
    Ok(())
}

/// Movement can leave another unit dead or immobile after a domino effect (Core pp.44, 114, 117).
pub fn retain_movers(ms: &mut [Mech], order: &mut Vec<usize>) {
    order.retain(|&i| !ms[i].is_immobile());
    if order.is_empty() { combat::remove_disarmed_immobile(ms); }
}

/// The caller has already selected the acting unit. None is a failed approach after real movement.
pub fn apply_cd_move(board:&mut Board,ms:&mut [Mech],order:&mut Vec<usize>,actor:usize,
                     mv:crate::movement::MoveCandidate,rng:&mut Rng)
    ->Result<Option<crate::charge::ChargeOrder>,&'static str>{
    check_cd_state(board,ms)?;
    if !active(history_off()?) || order.first()!=Some(&actor) || actor>=ms.len() {
        return Err("wrong displacement turn");
    }
    if order.iter().enumerate().any(|(k,&i)|i>=ms.len() || order[..k].contains(&i)
        || !ms[i].alive || ms[i].is_immobile() || ms[i].charge.is_some()
        || (ms[i].moved_this_turn && !ms[i].mid_move())) {
        return Err("invalid remaining movement slots");
    }
    if ms.iter().enumerate().any(|(i,m)|m.alive && (m.mwin.is_some() || m.run_only && i != actor
        || (!m.moved_this_turn && !m.is_immobile() && !order.contains(&i)))) {
        return Err("missing movement slot or open window");
    }
    let (kind,t)=mv.run_path.attack().ok_or("expected displacement entry")?;
    if t>=ms.len() || !matches!(kind,crate::charge_dfa::CHARGE|crate::charge_dfa::DFA)
        || !crate::charge_dfa::target_ok(ms,actor,t) {
        return Err("ineligible displacement target");
    }
    let mut legal=vec![];
    crate::movement::with_scratch(|scratch|
        crate::movement::enumerate_moves(board,ms,actor,scratch,&mut legal));
    if legal.iter().filter(|&&candidate|candidate==mv).count()!=1 {
        return Err("unknown or ambiguous displacement path");
    }
    let mut units=ms.to_vec();
    let mut dice=*rng;
    let mut slots=order.clone();
    let undo=board.has_bld().then(||board.clone());
    combat::apply_move(board,&mut units,actor,mv,&mut dice);
    if !units[actor].mid_move(){slots.remove(0);}
    retain_movers(&mut units, &mut slots);
    check_cd_state(board,&units)?;
    let result=units[actor].charge;
    let mut fault=check_cd_state(board,&units).err();
    if let (None,Some(o))=(fault,result) {
        if o.dfa!=(kind==crate::charge_dfa::DFA) || o.target_idx!=t || o.from!=mv.dest
            || o.mp_spent!=mv.mp_spent || o.seq as usize!=1+ms.iter().filter(|m|m.moved_this_turn).count() {
            fault=Some("unexpected displacement result");
        }
    }
    if let Some(e)=fault {
        if let Some(b)=undo {*board=b;}
        return Err(e);
    }
    ms.copy_from_slice(&units);*rng=dice;*order=slots;
    Ok(result)
}

/// Current announced actors only; their relative order matters.
pub fn public_cd(board:&Board,ms:&[Mech])->Result<Vec<PublicCd>,&'static str>{
    check_cd_geometry(board,ms)?;
    Ok(ordered_cd(ms))
}

fn ordered_cd(ms:&[Mech])->Vec<PublicCd>{
    let mut rows:Vec<_>=ms.iter().enumerate().filter_map(|(i,a)|{
        let o=pending(a)?;
        Some((o.seq,PublicCd{actor:i,target:o.target_idx,dfa:o.dfa}))
    }).collect();
    rows.sort_by_key(|v|v.0);
    rows.into_iter().map(|v|v.1).collect()
}

fn project_orders(ms:&mut[Mech]){
    let mut actors:Vec<_>=ms.iter().enumerate().filter_map(|(i,m)|{
        pending(m).map(|o| (o.seq,i))
    }).collect();
    actors.sort_unstable();
    let mut copied=Vec::new();
    for (n,(_,i)) in actors.into_iter().enumerate(){
        let mut o=ms[i].charge.unwrap();
        // Zero marks a redacted order; the authority never accepts it.
        o.forced_miss&=!o.dfa;o.mp_spent=0;o.seq=(n+1) as u8;
        copied.push((i,o));
    }
    for m in ms.iter_mut(){m.charge=None;}
    for (i,o) in copied{ms[i].charge=Some(o);}
}

/// For movement only. Resolution must keep the validated original orders.
pub fn movement_view(ms:&[Mech])->Result<Vec<Mech>,&'static str>{
    validate_links(ms)?;
    check_boundary(ms)?;
    let mut out=ms.to_vec();
    project_orders(&mut out);
    for m in &mut out {
        m.total_damage_dealt=0;m.attack_crit_start=0;m.spotting=false;
        m.pending_con_roll=false;m.crew2.pending_con=false;
    }
    Ok(out)
}

/// A unit that still owes a charge or DFA gets no physical turn.
fn live_cd(m:&Mech)->bool {
    pending(m).is_some()
}

/// A charger that fell or lost consciousness after its declaration: its charge stands and misses (Core p.78).
fn charger_down(m:&Mech)->bool {
    down(m) && m.charge.is_some_and(|o|!o.dfa && o.forced_miss)
}

fn check_settled_cd(board:&Board,ms:&[Mech])->Result<(),&'static str>{
    check_cd_geometry(board,ms)?;
    for (i,m) in ms.iter().enumerate(){
        if live_cd(m) && crate::charge_dfa::live_attack(board,ms,i).is_none(){
            return Err("unsettled movement displacement");
        }
    }
    Ok(())
}

fn cd_busy(ms:&[Mech],actor:usize)->bool {
    live_cd(&ms[actor]) || targeted(ms, actor)
}

fn allows_push(ms:&[Mech],i:usize,t:usize)->bool {
    !cd_busy(ms,i) && !cd_busy(ms,t)
}

fn cd_push_hit(board:&Board,ms:&[Mech],i:usize,t:usize)->Option<i32>{
    if !allows_push(ms,i,t){return None;}
    let (mut a,mut b)=(ms[i],ms[t]);
    a.charge=None;
    b.charge=None;
    crate::displace::push_to_hit(board,&a,&b)
}

fn ordinary_pair(a:&Mech,b:&Mech)->bool {
    a.alive && b.alive && a.team!=b.team && !a.prone && !a.shutdown && !a.pilot_unconscious
        && !live_cd(a) && !crate::charge_dfa::airborne(b) && a.pos.distance(b.pos)==1
}

/// An airborne unit can be fired at, but does not by itself create a physical turn.
pub fn physical_turn_eligible(board:&Board,ms:&[Mech],actor:usize)->bool {
    if actor>=ms.len() {return false;}
    if ms.iter().all(|m|m.charge.is_none()) {return alternating_turns::physical_turn_eligible(board,ms,actor);}
    if game_rules::on(game_rules::ATTACK_TURN_ELIGIBILITY) && !game_rules::physical_no_cap(){
        return game_rules::physical_uncapped(||physical_turn_eligible(board,ms,actor));
    }
    let mut a=ms[actor];
    if !live_cd(&a){a.charge=None;}
    if a.charge.is_none() && crate::bldhit6::reaches_structure(board,&a){return true;}
    if a.alive && !a.shutdown && !a.pilot_unconscious && a.charge.is_none() && a.saw_turn(board) {
        return true;
    }
    ms.iter().enumerate().any(|(t,target)|{
        let mut b=*target;
        if !live_cd(&b){b.charge=None;}
        if !ordinary_pair(&a,&b){return false;}
        if combat::kick_to_hit(board,&a,&b).is_some() || (allows_push(ms,actor,t)
            && crate::displace::push_to_hit(board,&a,&b).is_some()){return true;}
        a.physical_twists().iter().copied().any(|twist|{
            (!a.twisted_in_weapon_phase || a.torso_twist==twist) && ((0..2).any(|arm|
                combat::punch_to_hit_with_twist(board,&a,&b,arm,twist).is_some())
                || (0..3).any(|k|combat::melee_to_hit(board,&a,&b,k,twist).is_some()))
        })
    })
}

pub fn physical_turns(board:&Board,ms:&[Mech],loser:u8,winner:u8)->Vec<u8>{
    let ok:Vec<_>=(0..ms.len()).map(|i|physical_turn_eligible(board,ms,i)).collect();
    combat::team_order(ms,loser,winner,|m|ms.iter().position(|x|std::ptr::eq(m,x)).is_some_and(|i|ok[i]))
        .into_iter().map(|i|ms[i].team).collect()
}

pub fn physical_pool(board:&Board,ms:&[Mech],team:u8,accepted:&[Phys])->Vec<usize>{
    (0..ms.len()).filter(|&i|ms[i].team==team && !accepted.iter().any(|d|d.attacker_idx==i)
        && physical_turn_eligible(board,ms,i)).collect()
}

/// A cancelled charge or DFA restores physical eligibility without erasing the move or reopening a firing slot.
pub(crate) fn cd_physical_roster(ms:&[Mech])->Vec<Mech>{
    let mut out=ms.to_vec();
    for m in &mut out {
        if !live_cd(m){m.charge=None;}
    }
    out
}

#[cfg(test)]
#[path = "tree_club_checks.rs"]
mod tree_club_checks;

#[cfg(test)]
#[path = "shared_ammo_checks.rs"]
mod shared_ammo_checks;

#[cfg(test)]
#[path = "prone_arms_checks.rs"]
mod prone_arms_checks;

#[cfg(test)]
#[path = "spot_order_checks.rs"]
mod spot_order_checks;

#[cfg(test)]
#[path = "fallen_charge_checks.rs"]
mod fallen_charge_checks;

#[test]
fn cannon_foreign_hex_bin_is_private() {
    let mut a = crate::mech::Mech::from_template(0,0,0);
    a.weapons[0].wtype = crate::mech::WeaponType::ThumperCannon;
    let mut h = fire_smoke::HexAttack { attacker:0, w_idx:0, hex:crate::hex::Coord::new(1,1),
        secondary:false, twist:0, x6: Default::default() };
    h.x6_mut().bin = 2;
    let _guard = alternating_turns::scoped(&[Shot::hold(0)], &[h], &[], &[]);
    assert_eq!(capture_with_spots(&[a],0,&[]).hex_attacks()[0].x6().bin, 2);
    assert_eq!(capture_with_spots(&[a],1,&[]).hex_attacks()[0].x6().bin, 0);
}

#[cfg(test)]
#[path="cannon_checks.rs"]
mod cannon_checks;

/// Core pp.56, 190, 192, 224. Announce the kind fired at woods, not the private link.
#[cfg(test)]
#[test]
fn admit5_private_inferno_hex_bin() {
    use crate::mech::{Munition, WeaponType, LOC_LT, LOC_RT};
    let b = Board::new_flat(8, 8);
    let mut a = Mech::from_template(0, 0, 0);
    a.pos = crate::hex::Coord::new(4, 4);
    a.weapons[0].wtype = WeaponType::SRM6;
    a.num_ammo = 0;
    for loc in [LOC_LT, LOC_RT, LOC_RT] { a.add_ammo(WeaponType::SRM6, loc, 1); }
    for bin in &mut a.ammo[..2] { bin.munition = Munition::Inferno; }
    let public = crate::fire6::bin_of(&a, 0, Munition::Inferno).unwrap() + 1;
    let private = 3 - public;
    let mut h = fire_smoke::HexAttack { attacker: 0, w_idx: 0, hex: a.pos.neighbor(0), secondary: false, twist: 0, x6: Default::default() };
    h.x6_mut().bin = private;
    let shots = [Shot::hold(0)];
    let _guard = alternating_turns::scoped(&shots, &[h], &[], &[]);
    assert_eq!(capture_prefix(&[a], 0).hex[0].x6().bin, private);
    assert_eq!(capture_prefix(&[a], 1).hex[0].x6().bin, public);
    let phase = PublicPhase { session: 1, round: 1, observer: 1, loser: 0, used: [1, 0], dealt: None };
    let history = PublicHistory { phase, actor_ids: &[7], shots: &shots, hex: &[h], finders: &[], standalone: &[] };
    assert!(bind_public(&b, &[a], history).is_err());
    h.x6_mut().bin = public;
    assert!(bind_public(&b, &[a], PublicHistory { hex: &[h], ..history }).is_ok());
}

/// Core pp.70, 191. A slug may be aimed at an immobile target, flak may not.
/// Validation must see the declared load just as resolution does.
#[cfg(test)]
#[test]
fn admit5_validate_the_announced_load() {
    use crate::mech::{EngineType, Munition, WeaponType, LOC_CT, LOC_LT, LOC_RT};
    let b = Board::new_flat(8, 8);
    let mut a = Mech::new_empty(0, 0, 0, "ammo", 50, 1000, false, EngineType::Standard,
        false, 4, 0, 10, [20; 11], [true; 2], [true; 2]);
    a.pos = crate::hex::Coord::new(3, 5);
    a.facing = 0;
    a.gunnery = 3;
    a.add_weapon(WeaponType::AC10, LOC_RT, false).unwrap();
    a.add_ammo(WeaponType::AC10, LOC_LT, 2);
    a.ammo[0].shots = 1;
    a.ammo[0].munition = Munition::Flak;
    let mut t = Mech::from_template(1, 1, 0);
    t.pos = crate::hex::Coord::new(3, 2);
    t.shutdown = true;
    let mut d = Shot { weapon_mask: 1, target_idx: 1, ..Shot::hold(0) };
    d.aim[0] = LOC_CT as u8;
    d.bin[0] = 1;
    assert_eq!(validate_public_shot(&b, &[a, t], &[d], &[], &[]), Ok(()));
    d.bin[0] = 0;
    assert_eq!(validate_public_shot(&b, &[a, t], &[d], &[], &[]), Err("invalid aim at declaration"));
}

/// Core pp.56, 72, 190. Two identical bins may share a menu entry, but a teammate's
/// actual recorded link can be either one. The other side must see the same declaration.
#[cfg(test)]
#[test]
fn admit5_private_equivalent_bins() {
    use crate::mech::{Munition, WeaponType, LOC_LT};
    let mut a = Mech::from_template(0, 0, 0);
    a.num_ammo = 0;
    a.weapons[0].wtype = WeaponType::AC10;
    a.add_ammo(WeaponType::AC10, LOC_LT, 3);
    for bin in &mut a.ammo[..2] { bin.munition = Munition::Precision; bin.shots = 6; }
    let mut d = Shot { weapon_mask: 1, target_idx: 1, ..Shot::hold(0) };
    let ms = [a, Mech::from_template(1, 1, 0)];
    let representative = crate::fire6::bin_of(&a, 0, Munition::Precision).unwrap();
    d.bin[0] = representative;
    let _guard = alternating_turns::scoped(&[d], &[], &[], &[]);
    let import = Imported { prefix: capture_prefix(&ms, 0), orders: vec![],
        roster: ms.iter().map(|m| (u32::from(m.id), m.team, public_roster(m))).collect() };
    let mut own = d;
    own.bin[0] = 1 - representative;
    assert_eq!(crate::fire6::announced(&a, &own), d.bin);
    assert_eq!(restore_own_bins(&import, &ms, &[own]).unwrap().shots[0].bin, own.bin);
    own.bin[0] = 2;
    assert!(restore_own_bins(&import, &ms, &[own]).is_err());
}
