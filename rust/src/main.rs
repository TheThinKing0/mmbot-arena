#![allow(dead_code, unused_imports)]
mod kit_capabilities;
use bot_sim::{
    combat::{compute_movement_order, weapon_to_hit_full, WeaponDeclaration},
    hex::{Board, Coord, Hex},
    displace::occupies_ground,
    mech::{Mech, MoveMode},
    movement::MoveCandidate,
    mtf,
    mtf::parse_mtf_str,
    queen_bot::select_lance_focus_target_los,
    rng::Rng,
};
use move_planner::{proposer, PublicState};
use std::{
    env, fs,
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
    str::FromStr,
    time::Instant,
};
mod policy {
    include!("policy.rs");
    pub fn classification(s: &PublicState) -> usize {
        stage(s)
    }
}
include!("baseline.rs");
include!("eligible.rs");

mod vote_plain {
    include!("vote_plain.rs");
}

#[cfg(windows)]
fn cpu_us() -> u64 {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThread() -> isize;
        fn GetThreadTimes(t: isize, c: *mut u64, e: *mut u64, k: *mut u64, u: *mut u64) -> i32;
    }
    let (mut c, mut e, mut k, mut u) = (0, 0, 0, 0);
    // Four separate output slots for FILETIME, and the borrowed current thread.
    unsafe {
        assert_ne!(
            GetThreadTimes(GetCurrentThread(), &mut c, &mut e, &mut k, &mut u),
            0
        )
    }
    (k + u) / 10
}
#[cfg(not(windows))]
fn cpu_us() -> u64 {
    panic!("Windows thread CPU timer is required")
}
fn measure<T>(f: impl FnOnce() -> T) -> (T, f64, u64) {
    let cpu = cpu_us();
    let t = Instant::now();
    let result = f();
    let wall = t.elapsed().as_nanos() as f64 / 1000.;
    (result, wall, cpu_us() - cpu)
}

fn result(s: &PublicState) -> &'static str {
    let alive = |t| s.mechs.iter().any(|m| m.alive && m.team == t);
    match (alive(0), alive(1)) {
        (true, false) => "north",
        (false, true) => "south",
        (false, false) => "draw",
        (true, true) if bot_sim::rows::enabled() && bot_sim::rows::deadlock(&s.board, &s.mechs) => "draw",
        (true, true) => "truncated",
    }
}
fn valid(s: &PublicState, team: u8, shots: &[WeaponDeclaration]) {
    assert!(s.order.is_empty());
    let mut used = 0u32;
    for d in shots {
        let a = &s.mechs[d.attacker_idx];
        assert!(a.alive && a.team == team && used & (1 << d.attacker_idx) == 0);
        used |= 1 << d.attacker_idx;
        assert_eq!(d.weapon_mask & d.secondary_weapon_mask, 0);
        assert!((u64::from(d.weapon_mask | d.secondary_weapon_mask) >> a.num_weapons) == 0);
        for (i, mask) in [
            (Some(d.target_idx), d.weapon_mask),
            (d.secondary_target_idx, d.secondary_weapon_mask),
        ] {
            if mask != 0 {
                let t = &s.mechs[i.expect("missing shot target")];
                assert!(t.alive && t.team != team);
            }
        }
    }
}

// Search, features and playouts. Features are public: positions, damage, heat, pilots, terrain, the legal menu and
// rule quantities.
use bot_sim::{bot::choose_physical_declaration,combat::{apply_move,check_pilot_wakeup,
    resolve_heat_phase,resolve_physical_phase,resolve_weapon_phase},los::compute_los,steps6};
use std::fmt::Write as _;

const UNIT_FEATURES:usize=50; const CANDIDATE_FEATURES:usize=32; const PAIR_FEATURES:usize=10;
const MAGIC:u32=0xE6C0_0001;

fn data(path:&str)->String{fs::read_to_string(PathBuf::from(env::var("BOT_DATA").unwrap_or_else(|_|"data".into())).join(path)).unwrap()}
fn load(line:&str)->std::result::Result<(PublicState,[u8;2],u64,u64,String),String>{
    let f:Vec<_>=line.split('\t').collect();
    let n=f[6].parse::<usize>().unwrap();let n2=f[7].parse::<usize>().unwrap();
    assert!((1..=8).contains(&n) && (1..=8).contains(&n2) && f.len()==8+n+n2);
    let board=Board::from_megamek_board_str(&data(f[3])).map_err(|e|format!("board {}: {e}",f[3]))?;
    let mut mechs=vec![];
    for (i,t) in f[8..].iter().enumerate(){
        let slot=usize::from(i>=n);
        let v=t.splitn(7,':').collect::<Vec<_>>();
        let mut m=parse_mtf_str(&data(v[6]),i as u8,slot as u8).unwrap();
        m.pos=Coord::new(v[0].parse().unwrap(),v[1].parse().unwrap());
        m.facing=v[2].parse().unwrap();m.gunnery=v[3].parse().unwrap();
        m.piloting=v[4].parse().unwrap();m.bv=v[5].parse().unwrap();
        mechs.push(m);
    }
    // The loop that plays this start owes `bldfall6::begin_game` with its own dice; nothing in this program calls `load` today.
    bot_sim::bldfall6::stand_placed(&board,&mut mechs);
    let s=PublicState{board,mechs,order:vec![],focus:[None;2]};
    s.validate().unwrap();
    Ok((s,[f[1].parse().unwrap(),f[2].parse().unwrap()],f[4].parse().unwrap(),f[5].parse().unwrap(),f[0].into()))
}
fn drop_dead(s:&mut PublicState){
    bot_sim::phase_history::retain_movers(&mut s.mechs, &mut s.order);
}
fn overlap(s:&PublicState)->bool{
    // A unit with an open move window may lie in another unit's hex.
    let fixed = |m: &Mech| m.mwin.is_none() && occupies_ground(m);
    s.mechs.iter().enumerate().any(|(i,a)| fixed(a) && s.mechs[..i].iter().any(|b| a.pos == b.pos && fixed(b) && bot_sim::bld6::same_place(&s.board,bot_sim::bld6::place(a),bot_sim::bld6::place(b))))
}
fn p2d6(tn:i32)->f32{
    const W:[u8;11]=[1,2,3,4,5,6,5,4,3,2,1];
    if tn<=2{return 1.0} if tn>12{return 0.0}
    W[(tn-2) as usize..].iter().map(|&x|x as f32).sum::<f32>()/36.0
}
fn tmm(hexes:u8,jump:bool)->f32{
    let b=match hexes{0..=2=>0,3..=4=>1,5..=6=>2,7..=9=>3,10..=17=>4,18..=24=>5,_=>6};
    (b+i32::from(jump)) as f32
}
/// Expected damage, best hit chance and usable weapon count from mechs[a] to mechs[t].
fn volley(board:&Board,mechs:&[Mech],a:usize,t:usize)->(f32,f32,f32){
    let dist=mechs[a].pos.distance(mechs[t].pos);
    let mut now=std::borrow::Cow::Borrowed(mechs);
    if let std::borrow::Cow::Owned(m)=bot_sim::loads::at_range(&mechs[a],dist,bot_sim::c3net6::forecast(board,mechs,&mechs[a],&mechs[t],false)){now.to_mut()[a]=m}
    let mechs=&now[..];
    let m=&mechs[a];
    let mut best=(0f32,0f32,0f32);
    let mut pair=bot_sim::combat::PairSight::default();
    for tw in -1i8..=1{
        let (mut ed,mut hp,mut n)=(0f32,0f32,0f32);
        let mut heats=bot_sim::heat_worth::Heats::on(board,&mechs[t]);
        for w in 0..m.num_weapons as usize{
            if let Some((tn,_,_))=bot_sim::combat::weapon_to_hit_full_of(board,mechs,a,t,w,tw,false,&mut pair){
                let p=p2d6(tn);
                if p>0.0{
                    let wt=m.weapons[w].wtype;
                    let cmod=if wt.spec().is_atm{bot_sim::guidance::cluster_mod(board,mechs,m,w,&mechs[t],false)}else{wt.spec().cluster_mod as i32};
                    ed+=p*wt.expected_damage_on_hit_with_mod(dist,cmod)+heats.add(wt,p);
                    hp=hp.max(p);n+=1.0;
                }
            }
        }
        if ed>best.0||(best.0==0.0&&n>best.2){best=(ed,hp,n)}
    }
    best
}
fn unit_row(s:&PublicState,i:usize,actor:usize,out:&mut Vec<f32>){
    let m=&s.mechs[i];let a=&s.mechs[actor];
    let start=out.len();
    out.push(f32::from(m.team==a.team));out.push(f32::from(i==actor));out.push(f32::from(m.alive));
    out.push(f32::from(m.moved_this_turn));
    out.push(f32::from(m.pos.x-a.pos.x)/16.0);out.push(f32::from(m.pos.y-a.pos.y)/16.0);
    out.push(a.pos.distance(m.pos) as f32/20.0);
    for f in 0..6{out.push(f32::from(m.facing==f))}
    out.push(f32::from(m.prone));out.push(f32::from(m.shutdown));out.push(f32::from(m.heat)/30.0);
    for l in 0..11{out.push(if m.max_armor[l]>0{f32::from(m.armor[l])/f32::from(m.max_armor[l])}else{0.0})}
    for l in 0..8{out.push(if m.max_internal[l]>0{f32::from(m.internal[l])/f32::from(m.max_internal[l])}else{0.0})}
    out.push(f32::from(m.tonnage)/100.0);
    out.push(f32::from(m.effective_walk_mp())/8.0);out.push(f32::from(m.effective_run_mp())/12.0);
    out.push(f32::from(m.effective_jump_mp())/8.0);
    out.push(f32::from(m.gunnery)/6.0);out.push(f32::from(m.piloting)/7.0);out.push(f32::from(m.pilot_hits)/6.0);
    out.push(f32::from(m.bv)/3000.0);
    let tot:u32=m.max_armor.iter().map(|&x|u32::from(x)).sum();
    out.push(if tot>0{m.total_armor() as f32/tot as f32}else{0.0});
    out.push(f32::from(m.hexes_moved)/10.0);out.push(m.move_mode as u8 as f32/3.0);
    let mut dmg=0f32;
    for w in 0..m.num_weapons as usize{if m.weapon_ready(w){dmg+=m.weapons[w].wtype.expected_damage_on_hit()}}
    out.push(dmg/50.0);
    out.push(f32::from(m.active_heat_sinks)*if m.double_heat_sinks{2.0}else{1.0}/30.0);
    let pos=s.order.iter().position(|&o|o==i);
    out.push(f32::from(pos.is_some()));out.push(pos.map_or(-1.0,|p|p as f32/8.0));
    assert_eq!(out.len()-start,UNIT_FEATURES);
}
/// Returns (N, K, unit[N*UNIT_FEATURES], cand[K*CANDIDATE_FEATURES], rel[K*N*PAIR_FEATURES]) for the current actor.
fn features(s:&PublicState,legal:&[MoveCandidate])->(usize,usize,Vec<f32>,Vec<f32>,Vec<f32>){
    let actor=s.actor();let n=s.mechs.len();let k=legal.len();
    let me=s.mechs[actor];let team=me.team;
    let mut unit=Vec::with_capacity(n*UNIT_FEATURES);
    for i in 0..n{unit_row(s,i,actor,&mut unit)}
    let mut cand=Vec::with_capacity(k*CANDIDATE_FEATURES);let mut rel=vec![0f32;k*n*PAIR_FEATURES];
    let mut mechs=s.mechs.clone();
    for (ci,c) in legal.iter().enumerate(){
        {let a=&mut mechs[actor];
         bot_sim::bldhit6::put(a,(c.dest,c.x6().stand));a.facing=c.facing;a.move_mode=c.mode;a.hexes_moved=c.hexes_moved;
         a.moved_this_turn=c.mode!=MoveMode::Stationary||me.moved_this_turn;a.movement_heat=c.heat;
         a.prone=if c.attempt_stand{false}else if c.end_prone{true}else{me.prone};a.torso_twist=0;}
        let (mut out_sum,mut in_sum,mut min_e,mut min_f,mut nlos)=(0f32,0f32,99f32,99f32,0f32);
        for j in 0..n{
            let u=&s.mechs[j];
            if j==actor||!u.alive{continue}
            let d=c.dest.distance(u.pos) as f32;
            let los=bot_sim::los::unit_los(&s.board,&mechs[actor],u);
            let r=&mut rel[(ci*n+j)*PAIR_FEATURES..(ci*n+j+1)*PAIR_FEATURES];
            r[0]=1.0;r[1]=d/20.0;r[2]=f32::from(los.has_los);r[3]=los.modifier as f32/4.0;
            if u.team!=team{
                let (oe,oh,on)=volley(&s.board,&mechs,actor,j);
                let (ie,ih,inn)=volley(&s.board,&mechs,j,actor);
                r[4]=oe/30.0;r[5]=ie/30.0;r[6]=oh;r[7]=ih;r[8]=on/10.0;r[9]=inn/10.0;
                out_sum+=oe;in_sum+=ie;min_e=min_e.min(d);nlos+=f32::from(los.has_los);
            }else{min_f=min_f.min(d)}
        }
        let mode=c.mode as usize;
        for x in 0..4{cand.push(f32::from(mode==x))}
        cand.push(f32::from(c.hexes_moved)/10.0);cand.push(f32::from(c.mp_spent)/12.0);cand.push(f32::from(c.heat)/10.0);
        cand.push(f32::from(c.attempt_stand));cand.push(f32::from(c.end_prone));cand.push(f32::from(c.entered_water));
        cand.push(f32::from(c.boost!=0));
        cand.push(f32::from(c.dest.x-me.pos.x)/16.0);cand.push(f32::from(c.dest.y-me.pos.y)/16.0);
        cand.push(me.pos.distance(c.dest) as f32/10.0);
        for f in 0..6{cand.push(f32::from(c.facing==f))}
        let h=s.board.get(c.dest);
        cand.push(f32::from(h.elevation)/4.0);cand.push(f32::from(h.woods)/2.0);cand.push(f32::from(h.water)/2.0);
        cand.push(f32::from(h.rough));cand.push(f32::from(h.road));
        cand.push(tmm(c.hexes_moved,c.mode==MoveMode::Jump)/6.0);
        cand.push(f32::from(c.dest==me.pos));
        cand.push(out_sum/50.0);cand.push(in_sum/50.0);
        cand.push(if min_e<99.0{min_e/20.0}else{1.5});cand.push(if min_f<99.0{min_f/20.0}else{1.5});
        cand.push(nlos/4.0);
    }
    mechs[actor]=me;
    assert_eq!(cand.len(),k*CANDIDATE_FEATURES);
    (n,k,unit,cand,rel)
}
fn record(buf:&mut Vec<u8>,s:&PublicState,legal:&[MoveCandidate],chosen:i32,outcome:i32,round:u32,role:u32){
    let (n,k,unit,cand,rel)=features(s,legal);
    for v in [MAGIC,k as u32,n as u32,chosen as u32,outcome as u32,u32::from(s.team()),round,s.actor() as u32,role]{
        buf.extend_from_slice(&v.to_le_bytes())
    }
    for x in unit.iter().chain(&cand).chain(&rel){buf.extend_from_slice(&x.to_le_bytes())}
}
fn outcome_code(s:&PublicState,unsupported:bool)->i32{
    if unsupported{return 3}
    match result(s){"north"=>0,"south"=>1,"draw"=>2,_=>3}
}

struct PlayoutConfig{r:u32,d:u32,policy:u8,extra:usize,margin:f64,fire:u8}
thread_local!{static IDLE:std::cell::Cell<u32>=std::cell::Cell::new(0);}
fn env_u32(k:&str,d:u32)->u32{env::var(k).ok().and_then(|v|v.parse().ok()).unwrap_or(d)}
/// The plain vote, but after BOT_IDLE_BREAK rounds without weapon fire the legal move that ends closest to an enemy.
fn breaker(s:&PublicState,seed:u64,legal:&[MoveCandidate])->MoveCandidate{
    let c=vote_plain::choose(s,seed,true).path.0;
    if IDLE.with(|x|x.get())<env_u32("BOT_IDLE_BREAK",6){return c}
    let me=&s.mechs[s.actor()];
    let near=|m:&MoveCandidate|s.mechs.iter().filter(|e|e.alive&&e.team!=me.team).map(|e|m.dest.distance(e.pos)).min().unwrap_or(0);
    let now=near(&c);
    let best=legal.iter().filter(|m|!m.end_prone).min_by(|a,b|near(a).cmp(&near(b)).then(
        bot_sim::bot::score_move_candidate(&s.board,&s.mechs,s.actor(),b).partial_cmp(&bot_sim::bot::score_move_candidate(&s.board,&s.mechs,s.actor(),a)).unwrap()));
    match best{Some(b) if near(b)<now=>*b,_=>c}
}
fn playout_cfg()->&'static PlayoutConfig{
    static C:std::sync::OnceLock<PlayoutConfig>=std::sync::OnceLock::new();
    C.get_or_init(||{
        let g=|k:&str,d:&str|env::var(k).unwrap_or(d.into());
        PlayoutConfig{r:g("BOT_PLAYOUTS","8").parse().unwrap(),d:g("BOT_PLAYOUT_ROUNDS","3").parse().unwrap(),policy:g("BOT_PLAYOUT_MODEL","1").parse().unwrap(),
           extra:g("BOT_PLAYOUT_EXTRA","0").parse().unwrap(),margin:g("BOT_PLAYOUT_MARGIN","0").parse().unwrap(),fire:g("BOT_PLAYOUT_FIRE","1").parse().unwrap()}
    })
}
fn material(s:&PublicState,team:u8)->f64{
    let mut v=[0f64;2];
    for m in s.mechs.iter().filter(|m|m.alive){
        let full:u32=m.max_armor.iter().map(|&x|u32::from(x)).sum::<u32>()+m.max_internal.iter().map(|&x|u32::from(x)).sum::<u32>();
        let now:u32=m.armor.iter().map(|&x|u32::from(x)).sum::<u32>()+m.internal.iter().map(|&x|u32::from(x)).sum::<u32>();
        v[m.team as usize]+=f64::from(m.bv)*f64::from(now)/f64::from(full.max(1));
    }
    (v[team as usize]-v[1-team as usize])/(v[0]+v[1]).max(1.0)
}
fn playout(s0:&PublicState,first:MoveCandidate,seed:u64,cfg:&PlayoutConfig,team:u8)->f64{playout_leaf(s0,first,seed,cfg,team,None)}
/// Opponent model of the playouts, BOT_SEARCH_ENEMY_MODEL: 0 = BOT_PLAYOUT_MODEL and BOT_PLAYOUT_FIRE, 1 = Pretender,
/// 2 and 12 = Queen, 3 = the plain vote, 4 = its fast form, 10 = the weighted vote, 11 = its fast form (default),
/// 99 = one of BOT_SEARCH_ENEMY_MIX drawn from the playout seed, so the j-th playout of every candidate meets the
/// same model.
fn opp_model(seed:u64)->u8{
    static C:std::sync::OnceLock<(u8,Vec<u8>)>=std::sync::OnceLock::new();
    let (p,mix)=C.get_or_init(||(env_u32("BOT_SEARCH_ENEMY_MODEL",11) as u8,
        env::var("BOT_SEARCH_ENEMY_MIX").unwrap_or("1,4,11".into()).split(',').map(|x|x.trim().parse().unwrap()).collect()));
    if *p!=99{return *p}
    mix[(Rng::new(seed^0x6157_0990).next_u64()%mix.len() as u64) as usize]
}
/// Playout move for the actor: our team uses `own` (BOT_SEARCH_OWN_MODEL >= 3), the opponent `opp`.
fn playout_move(s:&PublicState,rng:&mut Rng,team:u8,own:u8,opp:u8,cfg:&PlayoutConfig)->MoveCandidate{
    let mut projected;
    let s = if s.board.mines.active() {
        projected = s.clone();
        projected.board.mines.restrict(s.team());
        &projected
    } else { s };
    let pol=if s.mechs[s.actor()].team==team{if own>=3{own}else{0}}else{opp};
    match pol{1=>pretender::choose(s),2=>queen::choose(s,0,rng.next_u64()),12=>queen::choose(s,1,rng.next_u64()),
        3=>vote_plain::choose(s,rng.next_u64(),true).path.0,4=>vote_plain_ranked::fast_choose(s,rng.next_u64()),
        10=>vote_weighted::choose(s,rng.next_u64(),true).path.0,11=>vote_weighted::fast_choose_cached(s,rng.next_u64()),
        _=>match cfg.policy{1=>pretender::choose(s),2=>queen::choose(s,0,rng.next_u64()),_=>queen::choose(s,1,rng.next_u64())}}
}
/// In a playout each side activates by the rule of the policy that moves it.
fn playout_activate(s:&mut PublicState,team:u8,own:u8,opp:u8,cfg:&PlayoutConfig){
    let pol=if s.team()==team{if own>=3{own}else{0}}else{opp};
    let pol=if pol==0{if cfg.policy==1{1}else{12}}else{pol};
    s.activate(move_planner::activation_rule(pol));
}
fn playout_volley(s:&PublicState,t:u8,team:u8,own:u8,opp:u8,cfg:&PlayoutConfig)->Vec<WeaponDeclaration>{
    let mut projected;
    let s = if s.board.mines.active() {
        projected = s.clone();
        projected.board.mines.restrict(t);
        &projected
    } else { s };
    let p=if t==team{if own>=3{2}else{0}}else{opp};
    let mut v=if p==1||(p==0&&cfg.fire==1){pretender::fire(s,t)}else{queen::fire(s,t)};
    bot_sim::bot::free_arms_for_physical_all(&s.board,&s.mechs,&mut v);
    v
}
fn playout_leaf(s0:&PublicState,first:MoveCandidate,seed:u64,cfg:&PlayoutConfig,team:u8,wide:Option<&SearchConfig>)->f64{
    let mut s=s0.clone();let mut rng=Rng::new(seed);
    // Policy choices draw from their own stream, so every candidate's j-th playout meets the same dice.
    let mut prng=Rng::new(seed^0x6158_8C0C_A11C_E5ED);
    let (own,opp)=match wide{Some(w)=>(w.pol,opp_model(seed)),None=>(0,0)};
    // A unit with an open move window decides again before the next unit moves.
    let i=s.actor();apply_move(&mut s.board,&mut s.mechs,i,first,&mut rng);if !s.mechs[i].mid_move(){s.order.remove(0);}
    drop_dead(&mut s);
    let mut r=0;
    // Who lost this round's Initiative is not known here: the side to move stands for it (`steps6`: the order of answers only).
    let mut loser=team;
    loop{
        while !s.order.is_empty() && result(&s)=="truncated" && !overlap(&s){
            playout_activate(&mut s,team,own,opp,cfg);
            let a=s.actor();
            // BOT_SEARCH_OWN_MODEL: our own team's playout policy, numbered as BOT_SEARCH_ENEMY_MODEL.
            let m=playout_move(&s,&mut prng,team,own,opp,cfg);
            apply_move(&mut s.board,&mut s.mechs,a,m,&mut rng);if !s.mechs[a].mid_move(){s.order.remove(0);}
            drop_dead(&mut s);
        }
        if result(&s)!="truncated"||overlap(&s){break}
        steps6::before_fire(&mut s.board,&mut s.mechs,loser,&mut steps6::Shared,&mut rng);
        let mut decl=vec![];
        for t in 0..2u8{decl.extend(playout_volley(&s,t,team,own,opp,cfg))}
        decl.sort_by_key(|d|d.attacker_idx);
        resolve_weapon_phase(&mut s.board,&mut s.mechs,&decl,&mut rng);
        bot_sim::combat::end_attack_phase(&mut s.mechs);
        steps6::before_physical(&s.board,&mut s.mechs,loser,&mut steps6::Shared);
        let attacks=s.mechs.iter().enumerate().filter(|(_,m)|m.alive).map(|(i,_)|choose_physical_declaration(&s.board,&s.mechs,i)).collect::<Vec<_>>();
        resolve_physical_phase(&mut s.board,&mut s.mechs,&attacks,&mut rng);
        steps6::end_round(&mut s.board,&mut s.mechs,loser,&mut steps6::Shared,&mut rng);
        r+=1;
        if r>=cfg.d||round_limit::over(r)||victory::active()||result(&s)!="truncated"{break}
        bot_sim::combat::begin_round(&mut s.mechs);
        s.focus=std::array::from_fn(|t|select_lance_focus_target_los(&s.board,&s.mechs,t as u8));
        let (l,w)=s.board.initiative.roll(&mut rng);s.order=compute_movement_order(&s.mechs,l,w);
        loser=l;
        steps6::before_movement(false,&s.board,&mut s.mechs,loser,&mut steps6::Shared);
    }
    if let Some(v) = victory::score(&s, team) { return v; }
    let win=match result(&s){"north"=>Some(0u8),"south"=>Some(1),"draw"=>None,
        _=>return match wide{Some(w) if w.leaf==1=>wide_leaf(&s,team,w),_=>material(&s,team)}};
    match win{Some(t) if t==team=>1.0,Some(_)=>-1.0,None=>0.0}
}
fn playout_choose(s:&PublicState,seed:u64,legal:&[MoveCandidate])->MoveCandidate{
    let cfg=playout_cfg();
    let res=vote_plain::choose(s,seed,true);
    let Some(b)=res.ballot else{return res.path.0};
    let mut ids=b.ids.clone();
    if cfg.extra>0{
        let mut ranked:Vec<(f32,usize)>=legal.iter().enumerate().map(|(i,m)|(bot_sim::bot::score_move_candidate(&s.board,&s.mechs,s.actor(),m),i)).collect();
        ranked.sort_by(|a,b|b.0.partial_cmp(&a.0).unwrap());
        for (_,i) in ranked{ if ids.len()>=b.ids.len()+cfg.extra{break} if !ids.iter().any(|&j|legal[j].same_end(&legal[i])){ids.push(i)} }
    }
    if ids.len()<=1{return res.path.0}
    let team=s.team();
    let mut base=Rng::new(seed^0x6157_5000);
    let seeds:Vec<u64>=(0..cfg.r).map(|_|base.next_u64()).collect();
    let mean=|id:usize|seeds.iter().map(|&q|playout(s,legal[id],q,cfg,team)).sum::<f64>()/f64::from(cfg.r);
    let vals:Vec<(usize,f64)>=ids.iter().map(|&id|(id,mean(id))).collect();
    let council=vals.iter().find(|v|v.0==b.winner).unwrap().1;
    let best=vals.iter().copied().fold((b.winner,council),|a,v|if v.1>a.1{v}else{a});
    if best.1>council+cfg.margin{legal[best.0]}else{legal[b.winner]}
}
// Fire-plan search: playouts over candidate team volleys, chosen from the state before anyone declares.
thread_local!{static FIRE_STAT:std::cell::Cell<(u32,u32)>=std::cell::Cell::new((0,0));}
struct FireConfig{mc:PlayoutConfig,margin:f64}
fn fire_cfg()->&'static FireConfig{
    static C:std::sync::OnceLock<FireConfig>=std::sync::OnceLock::new();
    C.get_or_init(||{
        let m=playout_cfg();
        FireConfig{mc:PlayoutConfig{r:env_u32("BOT_FIRE_PLAYOUTS",m.r),d:env_u32("BOT_FIRE_ROUNDS",m.d),policy:m.policy,extra:0,margin:0.0,fire:m.fire},
           margin:env::var("BOT_FIRE_MARGIN").ok().and_then(|v|v.parse().ok()).unwrap_or(0.0)}
    })
}
fn hold(i:usize)->WeaponDeclaration{WeaponDeclaration::hold(i)}
/// How each bot picks ammunition bins: Pretender as MegaMek's Princess, the others drain one bin at a time.
fn bin_policy(role:u8)->bot_sim::equipment_rules::BinPolicy{if role==1{bot_sim::equipment_rules::BinPolicy::Princess}else{bot_sim::equipment_rules::BinPolicy::Drain}}
fn base_cap(a:&Mech,t:&Mech)->i32{if t.health_frac()<0.35&&!a.has_live_ammo(){17}else if t.health_frac()<0.35{15}else{13}}
/// Unit i's best salvo at t under heat cap `cap`.
fn salvo(s:&PublicState,i:usize,t:usize,cap:i32,focus:Option<usize>)->(f32,WeaponDeclaration){
    bot_sim::queen_bot::salvo_declaration(&s.board,&s.mechs,i,t,cap,focus).unwrap_or((0.0,hold(i)))
}
type VolleyKey=(usize,usize,i8,u32,Option<usize>,u32,u32,[u8;bot_sim::mech::MAX_WEAPONS],bot_sim::loads::Reload,bot_sim::x6::DeclarationX6,
    [u8;bot_sim::mech::MAX_WEAPONS]);
fn volley_key(mechs:&[Mech],v:&[WeaponDeclaration])->Vec<VolleyKey>{
    v.iter().map(|d|{
        // Every field is named: a new one does not compile until it is placed. Of the bins only the munition counts, as it is
        // announced: which bin supplies it is assigned later, by one rule for all volleys. Without a choice of munitions this part is
        // the same for every volley.
        let WeaponDeclaration{attacker_idx,target_idx,torso_twist,weapon_mask,secondary_target_idx,secondary_weapon_mask,aim,single_mask,bin:_,
            other_load,x6:_}=*d;
        let loaded=bot_sim::loads::switched(mechs,attacker_idx,other_load);
        let munitions=bot_sim::fire6::announced(&loaded[attacker_idx],d);
        (attacker_idx,target_idx,torso_twist,weapon_mask,secondary_target_idx,secondary_weapon_mask,single_mask,aim,other_load,*d.x6(),munitions)
    }).collect()
}
#[cfg(test)]
mod volley_key_checks{
    use super::*;
    use bot_sim::mech::*;
    fn unit(team:u8,y:i16)->Mech{
        let mut m=Mech::new_empty(team,team,0,"key",55,1000,false,EngineType::Standard,false,5,0,10,[20;11],[true;2],[true;2]);
        (m.pos,m.facing)=(Coord::new(5,y),3*team);
        m
    }
    fn fit(m:&mut Mech,w:WeaponType,loc:usize,bins:&[(Munition,u16)])->usize{
        for &(munition,shots) in bins{
            let i=m.num_ammo as usize;
            m.add_ammo(w,LOC_LT,1);
            (m.ammo[i].munition,m.ammo[i].shots)=(munition,shots);
        }
        m.add_weapon(w,loc,false).unwrap().into()
    }
    /// An iNarc launcher with two bins, six hexes in front of an enemy with four PPCs, on whom a haywire pod is worth most.
    fn duel(first:(Munition,u16))->(PublicState,usize){
        let mut a=unit(0,12);
        let narc=fit(&mut a,WeaponType::INarcBeacon,LOC_RA,&[first,(Munition::NarcHaywire,6)]);
        let mut t=unit(1,6);
        for loc in [LOC_LA,LOC_RA,LOC_LT,LOC_RT]{t.add_weapon(WeaponType::PPC,loc,false).unwrap();}
        (PublicState{board:Board::new_flat(16,24),mechs:vec![a,t],order:vec![],focus:[Some(1),None]},narc)
    }
    /// Each part of a declaration but its bins gives another key.
    #[test]
    fn every_part_counts(){
        let mut ms=[unit(0,12),unit(1,6)];
        // A weapon with loads: another one can be named.
        for m in &mut ms{fit(m,WeaponType::LB10XSlug,LOC_RT,&[(Munition::Standard,10)]);}
        let plain=WeaponDeclaration::hold(0);
        let changed:[(&str,fn(&mut WeaponDeclaration));16]=[
            ("saturation",|d|d.x6_mut().saturation=1),
            ("attacker",|d|d.attacker_idx=1),("target",|d|d.target_idx=1),("twist",|d|d.torso_twist=1),("mask",|d|d.weapon_mask=1),
            ("second target",|d|d.secondary_target_idx=Some(1)),("second mask",|d|d.secondary_weapon_mask=1),("aim",|d|d.aim[0]=1),
            ("single",|d|d.single_mask=1),("load",|d|d.other_load.one=1),("second load",|d|d.other_load.two=1),
            ("shots",|d|d.x6_mut().shots[0]=1),("level",|d|d.x6_mut().level[0]=1),("charge",|d|d.x6_mut().charge_mask=1),
            ("charge named",|d|d.x6_mut().charge_named=true),("turret",|d|d.x6_mut().turret=1)];
        for (name,change) in changed{
            let mut d=plain;
            change(&mut d);
            assert!(volley_key(&ms,&[d])!=volley_key(&ms,&[plain]),"{name}");
        }
    }
    /// A bin counts by the munition it names; bins of one munition, and a unit without a choice, give the key of an unnamed shot.
    #[test]
    fn a_named_munition_counts(){
        let mut a=unit(0,12);
        let w=fit(&mut a,WeaponType::INarcBeacon,LOC_RA,&[(Munition::NarcExplosive,3),(Munition::NarcHaywire,6),(Munition::NarcHaywire,6)]);
        let alike=fit(&mut a,WeaponType::AC10,LOC_LA,&[(Munition::Standard,5),(Munition::Standard,8)]);
        let ms=[a,unit(1,6)];
        let key=|w:usize,bin:u8|{
            let mut d=WeaponDeclaration{target_idx:1,weapon_mask:1<<w,..WeaponDeclaration::hold(0)};
            d.bin[w]=bin;
            volley_key(&ms,&[d])
        };
        let auto=bot_sim::combat::BIN_AUTO;
        assert!(key(w,1)!=key(w,auto)&&key(w,1)!=key(w,0),"another munition");
        assert!(key(w,0)==key(w,auto)&&key(w,1)==key(w,2),"the same munition");
        assert!(key(alike,3)==key(alike,auto)&&key(alike,4)==key(alike,auto),"bins alike");
    }
    /// The salvo search takes the launcher for its 6 points, the planner changes the pod: both volleys are candidates.
    #[test]
    fn the_planned_pod_is_a_candidate(){
        let (s,narc)=duel((Munition::NarcExplosive,3));
        let pods:Vec<Munition>=fire_candidates(&s,0).iter().flatten().filter(|d|d.weapon_mask>>narc&1==1)
            .map(|d|bot_sim::fire6::munition(&s.mechs[0],narc,d.bin[narc])).collect();
        assert!(pods.contains(&Munition::NarcExplosive)&&pods.contains(&Munition::NarcHaywire),"{pods:?}");
    }
    /// Pretender names its bins by the rounds left; the pod stays the planned one.
    #[test]
    fn pretender_keeps_the_planned_pod(){
        let (s,narc)=duel((Munition::Standard,6));
        let p=bot_sim::phase_history::capture_prefix(&s.mechs,0).for_initiative(0);
        let shot=pretender_turn::proposal(&s,&p,0).unwrap().1;
        assert_eq!(shot.weapon_mask,1<<narc);
        assert_eq!(bot_sim::fire6::munition(&s.mechs[0],narc,shot.bin[narc]),Munition::NarcHaywire);
    }
}
/// Candidate team volleys; [0] is Queen's own. Then Queen's targets under end-of-turn heat caps (effects start at 5,
/// 8, 10, 13, shutdown at 14, ammunition at 19), then all units on one enemy.
fn fire_candidates(s:&PublicState,team:u8)->Vec<Vec<WeaponDeclaration>>{
    let base=queen::fire(s,team);let focus=s.target(team);
    let enemies:Vec<usize>=s.mechs.iter().enumerate().filter(|(_,m)|m.alive&&m.team!=team).map(|(i,_)|i).collect();
    let mut out=vec![base.clone()];
    let left_out=search_plan::plan().volleys;
    let mut names=vec!["queen"];
    for (cap,name) in [(4,"cap4"),(7,"cap7"),(9,"cap9"),(12,"cap12"),(13,"cap13"),(18,"cap18"),(99,"cap99")]{
        if left_out&1!=0&&cap>13{continue}
        names.push(name);
        if ponder::cancelled() { return vec![]; }
        out.push(base.iter().map(|d|{
            let i=d.attacker_idx;
            if d.weapon_mask!=0{return salvo(s,i,d.target_idx,cap,focus).1}
            enemies.iter().map(|&t|salvo(s,i,t,cap,focus)).fold((0.0,*d),|b,x|if x.0>b.0{x}else{b}).1
        }).collect());
    }
    for &t in &enemies{
        if left_out&2!=0{break}
        if ponder::cancelled() { return vec![]; }
        out.push(base.iter().map(|d|{
            let i=d.attacker_idx;
            let x=salvo(s,i,t,base_cap(&s.mechs[i],&s.mechs[t]),Some(t)).1;
            if x.weapon_mask!=0{x}else{*d}
        }).collect());
    }
    let mut seen=vec![];
    // Each volley also with its arm weapons held where a push or punch is worth more.
    let freed:Vec<Vec<WeaponDeclaration>>=out.iter().map(|v|{let mut v=v.clone();bot_sim::bot::free_arms_for_physical_all(&s.board,&s.mechs,&mut v);v}).collect();
    if audit::on(){
        for (k,v) in out.iter().enumerate(){audit::volley(format!("{:?}",volley_key(&s.mechs,v)),names.get(k).copied().unwrap_or("one_enemy"));}
        for (k,v) in freed.iter().enumerate(){if volley_key(&s.mechs,v)!=volley_key(&s.mechs,&out[k]){audit::volley(format!("{:?}",volley_key(&s.mechs,v)),"arms_held");}}
    }
    out.extend(freed);
    out.retain(|v|{let k=volley_key(&s.mechs,v);if seen.contains(&k){false}else{seen.push(k);true}});
    out
}
fn playout_fire(s0:&PublicState,ours:&[WeaponDeclaration],seed:u64,cfg:&PlayoutConfig,team:u8)->f64{
    let mut s=s0.clone();let mut rng=Rng::new(seed);
    let mut prng=Rng::new(seed^0x6158_8C0C_A11C_E5ED);
    let (own,opp)=(wide_cfg().pol,opp_model(seed));
    let mut decl=ours.to_vec();
    decl.extend(playout_volley(&s,1-team,team,own,opp,cfg));
    // Declarations already made this phase stand in the first volley.
    let made=bot_sim::alternating_turns::declared();if !made.is_empty(){decl=bot_sim::alternating_turns::merge(&decl,&made);}
    let mut r=0;
    // As in `playout_leaf`. The first round begins with its volley: the steps before it are played.
    let mut loser=team;
    loop{
        decl.sort_by_key(|d|d.attacker_idx);
        resolve_weapon_phase(&mut s.board,&mut s.mechs,&decl,&mut rng);
        bot_sim::combat::end_attack_phase(&mut s.mechs);
        steps6::before_physical(&s.board,&mut s.mechs,loser,&mut steps6::Shared);
        let attacks=s.mechs.iter().enumerate().filter(|(_,m)|m.alive).map(|(i,_)|choose_physical_declaration(&s.board,&s.mechs,i)).collect::<Vec<_>>();
        resolve_physical_phase(&mut s.board,&mut s.mechs,&attacks,&mut rng);
        steps6::end_round(&mut s.board,&mut s.mechs,loser,&mut steps6::Shared,&mut rng);
        r+=1;
        if r>=cfg.d||round_limit::over(r)||victory::active()||result(&s)!="truncated"{break}
        bot_sim::combat::begin_round(&mut s.mechs);
        s.focus=std::array::from_fn(|t|select_lance_focus_target_los(&s.board,&s.mechs,t as u8));
        let (l,w)=s.board.initiative.roll(&mut rng);s.order=compute_movement_order(&s.mechs,l,w);
        loser=l;
        steps6::before_movement(false,&s.board,&mut s.mechs,loser,&mut steps6::Shared);
        while !s.order.is_empty() && result(&s)=="truncated" && !overlap(&s){
            playout_activate(&mut s,team,own,opp,cfg);
            let a=s.actor();
            let m=playout_move(&s,&mut prng,team,own,opp,cfg);
            apply_move(&mut s.board,&mut s.mechs,a,m,&mut rng);if !s.mechs[a].mid_move(){s.order.remove(0);}
            drop_dead(&mut s);
        }
        if result(&s)!="truncated"||overlap(&s){break}
        steps6::before_fire(&mut s.board,&mut s.mechs,loser,&mut steps6::Shared,&mut rng);
        decl=vec![];
        for t in 0..2u8{decl.extend(playout_volley(&s,t,team,own,opp,cfg))}
    }
    if let Some(v) = victory::score(&s, team) { return v; }
    let win=match result(&s){"north"=>Some(0u8),"south"=>Some(1),"draw"=>None,
        _=>return if council_on()&&council_cfg().fire_leaf{wide_leaf(&s,team,wide_cfg())}else{material(&s,team)}};
    match win{Some(t) if t==team=>1.0,Some(_)=>-1.0,None=>0.0}
}

/// `f(0..n)` on up to BOT_THREADS scoped threads (default 1: the calling thread).
fn search_threads()->usize{static N:std::sync::OnceLock<usize>=std::sync::OnceLock::new();*N.get_or_init(||env_u32("BOT_THREADS",1).max(1) as usize)}
fn parallel_map<T:Send,F:Fn(usize)->T+Sync>(n:usize,board:&bot_sim::hex::Board,f:F)->Vec<T>{
    parallel_until(n,board,None,f)
}
fn parallel_until<T:Send,F:Fn(usize)->T+Sync>(n:usize,board:&bot_sim::hex::Board,until:Option<std::time::Instant>,f:F)->Vec<T>{
    parallel_with(search_threads(), n, board, until, f)
}
fn parallel_with<T:Send,F:Fn(usize)->T+Sync>(threads:usize,n:usize,board:&bot_sim::hex::Board,until:Option<std::time::Instant>,f:F)->Vec<T>{
    // Every use of this is a simulated round of a search.
    let f=|i:usize|{let _rounds=bot_sim::direct::in_rounds();f(i)};
    let k=threads.min(n);
    THREADS_USED.fetch_max(k,std::sync::atomic::Ordering::Relaxed);
    if k<=1 {
        let out:Vec<_>=(0..n).take_while(|_|!ponder::expired(until)).map(f).collect();
        SAMPLE_COUNTS[0].fetch_add(out.len(),std::sync::atomic::Ordering::Relaxed);
        return out
    }
    let worker_number=std::sync::atomic::AtomicUsize::new(0);
    let goals = victory::current();
    let limit=round_limit::current();
    let blind = bot_sim::alternating_turns::blind::on();
    // These are per-role settings too. Fresh threads otherwise silently use
    // the process defaults for the modeled volleys of both teams.
    let kills = bot_sim::aim_plan::kills_weighed();
    let aim = bot_sim::aim_plan::on();
    let loads = bot_sim::loads::choice();
    let heat = bot_sim::queen_bot::heat_price_setting();
    let next=std::sync::atomic::AtomicUsize::new(0);
    let cache=vote_weighted::fast_cache_handle();let council_before=council_on();let score=position_score::kind();let plan=search_plan::plan();let falls=bot_sim::fall_risk::on();let direct=bot_sim::direct::mask();let heat_next=(bot_sim::direct::heat_next()*100.0).round() as u8;
    let mut out:Vec<Option<T>>=(0..n).map(|_|None).collect();
    let memos=std::sync::Mutex::new(vote_weighted::worker_memos(None));let used=std::sync::Mutex::new(vec![]);
    std::thread::scope(|sc|{
        let hs:Vec<_>=(0..k).map(|_|sc.spawn(||{
            let _clock=ponder::Deadline::set(until);
            victory::set(goals.clone());
            round_limit::set(limit);
            if blind { bot_sim::alternating_turns::blind::enable(); }
            bot_sim::aim_plan::weigh_kills(kills);
            bot_sim::aim_plan::set_on(aim);
            bot_sim::loads::set_choice(loads);
            bot_sim::queen_bot::set_heat_price(heat);
            let slot=worker_number.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
            bot_sim::los::set_model_board(Some(board));vote_weighted::fast_cache_adopt(cache.clone());set_council(council_before);position_score::set(score);search_plan::set(plan);bot_sim::fall_risk::swap(falls);bot_sim::direct::swap(Some(direct));bot_sim::direct::swap_heat_next(Some(heat_next));
            let memo=memos.lock().unwrap().pop();vote_weighted::swap_memo(memo.unwrap_or_default());
            let mut got=vec![];
            while !ponder::expired(until){let i=next.fetch_add(1,std::sync::atomic::Ordering::Relaxed);if i>=n{break} got.push((i,f(i)));SAMPLE_COUNTS[slot].fetch_add(1,std::sync::atomic::Ordering::Relaxed);}
            let memo=vote_weighted::swap_memo(Default::default());used.lock().unwrap().push(memo);
            got})).collect();
        for h in hs{for (i,v) in h.join().unwrap(){out[i]=Some(v)}}
    });
    vote_weighted::worker_memos(Some(used.into_inner().unwrap()));
    out.into_iter().flatten().collect()
}
/// Playout scores, `batch` for each candidate. One that could not be played says nothing about its candidate: it takes
/// the mean of the candidate's others, else of the other candidates with the same dice, else of all.
fn without_failures(flat:Vec<Result<f64,&'static str>>,batch:usize)->Result<Vec<f64>,&'static str>{
    let Some(&why)=flat.iter().find_map(|x|x.as_ref().err()) else {return flat.into_iter().collect()};
    let mean=|of:&mut dyn Iterator<Item=usize>|{let v:Vec<f64>=of.filter_map(|x|flat[x].ok()).collect();
        (!v.is_empty()).then(||v.iter().sum::<f64>()/v.len() as f64)};
    let n=flat.len();
    eprintln!("{} of {n} playouts left out: {why}",flat.iter().filter(|x|x.is_err()).count());
    (0..n).map(|x|flat[x].ok().or_else(||mean(&mut (x/batch*batch..x/batch*batch+batch)))
        .or_else(||mean(&mut (x%batch..n).step_by(batch))).or_else(||mean(&mut (0..n))).ok_or(why)).collect()
}
#[cfg(test)]
#[test]
fn worker_volleys_inherit_the_deciding_roles_options() {
    use bot_sim::{aim_plan, loads, queen_bot};
    let _on = queen_plan::parse("kills=1").enter();
    aim_plan::set_on(false);
    loads::set_choice(loads::FLAT);
    queen_bot::set_heat_price(Some(queen_bot::HeatPrice {
        to_hit: 3., mp: 1., shutdown: 30., explosion: 37.5, carried: 0.4,
    }));
    let read = |_| (aim_plan::kills_weighed(), aim_plan::on(), loads::choice(),
                    queen_bot::heat_price_setting().map(|p| p.carried));
    let board = bot_sim::hex::Board::new_flat(4, 4);
    let serial = parallel_with(1, 4, &board, None, read);
    assert_eq!(serial, vec![(true, false, loads::FLAT, Some(0.4)); 4]);
    assert_eq!(parallel_with(2, 4, &board, None, read), serial);
}
#[cfg(test)]
#[test]
fn a_failed_playout_says_nothing_about_its_candidate(){
    let f=Err("why");
    assert_eq!(without_failures(vec![Ok(0.1),Ok(0.3),Ok(0.5),Ok(0.9)],2),Ok(vec![0.1,0.3,0.5,0.9]));
    // The candidate's others, then the same dice, then all.
    assert_eq!(without_failures(vec![Ok(0.25),f,Ok(0.5),Ok(1.0)],2),Ok(vec![0.25,0.25,0.5,1.0]));
    assert_eq!(without_failures(vec![f,f,Ok(0.5),Ok(1.0)],2),Ok(vec![0.5,1.0,0.5,1.0]));
    assert_eq!(without_failures(vec![f,f,Ok(0.5),f],2),Ok(vec![0.5,0.5,0.5,0.5]));
    assert_eq!(without_failures(vec![f,f],1),Err("why"));
}
fn fire_choose(s:&PublicState,team:u8,seed:u64)->Vec<WeaponDeclaration>{fire_pick(fire_candidates(s,team),s,team,seed)}
// Settings of Council.
// BOT_COUNCIL_FIRE_ROUNDS: rounds of a fire playout.
// BOT_COUNCIL_FIRE_LEAF=1: score an unresolved fire playout with `wide_leaf`.
// BOT_COUNCIL_FIRE_SEEDS: fire seeds.
// BOT_COUNCIL_MODEL: the fast vote in playouts (0 exact, 1 ranking only, 2 one rollout).
// BOT_COUNCIL_BUDGET: movement playout budget.
// BOT_COUNCIL_ROUNDS: rounds of a movement playout.
// BOT_COUNCIL_CHEAP_OTHERS=1: 2-ply top moves as the candidates of other units.
// BOT_COUNCIL_LAST_DEEP=1: only the last halving round plays to BOT_COUNCIL_ROUNDS.
struct CouncilConfig{fd:u32,fire_leaf:bool,fr:u32,fq:u8,cheap_others:bool,stage:bool,w:SearchConfig}
fn council_cfg()->&'static CouncilConfig{
    static C:std::sync::OnceLock<CouncilConfig>=std::sync::OnceLock::new();
    C.get_or_init(||{let w=wide_cfg();let fc=fire_cfg();
        CouncilConfig{fd:env_u32("BOT_COUNCIL_FIRE_ROUNDS",fc.mc.d),fire_leaf:env_u32("BOT_COUNCIL_FIRE_LEAF",0)==1,fr:env_u32("BOT_COUNCIL_FIRE_SEEDS",fc.mc.r),fq:env_u32("BOT_COUNCIL_MODEL",0) as u8,cheap_others:env_u32("BOT_COUNCIL_CHEAP_OTHERS",0)==1,stage:env_u32("BOT_COUNCIL_LAST_DEEP",0)==1,
            w:SearchConfig{k:w.k,extra:w.extra,fresh:w.fresh,budget:env_u32("BOT_COUNCIL_BUDGET",w.budget),leaf:w.leaf,margin:w.margin,w_dmg:w.w_dmg,w_heat:w.w_heat,
                 mc:PlayoutConfig{r:0,d:env_u32("BOT_COUNCIL_ROUNDS",w.mc.d),policy:w.mc.policy,extra:0,margin:0.0,fire:w.mc.fire},pol:w.pol}}})
}
mod ponder;
mod decision_dice;
mod cut_race;
/// Queen's search defaults to `BUNDLE` unless BOT_QUEEN_PLAN overrides it.
mod queen_plan{
    include!("queen_plan.rs");
}
/// Council's search defaults to `OWN` unless BOT_COUNCIL_PLAN or `search_plan::set` overrides it.
mod search_plan{
    include!("search_plan.rs");
}
thread_local!{static COUNCIL_ON:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
fn council_on()->bool{COUNCIL_ON.with(|x|x.get())}
fn set_council(v:bool)->bool{COUNCIL_ON.with(|x|x.replace(v))}
/// The fast vote's variant in the running playouts (0 = exact; read by vote_weighted::fast_pre).
fn council_model()->u8{if council_on(){council_cfg().fq}else{0}}
/// The movement search's settings: BOT_COUNCIL_* during a decision of Council, else BOT_SEARCH_*.
fn cur_wide()->&'static SearchConfig{if council_on(){&council_cfg().w}else{wide_cfg()}}
/// BOT_COUNCIL_CHEAP_OTHERS: candidates of a non-default unit in the joint search, distinct by end hex and facing.
fn cheap_candidates(s:&PublicState,seed:u64,legal:&[MoveCandidate],k:usize)->Vec<MoveCandidate>{
    let mut out:Vec<MoveCandidate>=vec![];
    let lap=audit::lap();
    let spread = search_plan::plan().spread && k < 12;
    let ranked = vote_weighted::ranked_menu(s, seed, if spread { 12 } else { k }, legal);
    for (place, &i) in ranked.iter().enumerate() {
        audit::offer(s.actor(), &legal[i], audit::RANK, place);
        if out.len() >= k { break; }
        if !out.iter().any(|m| m.dest == legal[i].dest && m.facing == legal[i].facing) { out.push(legal[i]); }
    }
    if spread {
        // The ranking already scores a shortlist of twelve. Look beyond
        // adjacent hexes without paying to simulate the whole shortlist.
        if let Some((place, &i)) = ranked.iter().enumerate().find(|&(_, &i)|
            out.iter().all(|m| m.dest.distance(legal[i].dest) >= 2)) {
            audit::offer(s.actor(), &legal[i], audit::RANK, place);
            out.push(legal[i]);
        }
    }
    audit::add(4,lap);
    if out.is_empty()&&!legal.is_empty(){out.push(legal[0])}
    out
}
/// The playout settings of a halving round: depth 1 before the last round under BOT_COUNCIL_LAST_DEEP.
fn round_playout_cfg(m:&PlayoutConfig,fin:bool)->PlayoutConfig{PlayoutConfig{r:m.r,d:if !fin&&council_on()&&council_cfg().stage{1}else{m.d},policy:m.policy,extra:m.extra,margin:m.margin,fire:m.fire}}
fn fire_playout_cfg(m:&PlayoutConfig)->PlayoutConfig{
    if council_on(){let x=council_cfg();PlayoutConfig{r:x.fr,d:x.fd,policy:m.policy,extra:0,margin:0.0,fire:m.fire}}
    else{PlayoutConfig{r:m.r,d:m.d,policy:m.policy,extra:m.extra,margin:m.margin,fire:m.fire}}
}
/// BOT_SHADOW=1: search each decision again with Council's settings and log both to BOT_SHADOW_LOG. Counters and caches
/// are restored, so play is unchanged.
fn shadow_on()->bool{static C:std::sync::OnceLock<bool>=std::sync::OnceLock::new();*C.get_or_init(||env_u32("BOT_SHADOW",0)==1)}
fn cpu_now()->f64{
    #[repr(C)] #[derive(Default,Clone,Copy)] struct Ft{lo:u32,hi:u32}
    extern "system"{fn GetCurrentThread()->isize;fn GetThreadTimes(h:isize,c:*mut Ft,e:*mut Ft,k:*mut Ft,u:*mut Ft)->i32;}
    let (mut a,mut b,mut c,mut d)=(Ft::default(),Ft::default(),Ft::default(),Ft::default());
    unsafe{GetThreadTimes(GetCurrentThread(),&mut a,&mut b,&mut c,&mut d);}
    let f=|x:Ft|((u64::from(x.hi)<<32)|u64::from(x.lo)) as f64*1e-7;
    f(c)+f(d)
}
fn shadow_log()->Option<&'static std::sync::Mutex<fs::File>>{
    static L:std::sync::OnceLock<Option<std::sync::Mutex<fs::File>>>=std::sync::OnceLock::new();
    L.get_or_init(||env::var("BOT_SHADOW_LOG").ok().filter(|d|!d.is_empty()).map(|d|{fs::create_dir_all(&d).unwrap();
        std::sync::Mutex::new(fs::OpenOptions::new().create(true).append(true)
            .open(PathBuf::from(d).join(format!("{}.jsonl",std::process::id()))).unwrap())})).as_ref()
}
fn shadow_search<T:Clone>(kind:&str,s:&PublicState,team:u8,seed:u64,run:&dyn Fn(u64)->T,same:&dyn Fn(&T,&T)->bool,val:&dyn Fn(&T,u64)->f64)->T{
    let st0=(WIDE_STAT.with(|x|x.get()),FIRE_STAT.with(|x|x.get()));
    let t0=cpu_now();let e=run(seed);let te=cpu_now()-t0;
    let st=(WIDE_STAT.with(|x|x.get()),FIRE_STAT.with(|x|x.get()),ACT_STAT.with(|x|x.get()));
    if (st.0,st.1)==st0{return e}
    let keep=(bot_sim::move_rules::counts(),bot_sim::attack_rules::counts(),bot_sim::game_rules::counts());
    let old=vote_weighted::fast_cache_handle();
    vote_weighted::fast_cache_adopt(Default::default());
    let k=set_council(true);let t1=cpu_now();let f=run(seed);let tf=cpu_now()-t1;set_council(k);
    let (x,tx)=if env_u32("BOT_SHADOW_RESEED",1)==1{vote_weighted::fast_cache_adopt(Default::default());let t2=cpu_now();let x=run(seed^0x5EED_0FF5_E7C0_17A5);(Some(x),cpu_now()-t2)}else{(None,0.0)};
    let sf=same(&e,&f);let sx=x.as_ref().map_or(true,|x|same(&e,x));
    let mut refv=[0f64;3];let mut nr=0usize;
    if !sf||!sx{
        vote_weighted::fast_cache_adopt(Default::default());
        nr=env_u32("BOT_SHADOW_PLAYOUTS",16) as usize;
        let mut rb=Rng::new(seed^0x0F5E_ED00_FC17_0000^u64::from(team));let rs:Vec<u64>=(0..nr).map(|_|rb.next_u64()).collect();
        let mean=|p:&T|rs.iter().map(|&q|val(p,q)).sum::<f64>()/nr.max(1) as f64;
        refv[0]=mean(&e);refv[1]=if sf{refv[0]}else{mean(&f)};
        if let Some(x)=&x{refv[2]=if sx{refv[0]}else if same(&f,x){refv[1]}else{mean(x)}}else{refv[2]=refv[0]}
    }else{}
    vote_weighted::fast_cache_adopt(old);
    WIDE_STAT.with(|x|x.set(st.0));FIRE_STAT.with(|x|x.set(st.1));ACT_STAT.with(|x|x.set(st.2));
    bot_sim::move_rules::set_counts(keep.0);bot_sim::attack_rules::set_counts(keep.1);bot_sim::game_rules::set_counts(keep.2);
    if let Some(fl)=shadow_log(){
        let (g,rd)=GAME.with(|x|x.borrow().clone());
        let line=format!("{{\"k\":\"{kind}\",\"g\":\"{g}\",\"rd\":{rd},\"t\":{team},\"te\":{te:.4},\"tf\":{tf:.4},\"tx\":{tx:.4},\"sf\":{},\"sx\":{},\"nr\":{nr},\"ve\":{:.5},\"vf\":{:.5},\"vx\":{:.5}}}\n",
            u8::from(sf),u8::from(sx),refv[0],refv[1],refv[2]);
        io::Write::write_all(&mut *fl.lock().unwrap(),line.as_bytes()).unwrap();
    }
    e
}
fn shadow_choose(s:&PublicState,seed:u64,legal:&[MoveCandidate])->MoveCandidate{
    let team=s.team();
    shadow_search("move",s,team,seed,&|sd|wide_choose(s,sd,legal,10),&|a,b|a==b,
        &|m,q|{let w=wide_cfg();playout_leaf(s,*m,q,&w.mc,team,Some(w))})
}
fn shadow_joint(s:&PublicState,seed:u64)->(usize,MoveCandidate){
    let team=s.team();
    shadow_search("act",s,team,seed,&|sd|wide_joint(s,sd,10),&|a,b|a==b,
        &|x,q|{let w=wide_cfg();let mut su=s.clone();su.set_actor(x.0);playout_leaf(&su,x.1,q,&w.mc,team,Some(w))})
}
fn fire_pick(c:Vec<Vec<WeaponDeclaration>>,s:&PublicState,team:u8,seed:u64)->Vec<WeaponDeclaration>{
    if c.len()>1&&shadow_on()&&!council_on(){
        return shadow_search("fire",s,team,seed,&|sd|fire_pick_raw(c.clone(),s,team,sd),&|a,b|volley_key(&s.mechs,a)==volley_key(&s.mechs,b),
            &|v,q|playout_fire(s,v,q,&fire_cfg().mc,team));
    }
    fire_pick_raw(c,s,team,seed)
}
fn fire_pick_raw(mut c:Vec<Vec<WeaponDeclaration>>,s:&PublicState,team:u8,seed:u64)->Vec<WeaponDeclaration>{
    vote_weighted::fast_cache_clear();
    let fc=fire_cfg();let fm=fire_playout_cfg(&fc.mc);
    if c.len()<=1{return c.swap_remove(0)}
    let mut base=Rng::new(seed^0x6157_5F1E^u64::from(team));
    let seeds:Vec<u64>=(0..fm.r).map(|_|base.next_u64()).collect();
    let r=seeds.len();let flat=parallel_map(c.len()*r,&s.board,|x|playout_fire(s,&c[x/r],seeds[x%r],&fm,team));
    let vals:Vec<f64>=(0..c.len()).map(|ci|flat[ci*r..(ci+1)*r].iter().copied().sum::<f64>()/f64::from(fm.r)).collect();
    let best=(1..vals.len()).fold(0,|b,k|if vals[k]>vals[b]{k}else{b});
    let pick=if vals[best]>vals[0]+fc.margin{best}else{0};
    FIRE_STAT.with(|x|{let (n,o)=x.get();x.set((n+1,o+u32::from(pick!=0)))});
    c.swap_remove(pick)
}
// Movement search. Candidates: the vote's finalists, its 2-ply top BOT_SEARCH_CANDIDATES and some diverse extras,
// distinct by end hex and facing. BOT_SEARCH_BUDGET playouts by successive halving with common random numbers; the
// vote's pick is never eliminated. A leaf at BOT_SEARCH_ROUNDS rounds scores its outcome, or `wide_leaf` if unresolved.
thread_local!{static WIDE_STAT:std::cell::Cell<(u32,u32)>=std::cell::Cell::new((0,0));}
struct SearchConfig{k:usize,extra:bool,fresh:bool,budget:u32,leaf:u8,margin:f64,w_dmg:f64,w_heat:f64,mc:PlayoutConfig,pol:u8}
fn wide_cfg()->&'static SearchConfig{
    static C:std::sync::OnceLock<SearchConfig>=std::sync::OnceLock::new();
    C.get_or_init(||{
        let m=playout_cfg();let f=|k:&str,d:f64|env::var(k).ok().and_then(|v|v.parse().ok()).unwrap_or(d);
        SearchConfig{k:env_u32("BOT_SEARCH_CANDIDATES",12) as usize,extra:env_u32("BOT_SEARCH_EXTRA",1)==1,fresh:env_u32("BOT_SEARCH_FRESH",1)==1,budget:env_u32("BOT_SEARCH_BUDGET",96),leaf:env_u32("BOT_SEARCH_LEAF",1) as u8,
           margin:f("BOT_SEARCH_MARGIN",0.0),w_dmg:f("BOT_SEARCH_DAMAGE",0.5),w_heat:f("BOT_SEARCH_HEAT",0.1),
           mc:PlayoutConfig{r:0,d:env_u32("BOT_SEARCH_ROUNDS",m.d),policy:m.policy,extra:0,margin:0.0,fire:m.fire},pol:env_u32("BOT_SEARCH_OWN_MODEL",0) as u8}
    })
}
mod vote_plain_ranked{
    include!("vote_plain.rs");
    fn base_cfg()->String{String::new()}
    include!("vote_ranking.rs");
}
/// The weighted vote: Queen's planner with other weights, from BOT_VOTE_WEIGHTS if set.
const DEFAULT_VOTE_WEIGHTS:&str="w.out_unmoved=0.6,w.rshot_unmoved=0";
/// The weighted vote's judges when BOT_VOTE_JUDGES is unset (0 = three equal judges).
const DEFAULT_VOTE_JUDGES:u8=0;
mod vote_weighted{
    include!("vote_weighted.rs");
    pub(crate) use fast::RANK_LOG;
    fn base_cfg()->String{std::env::var("BOT_VOTE_WEIGHTS").unwrap_or_else(|_|DEFAULT_VOTE_WEIGHTS.into())}
    include!("vote_ranking.rs");
    /// evaluate_move terms for move `id` under the extra keys `extra`: 1-ply, and 2-ply with the predicted reply of the
    /// most dangerous unmoved enemy.
    pub fn terms(s:&PublicState,seed:u64,id:usize,extra:&str)->Vec<[f32;13]>{
        let mut d=Decision::new(s,seed,true);
        if d.legal.len()<=1{return vec![]}
        d.cfg=fast::PlannerConfig::parse(&format!("roll=3,{extra}")).unwrap();d.cfg.memo.get_mut().enable(&s.mechs);
        fast::RECORDED_TERMS.with(|v|v.borrow_mut().clear());fast::RECORD_CALLS.with(|r|r.set(2));
        d.control(Some(id));
        fast::RECORD_CALLS.with(|r|r.set(0));
        fast::RECORDED_TERMS.with(|v|v.borrow_mut().drain(..).collect())
    }
}
mod contact{
    include!("contact.rs");
}
mod muse_input;
mod audit{
    include!("audit.rs");
}
mod pair_judge;
mod position_score{
    include!("position_score.rs");
}
mod round_limit;
mod victory;
mod deploy{
    include!("deploy.rs");
}
mod spatial_proposer{
    include!("spatial_proposer.rs");
}
mod spatial_eval{
    include!("spatial_eval.rs");
}
mod vote_spatial{
    include!("vote_spatial.rs");
    fn base_cfg()->String{std::env::var("BOT_VOTE_WEIGHTS").unwrap_or_else(|_|DEFAULT_VOTE_WEIGHTS.into())}
}
/// Value of an unresolved leaf for `team`, in [-0.95, 0.95]: material M + BOT_SEARCH_DAMAGE * T. M weighs each unit by
/// BV, armour, structure, mobility, posture and carried heat; T is the difference in next-turn expected damage over
/// remaining points.
/// BOT_POSITION_SCORE puts a score of `position_score` in its place.
fn wide_leaf(s:&PublicState,team:u8,w:&SearchConfig)->f64{
    if let Some(clock) = round_limit::current() {
        if search_plan::plan().limit != 0 {
            if let Some(value) = position_score::at_limit(s, team, clock) { return value; }
        }
    }
    let net = search_plan::network();
    if net != search_plan::Network::Off {
        return position_score::score_with(s, team, net);
    }
    match position_score::kind(){
        1=>position_score::score_with(s,team,net),
        5=>pair_judge::score(s,team),
        2=>(position_score::LEAF_SCALE*shipped_leaf(s,team,w)).tanh(),
        3=>{let z=position_score::log_odds(s)/2.0;let z=if team==0{z}else{-z};(0.5*(z+position_score::LEAF_SCALE*shipped_leaf(s,team,w))).tanh()}
        4=>{let z=position_score::log_odds(s)/6.0;(if team==0{z}else{-z}).clamp(-1.0,1.0)}
        _=>shipped_leaf(s,team,w),
    }
}
fn shipped_leaf(s:&PublicState,team:u8,w:&SearchConfig)->f64{
    let mut v=[0f64;2];let mut hp=[0f64;2];let mut ed=[0f64;2];
    for (i,m) in s.mechs.iter().enumerate().filter(|(_,m)|m.alive){
        let fr=|a:&[u8],b:&[u8]|{let x:u32=a.iter().map(|&x|u32::from(x)).sum();let y:u32=b.iter().map(|&x|u32::from(x)).sum();f64::from(x)/f64::from(y.max(1))};
        let mut mult=if m.is_immobile(){0.5}else{1.0};
        if m.prone{mult*=0.85}
        mult*=1.0-w.w_heat*((f64::from(m.heat)-4.0).max(0.0)/16.0).min(1.0);
        let t=m.team as usize;
        v[t]+=f64::from(m.bv)*(0.4*fr(&m.armor,&m.max_armor)+0.6*fr(&m.internal,&m.max_internal))*mult;
        hp[t]+=f64::from(m.total_armor())+m.internal.iter().map(|&x|f64::from(x)).sum::<f64>();
        if !m.shutdown&&!m.pilot_unconscious{
            ed[t]+=s.mechs.iter().enumerate().filter(|(_,e)|e.alive&&e.team!=m.team)
                .map(|(j,_)|f64::from(volley(&s.board,&s.mechs,i,j).0)).fold(0.0,f64::max);
        }
    }
    let (a,b)=(team as usize,1-team as usize);
    let mat=(v[a]-v[b])/(v[0]+v[1]).max(1.0);
    let thr=(ed[a]/hp[b].max(1.0)).min(1.0)-(ed[b]/hp[a].max(1.0)).min(1.0);
    (mat+w.w_dmg*thr).clamp(-0.95,0.95)
}
/// Extra candidates (indices into legal): cover, range bands, rear-arc safety.
fn wide_extras(s:&PublicState,legal:&[MoveCandidate])->Vec<(usize,&'static str)>{
    move_extras(s, legal, true, search_plan::SHIPPED)
}

mod approach;

fn move_extras(s: &PublicState, legal: &[MoveCandidate], ordinary: bool, plan: search_plan::Plan) -> Vec<(usize, &'static str)> {
    let me=&s.mechs[s.actor()];
    let enemies:Vec<&Mech>=s.mechs.iter().filter(|e|e.alive&&e.team!=me.team).collect();
    if enemies.is_empty(){return vec![]}
    let ok:Vec<usize>=(0..legal.len()).filter(|&i|!legal[i].end_prone).collect();
    // All candidates see the same units and spotters. Keep both directions
    // of each sight line for this actor, just as in bot::choose_move.
    let mut sight = bot_sim::bot::LosCache::new(s.board.hexes.len(), s.mechs.len());
    let mut hyp = *me;
    let mut spots = [None; bot_sim::mech::MOST_UNITS];
    for (i, e) in s.mechs.iter().enumerate().take(spots.len()) {
        if e.alive && e.team != me.team {
            spots[i] = bot_sim::combat::find_indirect_spotter_mod(&s.board, &s.mechs, s.actor(), i);
        }
    }
    let mut ps = vec![0.; legal.len()];
    let salvo = vote_weighted::quick_salvos(s);
    for &i in &ok {
        ps[i] = bot_sim::bot::score_with_salvos(
            &s.board, &s.mechs, s.actor(), &legal[i], &mut hyp, &mut sight, &spots, &salvo);
        #[cfg(feature="check_hits")]
        assert_eq!(ps[i].to_bits(), bot_sim::bot::score_move_candidate(
            &s.board, &s.mechs, s.actor(), &legal[i]).to_bits());
    }
    let best=|f:&dyn Fn(usize)->Option<i32>|->Option<usize>{
        ok.iter().filter_map(|&i|f(i).map(|k|(k,ps[i],i))).max_by(|a,b|a.0.cmp(&b.0).then(a.1.partial_cmp(&b.1).unwrap())).map(|x|x.2)
    };
    // Cover and range are independent of facing, route and movement mode.
    let mut geometry = vec![None; s.board.hexes.len()];
    for &i in &ok {
        let dest = legal[i].dest;
        geometry[s.board.index(dest)].get_or_insert_with(|| {
            let mut cover = 0;
            let mut near = i32::MAX;
            for (j, e) in s.mechs.iter().enumerate().filter(|(_, e)| e.alive && e.team != me.team) {
                let mut at = *me;
                at.pos = dest;
                at.prone = false;
                if s.board.has_bld() { at.x6_mut().stand = legal[i].x6().stand; }
                let l = sight.unit_in(&s.board, &at, j, e);
                cover += if l.has_los { l.modifier } else { 4 };
                near = near.min(dest.distance(e.pos) as i32);
            }
            (cover, near)
        });
    }
    let at = |i: usize| geometry[s.board.index(legal[i].dest)].unwrap();
    let mut out=vec![];
    if !ordinary { return approach::offers(s, legal, &ok, &ps, &|i| at(i).1, plan); }
    out.extend(best(&|i|Some(at(i).0)).map(|i|(i,"cover")));
    for (lo,hi,tag) in [(0,3,"band0_3"),(4,6,"band4_6"),(7,9,"band7_9"),(10,99,"band10")]{
        out.extend(best(&|i|(lo..=hi).contains(&at(i).1).then_some(0)).map(|i|(i,tag)));
    }
    // fewest enemies in the rear arc
    out.extend(best(&|i|Some(-(enemies.iter().filter(|e|matches!(bot_sim::los::hit_arc(legal[i].dest,legal[i].facing,e.pos),bot_sim::los::Arc::Rear)).count() as i32))).map(|i|(i,"rear")));
    if plan.flank || plan.arcguard || plan.brawl {
        out.extend(approach::offers(s, legal, &ok, &ps, &|i| at(i).1, plan));
    }
    out
}
/// Search over the finalists of `base_role`: 10 = the weighted vote, else the plain vote.
fn wide_choose(s:&PublicState,seed:u64,legal:&[MoveCandidate],base_role:u8)->MoveCandidate{
    vote_weighted::fast_cache_clear();
    let w=cur_wide();
    let (cpick,ballot)=if base_role==10{let r=vote_weighted::choose(s,seed,true);(r.path.0,r.ballot)}else{let r=vote_plain::choose(s,seed,true);(r.path.0,r.ballot)};
    let Some(b)=ballot else{return cpick};
    let mut ids=vec![b.winner];
    let add=|ids:&mut Vec<usize>,i:usize|{if !ids.iter().any(|&j|legal[j].same_end(&legal[i])){ids.push(i)}};
    for &i in &b.ids{add(&mut ids,i)}
    let rk=if base_role==10{vote_weighted::ranked(s,seed,w.k)}else{vote_plain_ranked::ranked(s,seed,w.k)};
    for &i in &rk{if ids.len()>=w.k.max(b.ids.len()){break} add(&mut ids,i)}
    let ex=if w.extra{wide_extras(s,legal)}else{vec![]};
    for &(i,_) in &ex{add(&mut ids,i)}
    if ids.len()<=1{return legal[b.winner]}
    let team=s.team();
    let mut base=Rng::new(seed^0x6157_5900);let mut seeds:Vec<u64>=vec![];
    let n=ids.len();
    let rounds=(usize::BITS-(n-1).leading_zeros()).max(1) as u32;   // ceil(log2 n)
    let per_round=(w.budget/rounds).max(1);
    let mut sum=vec![0f64;n];let mut cnt=0u32;
    let mut last=vec![0f64;n];let mut nlast=0u32;
    let mut alive:Vec<usize>=(0..n).collect();
    for ri in 0..rounds{
        let per=(per_round/alive.len() as u32).max(1);let wm=round_playout_cfg(&w.mc,alive.len()<=2||ri+1==rounds);
        while seeds.len()<(cnt+per) as usize{seeds.push(base.next_u64())}
        let pn=per as usize;let flat=parallel_map(alive.len()*pn,&s.board,|x|playout_leaf(s,legal[ids[alive[x/pn]]],seeds[cnt as usize+x%pn],&wm,team,Some(w)));
        for (ai,&a) in alive.iter().enumerate(){
            last[a]=0.0;
            for v in flat[ai*pn..(ai+1)*pn].iter().copied(){sum[a]+=v;last[a]+=v}
        }
        cnt+=per;nlast=per;
        if alive.len()<=2{break}
        alive.sort_by(|&x,&y|sum[y].partial_cmp(&sum[x]).unwrap().then(x.cmp(&y)));
        alive.truncate(alive.len().div_ceil(2));
        if !alive.contains(&0){alive.pop();alive.push(0)}
    }
    // Index 0 is the vote's pick. With BOT_SEARCH_FRESH=1 the challenger is compared with it on the final round's seeds
    // only, which did not select it.
    let best=alive.iter().copied().fold(0,|bi,a|if sum[a]>sum[bi]{a}else{bi});
    let (v,k)=if w.fresh&&alive.len()<=2{(&last,nlast)}else{(&sum,cnt)};
    let pick=if best!=0&&v[best]/f64::from(k)>v[0]/f64::from(k)+w.margin{best}else{0};
    WIDE_STAT.with(|x|{let (d,o)=x.get();x.set((d+1,o+u32::from(pick!=0)))});
    if search_log().is_some(){miss_log(s,seed,legal,&b,&rk,&ex,&ids,&sum,cnt,&last,nlast,&alive,best,pick,base_role)}
    legal[ids[pick]]
}
/// Expected damage of `m`'s working weapons at `dist` against a to-hit modifier of `more`: no arcs, no heat, as Princess's damage at a range.
fn reach_damage(m:&Mech,dist:i32,more:i32,pair:bot_sim::ecm6::EcmFlags)->f32{
    (0..m.num_weapons as usize).filter(|&w|m.weapon_ready(w)).filter_map(|w|{let t=m.weapons[w].wtype;let spec=t.spec();
        bot_sim::c3net6::range(t,dist,false,false,pair).map(|r|p2d6(i32::from(m.gunnery)+more+r+i32::from(spec.to_hit_mod))*t.expected_damage_on_hit_with_mod(dist,spec.cluster_mod.into()))}).sum()
}
/// Princess's way of counting an enemy that has not moved (docs/ideas/BOT_SURVEY.md, row 4): its fire, and ours at it, from the nearest hex
/// it can reach, at a quarter. The hex with the best exchange counted so, own best fire times 1.5 less all fire taken; then Pretender's best
/// standing move into that hex.
fn reach_move(s:&PublicState,legal:&[MoveCandidate])->Option<MoveCandidate>{
    let i=s.actor();let me=&s.mechs[i];
    let mut vacant=s.mechs.clone();vacant[i].alive=false;
    let foes:Vec<(&Mech,Vec<Coord>,bool)>=s.mechs.iter().enumerate().filter(|(_,e)|e.alive&&e.team!=me.team).map(|(k,e)|{
        let unmoved=s.order[1..].contains(&k);
        let mut reach=vec![e.pos];
        if unmoved{
            let mut moves=vec![];
            bot_sim::movement::with_scratch(|sc|bot_sim::movement::enumerate_moves(&s.board,&vacant,k,sc,&mut moves));
            let mut seen=std::collections::HashSet::from([e.pos]);
            for c in moves{if seen.insert(c.dest){reach.push(c.dest)}}
        }
        (e,reach,unmoved)}).collect();
    let plain=|m:&&MoveCandidate|!m.end_prone&&m.boost==0&&m.run_path.attack().is_none();
    let mut best:Option<(f32,Coord)>=None;
    let mut done=std::collections::HashSet::new();
    for m in legal.iter().filter(plain){
        if !done.insert(m.dest){continue}
        let (mut out,mut taken)=(0f32,0f32);
        for (e,reach,unmoved) in &foes{
            let closest = reach.iter().min_by_key(|c| c.distance(m.dest)).copied().unwrap_or(e.pos);
            let d = closest.distance(m.dest).max(1);
            let (incoming, outgoing) = if bot_sim::c3net6::linked(e) || bot_sim::c3net6::linked(me) {
                let mut moved = *me;
                moved.pos = m.dest;
                let mut other = **e;
                other.pos = closest;
                (bot_sim::ecm6::pair(&s.board, &s.mechs, &other, &moved),
                 bot_sim::ecm6::pair(&s.board, &s.mechs, &moved, &other))
            } else { (Default::default(), Default::default()) };
            if *unmoved{
                taken+=0.25*reach_damage(e,d,2+m.tmm(),incoming);
                out=out.max(0.25*reach_damage(me,d,3,outgoing));
            }else if compute_los(&s.board,e.pos,e.prone,m.dest,false).has_los{
                taken+=reach_damage(e,d,1+m.tmm(),incoming);
                out=out.max(reach_damage(me,d,1+MoveCandidate::tmm_for(e.move_mode,e.hexes_moved),outgoing));
            }
        }
        let v=1.5*out-taken;
        if best.map_or(true,|b|v>b.0){best=Some((v,m.dest))}
    }
    let hex=best?.1;
    let score=|m:&MoveCandidate|bot_sim::bot::score_move_candidate(&s.board,&s.mechs,i,m);
    legal.iter().filter(plain).filter(|m|m.dest==hex).max_by(|a,b|score(a).total_cmp(&score(b))).copied()
}
/// More candidates for the Mek on move, by kind (`search_plan::ADD_`), each with the audit's name for it. `first` is the Mek's first candidate.
fn added_moves(s:&PublicState,seed:u64,legal:&[MoveCandidate],kinds:u32,first:Option<MoveCandidate>,sights:Option<&contact::Sights>)->Vec<(MoveCandidate,u32)>{
    use search_plan::*;
    let i=s.actor();let me=&s.mechs[i];
    let mut out=vec![];
    if legal.is_empty(){return out}
    let plain=|m:&&MoveCandidate|!m.end_prone&&m.boost==0&&m.run_path.attack().is_none();
    let score=|m:&MoveCandidate|bot_sim::bot::score_move_candidate(&s.board,&s.mechs,i,m);
    if kinds&ADD_STAY!=0&&legal[0].dest==me.pos&&legal[0].facing==me.facing{out.push((legal[0],audit::STAY));}
    if kinds&ADD_TURN!=0{if let Some(f)=first{
        for m in legal.iter().filter(|m|m.dest==f.dest&&bot_sim::hex::facing_diff(m.facing,f.facing)==1&&m.end_prone==f.end_prone&&m.boost==0&&m.run_path.attack().is_none()){
            if !out.iter().any(|o:&(MoveCandidate,u32)|o.1==audit::TURN&&o.0.same_end(m)){out.push((*m,audit::TURN));}
        }
    }}
    if kinds&ADD_HERD!=0{
        let friends:Vec<Coord>=s.mechs.iter().enumerate().filter(|(k,m)|*k!=i&&m.alive&&m.team==me.team).map(|(_,m)|m.pos).collect();
        let far=|m:&MoveCandidate|friends.iter().map(|&c|m.dest.distance(c)).sum::<i32>();
        if !friends.is_empty(){if let Some(m)=legal.iter().filter(plain).min_by(|a,b|far(a).cmp(&far(b)).then(score(b).total_cmp(&score(a)))){out.push((*m,audit::HERD));}}
    }
    if kinds&ADD_EVADE!=0{if let Some(m)=legal.iter().filter(plain).max_by(|a,b|a.tmm().cmp(&b.tmm()).then(score(a).total_cmp(&score(b)))){out.push((*m,audit::EVADE));}}
    if kinds&ADD_QUEEN!=0{out.push((queen::choose(s,1,seed),audit::QUEEN1));}
    if kinds&ADD_PRETENDER!=0{out.push((pretender::choose(s),audit::PRET));}
    if kinds&ADD_SPATIAL!=0{for &k in &proposer::propose(s).finalists{out.push((legal[k],audit::FINAL));}}
    if kinds&(ADD_COVER|ADD_REAR|ADD_BANDS)!=0{
        for (k,tag) in wide_extras(s,legal){
            let bit=audit::extra_bit(tag);
            if (bit==audit::COVER&&kinds&ADD_COVER!=0)||(bit==audit::REAR&&kinds&ADD_REAR!=0)||(bit!=audit::COVER&&bit!=audit::REAR&&kinds&ADD_BANDS!=0){out.push((legal[k],bit));}
        }
    }
    if kinds&ADD_REACH!=0{if let Some(m)=reach_move(s,legal){out.push((m,audit::REACH));}}
    if kinds&ADD_WAY!=0{if let Some(sights)=sights{if let Some(m)=contact::Way::new(sights,s,i).best(legal){out.push((*m,audit::CONTACT));}}}
    out
}
/// The vote's offers of a unit, for the audit.
fn audit_ballot(s:&PublicState,legal:&[MoveCandidate],b:&policy::Ballot){
    if !audit::on(){return}
    let u=s.actor();
    audit::offer(u,&legal[b.winner],audit::WIN,0);
    for (k,bit) in [audit::PRET,audit::HELD,audit::SPAT].into_iter().enumerate(){audit::offer(u,&legal[b.picks[k]],bit,0);}
    for &i in &b.ids{if !b.picks.contains(&i){audit::offer(u,&legal[i],audit::PLAIN,0);}}
}
/// Candidates of one unit for the joint search: the vote's winner, its other finalists, its 2-ply ranking; at most
/// `k`, distinct by end hex and facing.
fn wide_ids(s:&PublicState,seed:u64,legal:&[MoveCandidate],base_role:u8,k:usize)->Vec<MoveCandidate>{
    let (cpick,ballot)=if base_role==10{let r=vote_weighted::choose_menu(s,seed,true,legal.to_vec());(r.path.0,r.ballot)}else{let r=vote_plain::choose(s,seed,true);(r.path.0,r.ballot)};
    ranked_ids(s,seed,legal,base_role,k,cpick,ballot)
}
fn ranked_ids(s:&PublicState,seed:u64,legal:&[MoveCandidate],base_role:u8,k:usize,
              cpick:MoveCandidate,ballot:Option<policy::Ballot>)->Vec<MoveCandidate>{
    let Some(b)=ballot else{return vec![cpick]};
    audit_ballot(s,legal,&b);
    let mut ids=vec![b.winner];
    let add=|ids:&mut Vec<usize>,i:usize|{if !ids.iter().any(|&j|legal[j].same_end(&legal[i])){ids.push(i)}};
    for &i in &b.ids{if ids.len()>=k{break} add(&mut ids,i)}
    if ids.len()<k{
        let lap=audit::lap();
        let rk=if base_role==10{vote_weighted::ranked_menu(s,seed,k,legal)}else{vote_plain_ranked::ranked(s,seed,k)};
        audit::add(4,lap);
        for (place,&i) in rk.iter().enumerate(){audit::offer(s.actor(),&legal[i],audit::RANK,place);}
        for &i in &rk{if ids.len()>=k{break} add(&mut ids,i)}
    }else if audit::on()&&base_role==10{
        // The ranking was not asked: it is, for the record only, to tell which of the vote's offers it would have made too.
        let rk={let _own=audit::own();vote_weighted::ranked(s,seed,k)};
        for (place,&i) in rk.iter().enumerate(){audit::offer(s.actor(),&legal[i],audit::RANK,place);}
    }
    ids.into_iter().map(|i|legal[i]).collect()
}
/// Search over (unit, move). Entry 0 is the default unit with the vote's pick; it is never eliminated and is
/// overridden only by BOT_SEARCH_MARGIN on fresh seeds.
fn wide_joint(s:&PublicState,seed:u64,base_role:u8)->(usize,MoveCandidate){
    vote_weighted::fast_cache_clear();
    let w=cur_wide();
    let pool=s.eligible();
    let first=s.pick(move_planner::activation_rule(base_role));
    let mut units=vec![first];units.extend(pool.iter().copied().filter(|&u|u!=first));
    let per=w.k.div_ceil(units.len()).max(3);
    let mut states:Vec<PublicState>=vec![];let mut cand:Vec<(usize,MoveCandidate)>=vec![];
    for (k,&u) in units.iter().enumerate(){
        let mut su=s.clone();su.set_actor(u);
        let legal=su.legal();
        let ids=if k>0&&council_on()&&council_cfg().cheap_others{cheap_candidates(&su,seed,&legal,per)}else{wide_ids(&su,seed,&legal,base_role,per)};
        for m in ids{cand.push((k,m))}
        states.push(su);
    }
    let team=s.team();
    let n=cand.len();
    if n<=1{return (units[cand[0].0],cand[0].1)}
    let mut base=Rng::new(seed^0x6157_5900);let mut seeds:Vec<u64>=vec![];
    let rounds=(usize::BITS-(n-1).leading_zeros()).max(1) as u32;
    let per_round=(w.budget/rounds).max(1);
    let mut sum=vec![0f64;n];let mut cnt=0u32;
    let mut last=vec![0f64;n];let mut nlast=0u32;
    let mut alive:Vec<usize>=(0..n).collect();
    for ri in 0..rounds{
        let per=(per_round/alive.len() as u32).max(1);let wm=round_playout_cfg(&w.mc,alive.len()<=2||ri+1==rounds);
        while seeds.len()<(cnt+per) as usize{seeds.push(base.next_u64())}
        let pn=per as usize;let flat=parallel_map(alive.len()*pn,&s.board,|x|playout_leaf(&states[cand[alive[x/pn]].0],cand[alive[x/pn]].1,seeds[cnt as usize+x%pn],&wm,team,Some(w)));
        for (ai,&a) in alive.iter().enumerate(){
            last[a]=0.0;
            for v in flat[ai*pn..(ai+1)*pn].iter().copied(){sum[a]+=v;last[a]+=v}
        }
        cnt+=per;nlast=per;
        if alive.len()<=2{break}
        alive.sort_by(|&x,&y|sum[y].partial_cmp(&sum[x]).unwrap().then(x.cmp(&y)));
        alive.truncate(alive.len().div_ceil(2));
        if !alive.contains(&0){alive.pop();alive.push(0)}
    }
    let best=alive.iter().copied().fold(0,|bi,a|if sum[a]>sum[bi]{a}else{bi});
    let (v,k)=if w.fresh&&alive.len()<=2{(&last,nlast)}else{(&sum,cnt)};
    let pick=if best!=0&&v[best]/f64::from(k)>v[0]/f64::from(k)+w.margin{best}else{0};
    WIDE_STAT.with(|x|{let (d,o)=x.get();x.set((d+1,o+u32::from(pick!=0)))});
    ACT_STAT.with(|x|{let (d,o)=x.get();x.set((d+1,o+u32::from(cand[pick].0!=0)))});
    (units[cand[pick].0],cand[pick].1)
}
thread_local!{static ACT_STAT:std::cell::Cell<(u32,u32)>=std::cell::Cell::new((0,0));}
/// The activation decision of a model. The searches return the move too.
fn activate(s:&mut PublicState,role:u8,seed:u64)->Option<MoveCandidate>{
    assert_ne!(role,17,"use council_move::try_decide");
    if matches!(role,9|11|17) && !move_planner::activation_index() && s.eligible().len()>1 && !s.mechs[s.actor()].mid_move(){
        let (u,m)=if role==11&&shadow_on(){shadow_joint(s,seed)}
            else{let k=set_council(role==17);let r=wide_joint(s,seed,if role==11||role==17{10}else{0});set_council(k);r};
        s.set_actor(u);
        return Some(m)
    }
    s.activate(move_planner::activation_rule(if role==17{11}else{role}));
    None
}
// Decision log of the search: with BOT_SEARCH_LOG=<dir>, one JSON line per decision.
thread_local!{static GAME:std::cell::RefCell<(String,u32)>=std::cell::RefCell::new((String::new(),0));}
fn search_log()->Option<&'static std::sync::Mutex<fs::File>>{
    static L:std::sync::OnceLock<Option<std::sync::Mutex<fs::File>>>=std::sync::OnceLock::new();
    L.get_or_init(||env::var("BOT_SEARCH_LOG").ok().filter(|d|!d.is_empty()).map(|d|{fs::create_dir_all(&d).unwrap();
        std::sync::Mutex::new(fs::OpenOptions::new().create(true).append(true)
            .open(PathBuf::from(d).join(format!("{}.jsonl",std::process::id()))).unwrap())})).as_ref()
}
fn hp(m:&Mech)->f32{(m.armor.iter().map(|&x|u32::from(x)).sum::<u32>()+m.internal.iter().map(|&x|u32::from(x)).sum::<u32>()) as f32}
/// Features of the position after the actor takes `c`.
const MOVE_FEATURES:[&str;36]=["out_sum","out_max","in_sum","in_max","in_unmoved","in_moved","in_rear","n_shoot_me","n_i_hit",
    "n_los","n_rear_exp","n_side_exp","n_rear_shot","n_pcover","cover_mod","min_e","d_focus","rng_frac","tmm","jump","run",
    "stat","hexes","mv_heat","heat_end","min_f","allies6","woods","elev_rel","adj","reach_n","kill_max","exch","out_unmoved","rshot_unmoved","rshot_moved"];
fn move_features(s:&PublicState,c:&MoveCandidate)->Vec<f32>{
    use bot_sim::los::{hit_arc,Arc};
    let a=s.actor();let me=s.mechs[a];let team=me.team;
    let mut mechs=s.mechs.clone();
    {let h=&mut mechs[a];bot_sim::bldhit6::put(h,(c.dest,c.x6().stand));h.facing=c.facing;h.move_mode=c.mode;h.hexes_moved=c.hexes_moved;h.moved_this_turn=true;
     h.movement_heat=c.heat;h.prone=if c.attempt_stand{false}else if c.end_prone{true}else{me.prone};h.torso_twist=0;}
    let hm=mechs[a];let focus=s.target(team);
    let mut f=[0f32;36];let (mut mine,mut dfoc,mut el,mut ne)=(99f32,-1f32,0f32,0f32);
    let maxr=(0..me.num_weapons as usize).filter(|&w|me.weapon_ready(w)).map(|w|me.reach(w)).max().unwrap_or(1).max(1) as f32;
    for j in 0..mechs.len(){
        let e=mechs[j];if j==a||!e.alive||e.team==team{continue}
        ne+=1.0;let d=c.dest.distance(e.pos) as f32;mine=mine.min(d);if focus==Some(j){dfoc=d}
        el+=f32::from(s.board.get(e.pos).elevation);
        let lin=bot_sim::los::unit_los(&s.board,&e,&hm);
        let (oe,_,_)=volley(&s.board,&mechs,a,j);let (ie,_,_)=volley(&s.board,&mechs,j,a);
        f[0]+=oe;f[1]=f[1].max(oe);f[2]+=ie;f[3]=f[3].max(ie);
        if e.moved_this_turn{f[5]+=ie}else{f[4]+=ie}
        if ie>0.0{f[7]+=1.0} if oe>0.0{f[8]+=1.0}
        if lin.has_los{f[9]+=1.0;f[14]+=lin.modifier as f32;if lin.partial_cover{f[13]+=1.0}}
        if lin.has_los&&d<=12.0{match hit_arc(c.dest,c.facing,e.pos){Arc::Rear=>{f[10]+=1.0;f[6]+=ie},Arc::Left|Arc::Right=>f[11]+=1.0,_=>{}}}
        if !e.moved_this_turn{f[33]+=oe}
        if oe>0.0&&matches!(hit_arc(e.pos,e.facing,c.dest),Arc::Rear){f[12]+=1.0;if e.moved_this_turn{f[35]+=1.0}else{f[34]+=1.0}}
        if d<=1.0{f[29]+=1.0}
        if !e.moved_this_turn&&!e.is_immobile()&&d<=f32::from(e.effective_run_mp().max(e.effective_jump_mp()))+1.0{f[30]+=1.0}
        f[31]=f[31].max(oe/hp(&e).max(1.0));
    }
    if f[9]>0.0{f[14]/=f[9]}
    f[15]=mine;f[16]=if dfoc>=0.0{dfoc}else{mine};f[17]=mine/maxr;
    f[18]=c.tmm() as f32;f[19]=f32::from(c.mode==MoveMode::Jump);f[20]=f32::from(c.mode==MoveMode::Run);
    f[21]=f32::from(c.dest==me.pos);f[22]=f32::from(c.hexes_moved);f[23]=f32::from(c.heat);
    f[24]=f32::from(me.heat)+f32::from(c.heat)+f32::from(me.engine_heat())-f32::from(me.base_cooling());
    let mut minf=99f32;
    for (j,m) in s.mechs.iter().enumerate(){if j!=a&&m.alive&&m.team==team{let d=c.dest.distance(m.pos) as f32;minf=minf.min(d);if d<=6.0{f[26]+=1.0}}}
    f[25]=minf.min(30.0);
    let h=s.board.get(c.dest);f[27]=f32::from(h.woods);
    f[28]=f32::from(h.elevation)-if ne>0.0{el/ne}else{0.0};
    f[32]=f[0]-f[2];
    f.to_vec()
}
#[allow(clippy::too_many_arguments)]
fn miss_log(s:&PublicState,seed:u64,legal:&[MoveCandidate],b:&policy::Ballot,rk:&[usize],ex:&[(usize,&'static str)],ids:&[usize],
        sum:&[f64],cnt:u32,last:&[f64],nlast:u32,alive:&[usize],best:usize,pick:usize,base_role:u8){
    let Some(file)=search_log() else{return};
    // The search's best survivor, or the best other one if that is the vote's own pick.
    let ch=if best!=0{best}else{match alive.iter().copied().filter(|&a|a!=0).max_by(|&x,&y|sum[x].partial_cmp(&sum[y]).unwrap()){Some(c)=>c,None=>return}};
    let same=|i:usize,j:usize|legal[i].dest==legal[j].dest&&legal[i].facing==legal[j].facing;
    let tags=|i:usize|->String{
        let mut t:Vec<String>=vec![];
        for (k,nm) in ["bP","bV","bM"].iter().enumerate(){if same(b.picks[k],i){t.push((*nm).into())}}
        if same(b.winner,i){t.push("bW".into())}
        if let Some(r)=rk.iter().position(|&j|same(j,i)){t.push(format!("r{}",r+1))}
        for (j,nm) in ex{if same(*j,i){t.push((*nm).into())}}
        format!("[{}]",t.iter().map(|x|format!("\"{x}\"")).collect::<Vec<_>>().join(","))
    };
    let (ci,xi)=(ids[0],ids[ch]);
    let mut u=b.ids.clone();if !u.contains(&xi){u.push(xi)}
    let (one,rows)=if base_role==10{vote_weighted::info(s,seed,&u)}else{vote_plain_ranked::info(s,seed,&u)};
    let rows_t:Vec<Vec<f64>>=(0..3).map(|r|rows.iter().map(|x|x[r]).collect()).collect();
    let offered=policy::decide(&u,&rows_t);
    let r2=if base_role==10{vote_weighted::ranked(s,seed,64)}else{vote_plain_ranked::ranked(s,seed,64)};
    let mv=|i:usize|->String{
        let k=u.iter().position(|&x|x==i).unwrap();
        let r1=one.iter().position(|x|x.1==i).map_or(-1,|p|p as i64+1);
        let o1=one.iter().find(|x|x.1==i).map_or(0.0,|x|x.0);
        let rr=r2.iter().position(|&j|j==i).map_or(-1,|p|p as i64+1);
        let fv=move_features(s,&legal[i]);
        let tv=vote_weighted::terms(s,seed,i,&if base_role==10{std::env::var("BOT_VOTE_WEIGHTS").unwrap_or_else(|_|DEFAULT_VOTE_WEIGHTS.into())}else{String::new()});
        let tj=tv.iter().map(|t|format!("[{}]",t.iter().map(|x|format!("{x:.3}")).collect::<Vec<_>>().join(","))).collect::<Vec<_>>().join(",");
        format!("{{\"tags\":{},\"p\":{:.4},\"q\":{:.4},\"r\":{:.4},\"one\":{:.4},\"r1\":{r1},\"r2\":{rr},\"t\":[{tj}],\"f\":[{}]}}",
            tags(i),rows[k][0],rows[k][1],rows[k][2],o1,fv.iter().map(|x|format!("{x:.3}")).collect::<Vec<_>>().join(","))
    };
    let a=s.actor();let team=s.team();
    let nf=s.mechs.iter().filter(|m|m.alive&&m.team==team).count();let ne=s.mechs.iter().filter(|m|m.alive&&m.team!=team).count();
    let mf=s.mechs.iter().filter(|m|m.alive&&m.team==team&&m.moved_this_turn).count();
    let me_=s.mechs.iter().filter(|m|m.alive&&m.team!=team&&m.moved_this_turn).count();
    let d0=s.mechs.iter().filter(|m|m.alive&&m.team!=team).map(|m|s.mechs[a].pos.distance(m.pos)).min().unwrap_or(0);
    let (g,rd)=GAME.with(|x|x.borrow().clone());
    let (c,k)=(f64::from(cnt),f64::from(nlast.max(1)));
    let line=format!("{{\"g\":\"{g}\",\"rd\":{rd},\"a\":{a},\"t\":{team},\"role\":{base_role},\"nl\":{},\"st\":{},\"nf\":{nf},\"ne\":{ne},\"mf\":{mf},\"me\":{me_},\"left\":{},\"d0\":{d0},\"hf\":{:.3},\"ov\":{},\"n\":{},\"pv\":[{:.4},{:.4},{:.4},{:.4}],\"offer\":{},\"c\":{},\"x\":{}}}\n",
        legal.len(),policy::classification(s),s.order.len()-1,s.mechs[a].health_frac(),pick!=0,ids.len(),
        sum[ch]/c,sum[0]/c,last[ch]/k,last[0]/k,offered==xi,mv(ci),mv(xi));
    io::Write::write_all(&mut *file.lock().unwrap(),line.as_bytes()).unwrap();
}
thread_local!{static GAME_VOID:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
/// FNV-1a of the trace and the final state.
thread_local!{static TRACE_HASH:std::cell::Cell<u64>=std::cell::Cell::new(0);}
fn fnv64(b:&[u8])->u64{b.iter().fold(0xcbf2_9ce4_8422_2325u64,|h,&x|(h^u64::from(x)).wrapping_mul(0x0000_0100_0000_01b3))}
/// Counts of declarations: [at an immobile primary target, with an aimed shot, with a head shot, with an Ultra AC,
/// with an Ultra AC at one shot].
thread_local!{static FIRE_COUNTS:std::cell::Cell<[u32;5]>=std::cell::Cell::new([0;5]);}
fn fire_stats(s:&PublicState,decl:&[WeaponDeclaration]){
    let mut v=FIRE_COUNTS.with(|x|x.get());
    for d in decl{
        let mask=d.weapon_mask|d.secondary_weapon_mask;
        if mask==0{continue}
        let a=&s.mechs[d.attacker_idx];
        let rapid=(0..a.num_weapons as usize).filter(|&w|mask&(1<<w)!=0&&bot_sim::combat::is_rapid_fire(&a.weapons[w].wtype.spec())).fold(0u32,|m,w|m|1<<w);
        v[0]+=u32::from(d.weapon_mask!=0&&s.mechs[d.target_idx].is_immobile());
        v[1]+=u32::from(d.aim.iter().any(|&l|l!=bot_sim::combat::AIM_NONE));
        v[2]+=u32::from(d.aim.iter().any(|&l|l as usize==bot_sim::mech::LOC_HD));
        v[3]+=u32::from(rapid!=0);
        v[4]+=u32::from(rapid&d.single_mask!=0);
    }
    FIRE_COUNTS.with(|x|x.set(v));
}
/// Policy for one movement decision. Model 3 asks an external program over stdin/stdout.
fn decide(s:&PublicState,role:u8,seed:u64,legal:&[MoveCandidate],round:u32,io:&mut Option<(io::StdinLock,io::StdoutLock)>)->MoveCandidate{
    assert_ne!(role,17,"use council_move::try_decide");
    match role{
        0=>vote_plain::choose(s,seed,true).path.0,
        1=>pretender::choose(s),
        2=>queen::choose(s,0,seed),
        4=>playout_choose(s,seed,legal),
        5=>breaker(s,seed,legal),
        7=>playout_choose(s,seed,legal),
        9=>wide_choose(s,seed,legal,0),
        10=>vote_weighted::choose(s,seed,true).path.0,
        11=>if shadow_on(){shadow_choose(s,seed,legal)}else{wide_choose(s,seed,legal,10)},
        17=>{let k=set_council(true);let m=wide_choose(s,seed,legal,10);set_council(k);m},
        12=>queen::choose(s,1,seed),
        13=>queen::choose(s,2,seed),
        14=>vote_spatial::spatial_choose(s,seed),
        15=>vote_spatial::choose(s,seed,true).path.0,
        8=>vote_plain::choose(s,seed,true).path.0,
        3=>{
            if legal.len()==1{return legal[0]}
            let (inp,out)=io.as_mut().unwrap();
            let mut b=vec![];record(&mut b,s,legal,-1,3,round,3);
            out.write_all(&1u32.to_le_bytes()).unwrap();out.write_all(&(b.len() as u32).to_le_bytes()).unwrap();
            out.write_all(&b).unwrap();out.flush().unwrap();
            let mut r=[0u8;4];io::Read::read_exact(inp,&mut r).unwrap();
            legal[u32::from_le_bytes(r) as usize]
        }
        _=>unreachable!()
    }
}

// Fire decision of Council. The caller validates and captures the public state once before calling.
pub mod council_fire {
    use super::*;
    use bot_sim::{alternating_turns, combat::WeaponDeclaration as Shot, equipment_rules::BinPolicy, phase_history};

    pub struct Scores {
        pub candidates: Vec<Vec<Shot>>,
        pub seeds: Vec<u64>,
        pub flat: Vec<f64>,
        pub means: Vec<f64>,
        pub pick: usize,
        pub margin: f64,
    }

    pub struct Decision {
        pub prefix: phase_history::Prefix,
        pub ordinal: usize,
        pub team: u8,
        pub pool: Vec<usize>,
        pub actor: usize,
        pub proposal: Shot,
        pub plan: Vec<Shot>,
        pub scores: Option<Scores>,
        pub invalid_proposals: usize,
        pub invalid_model_orders: usize,
    }

    impl Decision {
        // A WF line has no identity, bins or completed labels.
        pub fn wf_line(&self) -> Option<String> {
            let scores = self.scores.as_ref()?;
            if scores.seeds.is_empty() {
                return None;
            }
            fn fields(d: &Shot) -> String {
                format!(
                    "{},{},{},{:x},{},{:x},{:x},{}",
                    d.attacker_idx,
                    d.target_idx,
                    d.torso_twist,
                    d.weapon_mask,
                    d.secondary_target_idx.map_or(-1, |t| t as i64),
                    d.secondary_weapon_mask,
                    d.single_mask,
                    d.aim[..bot_sim::mek_b_records::weapons()].iter().map(|b| format!("{b:02x}")).collect::<String>()
                )
            }
            let mut out = format!(
                "WF {} {} {} {} {}",
                self.team,
                scores.seeds.len(),
                scores.pick,
                scores.margin,
                scores.candidates.len()
            );
            for (volley, mean) in scores.candidates.iter().zip(&scores.means) {
                out.push_str(&format!(
                    " {mean:.6}={}",
                    volley.iter().map(fields).collect::<Vec<_>>().join(";")
                ));
            }
            Some(out)
        }
    }

    // For fire planning only. The bound input is kept separately for replay, recheck and the resolver.
    fn firing_state(s: &PublicState) -> Result<PublicState, &'static str> {
        if !s.order.is_empty() || s.focus.iter().flatten().any(|&i| i >= s.mechs.len()) {
            return Err("invalid firing state");
        }
        Ok(PublicState {
            mechs: {
                phase_history::check_cd_state(&s.board, &s.mechs)?;
                phase_history::fire_view(&s.mechs)?
            },
            board: s.board.clone(),
            order: vec![],
            focus: s.focus,
        })
    }

    // A unit that attacks from the Movement Phase has no fire slot. Only an uncommitted hold is a placeholder.
    pub(super) fn pending_rows(s:&PublicState, mut proposed:Vec<Shot>) -> Result<Vec<Shot>, &'static str> {
        for d in &proposed {
            let a=s.mechs.get(d.attacker_idx).ok_or("unknown firing actor")?;
            if a.charge.is_some() && (*d!=hold(d.attacker_idx) || alternating_turns::fire_turn_taker(a)) {
                return Err("unexpected displacement firing proposal");
            }
        }
        proposed.retain(|d|s.mechs[d.attacker_idx].charge.is_none());
        for d in &mut proposed {
            *d=bot_sim::area6::bot_proposal(&s.board,&s.mechs,*d);
            *d=phase_history::settled(&s.board,&s.mechs,*d);
        }
        Ok(proposed)
    }

    struct CouncilScope(bool);
    impl Drop for CouncilScope {
        fn drop(&mut self) {
            set_council(self.0);
        }
    }

    // Open proposals only; a committed shot is never edited. When mounts compete, offer every legal one-mount choice
    // with its original target and aim.
    pub fn alternatives(
        s: &PublicState,
        p: &phase_history::Prefix,
        d: Shot,
    ) -> Result<Vec<Shot>, &'static str> {
        let view = firing_state(s)?;
        phase_history::with_prefix(&view.board, p, || {
            let actor = view.mechs.get(d.attacker_idx).ok_or("unknown actor")?;
            if actor.team == p.observer() {
                phase_history::check_planning(&view.board, &view.mechs, p)?;
            } else {
                phase_history::check_model_planning(&view.board, &view.mechs, p)?;
            }
            projected_options(&view, p, d)
        })
    }

    fn projected_options(
        s: &PublicState,
        p: &phase_history::Prefix,
        d: Shot,
    ) -> Result<Vec<Shot>, &'static str> {
        let i = d.attacker_idx;
        if p.declared().iter().any(|x| x.attacker_idx == i) {
            return Err("actor already committed");
        }
        let a = s.mechs.get(i).ok_or("unknown actor")?;
        phase_history::check_proposal(&s.mechs, &d)?;
        let d = bot_sim::area6::bot_proposal(&s.board, &s.mechs, d);
        let d = phase_history::settled(&s.board, &s.mechs, d);
        if phase_history::check_volley(a, &d, &[]).is_ok() {
            return Ok(vec![d]);
        }
        let mut out = vec![];
        for w in 0..a.num_weapons as usize {
            let bit = 1u32 << w;
            let target = if d.weapon_mask & bit != 0 {
                d.target_idx
            } else if d.secondary_weapon_mask & bit != 0 {
                d.secondary_target_idx.ok_or("missing secondary")?
            } else {
                continue;
            };
            let mut x = Shot {
                target_idx: target,
                weapon_mask: bit,
                torso_twist: d.torso_twist,
                single_mask: d.single_mask & bit,
                other_load: d.other_load.only(bit),
                ..hold(i)
            };
            x.aim[w] = d.aim[w];
            x.bin[w] = d.bin[w];
            x.set_posture(d.posture());
            x = phase_history::settled(&s.board, &s.mechs, x);
            if phase_history::check_volley(a, &x, &[]).is_err() {
                continue;
            }
            if !bot_sim::spotter_plan::indirect_volleys(&s.board, &s.mechs, &x).is_empty() {
                bot_sim::spotter_plan::set_named(&mut x, bot_sim::spotter_plan::named(&d));
            }
            phase_history::check_proposal(&s.mechs, &x)?;
            out.push(x);
        }
        Ok(out)
    }

    // For simultaneous conflicts, vary each unit around the best legal volley of the others, never a full cross
    // product.
    fn expand(
        s: &PublicState,
        p: &phase_history::Prefix,
        mut plan: Vec<Shot>,
        invalid: &mut usize,
    ) -> Result<Vec<Vec<Shot>>, &'static str> {
        let mut menus = vec![];
        for (j, d) in plan.iter_mut().enumerate() {
            if p.declared()
                .iter()
                .any(|x| x.attacker_idx == d.attacker_idx)
            {
                continue;
            }
            let options = projected_options(s, p, *d)?;
            if options.as_slice() == [*d] {
                continue;
            }
            if menus.is_empty() {
                *invalid += 1
            }
            if options.is_empty() {
                return Ok(vec![]);
            }
            *d = preferred(s, &options);
            menus.push((j, options));
        }
        let mut out = vec![plan.clone()];
        for (j, options) in menus {
            for d in options {
                if d != plan[j] {
                    let mut v = plan.clone();
                    v[j] = d;
                    out.push(v)
                }
            }
        }
        Ok(out)
    }

    fn preferred(s: &PublicState, options: &[Shot]) -> Shot {
        let value = |d: &Shot| alternating_turns::declaration_value(&s.board, &s.mechs, d);
        options.iter().copied().fold(
            options[0],
            |best, x| if value(&x) > value(&best) { x } else { best },
        )
    }

    // One slot per remaining public turn, including a modelled hold.
    fn forecast(s: &PublicState, prior: &[Shot], turns: &[u8], plan: &[Shot]) -> Vec<Shot> {
        let mut taken = prior.to_vec();
        for &team in turns {
            let pool = alternating_turns::fire_pool(&s.mechs, team, &taken);
            let i = alternating_turns::pick_next(&s.board, &s.mechs, plan, &pool);
            taken.push(
                plan.iter()
                    .find(|x| x.attacker_idx == i)
                    .copied()
                    .unwrap_or(hold(i)),
            );
        }
        taken.split_off(prior.len())
    }

    // Runs only on private copies inside the worker's observer scope.
    pub(super) fn through_physical(
        s: &mut PublicState,
        prefix: &phase_history::Prefix,
        pending: &[Shot],
        rng: &mut Rng,
    ) -> Result<Vec<bot_sim::combat::PhysicalDeclaration>, &'static str> {
        let loser = prefix.initiative_loser().ok_or("missing initiative")?;
        phase_history::check_cd_state(&s.board, &s.mechs)?;
        let volley = phase_history::resolve_first_phase(
            &mut s.board,
            &mut s.mechs,
            prefix,
            pending,
            [BinPolicy::Drain; 2],
            rng,
        );
        assert_eq!(volley.shots.len(), prefix.declared().len() + pending.len());
        if !volley.ignited.is_empty() || s.board.has_bld() {
            bot_sim::los::set_model_board(Some(&s.board));
        }
        ponder::check()?;
        bot_sim::combat::end_attack_phase(&mut s.mechs);
        steps6::before_physical(&s.board, &mut s.mechs, loser, &mut steps6::Shared);
        phase_history::physical_continuation(&mut s.board, &mut s.mechs, loser, rng)
    }

    fn value(s0: &PublicState, prefix: &phase_history::Prefix, pending: &[Shot], (seed, mode): (u64, Option<bot_sim::keyed_dice::Mode>)) -> Result<f64, &'static str> {
        let _dice = bot_sim::keyed_dice::Keyed::enter(mode);
        let team = prefix.observer();
        assert!(council_on() && council_model() == 1);
        phase_history::with_prefix(&s0.board, prefix, || {
            let mut s = s0.clone();
            let mut rng = Rng::new(seed);
            through_physical(&mut s, prefix, pending, &mut rng)?;
            ponder::check()?;
            let heads = bot_sim::keyed_dice::take_fatal_heads();
            let loser = prefix.initiative_loser().ok_or("missing initiative")?;
            steps6::end_round(&mut s.board, &mut s.mechs, loser, &mut steps6::Shared, &mut rng);
            ponder::check()?;
            s.mechs = phase_history::attack_view(&s.mechs)?;
            super::council_move::through_heads(s, &heads, |s| {
                if let Some(v) = crate::victory::score(&s, team) { return Ok(v); }
                Ok(match result(&s) {
                "north" => if team == 0 { 1.0 } else { -1.0 },
                "south" => if team == 1 { 1.0 } else { -1.0 },
                "draw" => 0.0,
                _ => wide_leaf(&s, team, wide_cfg()),
                })
            })
        })
    }

    // Values stay unrounded and in menu order, including candidates that lead to the same shot.
    fn search(
        s: &PublicState,
        authenticated: &PublicState,
        prefix: &phase_history::Prefix,
        turns: &[u8],
        seed: u64,
        mut pass: ponder::Pass,
        finished: &mut Option<Vec<Shot>>,
    ) -> Result<(Scores, usize, usize), &'static str> {
        let team = prefix.observer();
        let made = prefix.declared();
        let mut sv = s.clone();
        sv.board.mines.restrict(team);
        sv.mechs = alternating_turns::view(&s.board, &s.mechs, made, team).0;
        sv.focus = std::array::from_fn(|k| s.focus[k].filter(|&f| sv.mechs[f].alive));
        let mut seen = vec![];
        let mut invalid = 0;
        let mut candidates = vec![];
        let all = audit::lap();
        let mut kinds: Vec<Vec<&'static str>> = vec![];
        let proposals = fire_candidates(&sv, team);
        ponder::check()?;
        for proposal in proposals {
            ponder::check()?;
            let named = if audit::on() { audit::volley_kinds(&format!("{:?}", volley_key(&sv.mechs, &proposal))) } else { vec![] };
            let proposal = pending_rows(s, proposal)?;
            for v in expand(s, prefix, alternating_turns::merge(&proposal, made), &mut invalid)? {
                let key = volley_key(&s.mechs, &v);
                if audit::on() {
                    match seen.iter().position(|k| *k == key) {
                        Some(at) => for k in &named { if !kinds[at].contains(k) { kinds[at].push(k); } },
                        None => kinds.push(named.clone()),
                    }
                }
                if !seen.contains(&key) {
                    seen.push(key);
                    if finished.is_none() && bot_sim::stability() { *finished = Some(v.clone()); }
                    candidates.push(v)
                }
            }
        }
        vote_weighted::fast_cache_clear();
        let fc = fire_cfg();
        let fm = fire_playout_cfg(&fc.mc);
        let margin = search_plan::plan().margin.unwrap_or(fc.margin);
        assert!(council_model() == 1 && council_cfg().fire_leaf && fm.d == 1 && fm.r > 0 && margin.is_finite());
        if candidates.is_empty() {
            return Err("no representable firing proposal");
        }
        if candidates.len() == 1 {
            if audit::on() { audit::write(&format!("{{\"kind\":\"fire\",\"at\":\"{}\",\"team\":{team},\"n\":1}}", audit::place())); }
            return Ok((
                Scores {
                    candidates,
                    seeds: vec![],
                    flat: vec![],
                    means: vec![],
                    pick: 0,
                    margin,
                },
                invalid,
                0,
            ));
        }
        let plan = search_plan::plan();
        let seed = if plan.redice { decision_dice::refresh(seed, s, prefix) } else { seed };
        let mut base = Rng::new(seed ^ 0x6157_5F1E ^ u64::from(team));
        let count = if plan.deep > 0 { plan.deep } else { fm.r };
        let seeds: Vec<_> = (0..count).map(|_| base.next_u64()).collect();
        let r = seeds.len();
        if wide_cfg().pol != 11 || seeds.iter().any(|&q| opp_model(q) != 11) {
            return Err("Council needs its own opponent model");
        }
        // The model's volley depends on the public state only, not on the simulation seed.
        let model = if turns.contains(&(1 - team)) {
            phase_history::check_model_planning(&s.board, &s.mechs, prefix)?;
            // A model of a blind opponent must not react to our accepted fire.
            let _empty = alternating_turns::blind::on().then(alternating_turns::blind::empty_history);
            pending_rows(s, playout_volley(s, 1 - team, team, 11, 11, &fm))?
        } else {
            Vec::new()
        };
        let mut invalid_model = 0;
        let mut pending = vec![];
        for ours in &candidates {
            ponder::check()?;
            let mut all = ours.clone();
            all.extend_from_slice(&model);
            let mut branch = forecast(s, made, turns, &all);
            for d in &mut branch {
                ponder::check()?;
                if s.mechs[d.attacker_idx].team != team {
                    let options = projected_options(s, prefix, *d)?;
                    if options.is_empty() {
                        return Err("no representable model proposal");
                    }
                    if options.as_slice() != [*d] {
                        invalid_model += 1;
                        *d = preferred(s, &options)
                    }
                }
                phase_history::check_proposal(&s.mechs, d)?;
                phase_history::check_volley(&s.mechs[d.attacker_idx], d, &[])?;
            }
            pending.push(branch);
        }
        // The audit's line: each candidate volley by its kinds and its mean; on a share of the decisions each also on other dice, in two halves.
        let note = |means: &[f64], pick: usize| {
            if !audit::on() { return; }
            audit::add(9, all);
            let us = audit::times()[9];
            let _aside = audit::aside();
            let mut halves = vec![];
            if audit::drawn(s, seed ^ 0xf1) {
                let n = audit::setting("BOT_COUNCIL_AUDIT_SEEDS", 64.0) as usize / 2 * 2;
                let mut rng = Rng::new(seed ^ 0x0a0d_17_f1 ^ u64::from(team));
                let other: Vec<u64> = (0..n).map(|_| rng.next_u64()).collect();
                let flat = parallel_map(candidates.len() * n, &s.board, |x| value(authenticated, prefix, &pending[x / n], plan.dice(&other, x % n)));
                if let Ok(flat) = without_failures(flat, n) {
                    halves = flat.chunks_exact(n).map(|row| (row[..n / 2].iter().sum::<f64>() / (n / 2) as f64, row[n / 2..].iter().sum::<f64>() / (n / 2) as f64)).collect();
                }
            }
            let rows: Vec<String> = (0..candidates.len()).map(|k| format!("{{\"kinds\":{:?},\"mean\":{:.5}{}}}", kinds[k], means[k],
                halves.get(k).map_or(String::new(), |h: &(f64, f64)| format!(",\"a\":{:.5},\"b\":{:.5}", h.0, h.1)))).collect();
            audit::write(&format!("{{\"kind\":\"fire\",\"at\":\"{}\",\"team\":{team},\"n\":{},\"pick\":{pick},\"margin\":{margin},\"halving\":{},\"us\":{us},\"cand\":[{}]}}",
                audit::place(), candidates.len(), u8::from(plan.shots.is_some()), rows.join(",")));
        };
        if let (Some(shape), 0) = (plan.shots, plan.deep) {
            let n = candidates.len();
            let sizes = shape.sizes(n);
            let total = shape.budget as usize * n;
            let (mut seeds, mut flat, mut used) = (seeds[..0].to_vec(), vec![], 0);
            let (mut sum, mut count) = (vec![0.; n], vec![0usize; n]);
            let mut base = Rng::new(seed ^ 0x6157_5F1E ^ u64::from(team));
            let mut alive: Vec<usize> = (0..n).collect();
            for round in 0..sizes.len() {
                ponder::check()?;
                let from = seeds.len();
                let batch = pass.size(shape.batch(&sizes, round, total, used), from, round + 1 == sizes.len());
                seeds.extend((0..batch).map(|_| base.next_u64()));
                let sample = |i: usize, j| value(authenticated, prefix, &pending[alive[i]], plan.dice(&seeds, j));
                let played = if let Some(cache) = pass.evidence.as_deref_mut() {
                    let ids: Vec<_> = alive.iter().map(|&i| cache.shot_id(&pending[i])).collect();
                    cache.batch(&ids, from, batch, &s.board, |i, j, _| sample(i, j))?
                } else {
                    let raw = parallel_until(alive.len() * batch, &s.board, ponder::deadline(), |x| sample(x / batch, from + x % batch));
                    ponder::check()?;
                    without_failures(raw, batch)?
                };
                for (k, &i) in alive.iter().enumerate() {
                    sum[i] += played[k * batch..(k + 1) * batch].iter().sum::<f64>();
                    count[i] += batch;
                }
                used += played.len();
                flat.extend(played);
                if bot_sim::stability() {
                    *finished = Some(candidates[ponder::leader(&alive, &sum)].clone());
                }
                if let Some(&keep) = sizes.get(round + 1) { ponder::Pass::retain(&mut alive, &sum, keep, pass.shots); }
            }
            assert!(flat.iter().all(|v| v.is_finite()));
            let means: Vec<_> = sum.iter().zip(&count).map(|(v, &c)| v / c as f64).collect();
            alive.sort_unstable();
            let best = alive.iter().copied().fold(0, |b, i| if means[i] > means[b] { i } else { b });
            let mut pick = if means[best] > means[0] + margin { best } else { 0 };
            if let Some([_, old]) = pass.shots {
                if means[pick] <= means[old] { pick = old; }
            }
            if let Some(cache) = pass.evidence {
                cache.clear_fire(&pending, &alive, pick, seeds.len());
            }
            note(&means, pick);
            return Ok((Scores { candidates, seeds, flat, means, pick, margin }, invalid, invalid_model));
        }
        let flat = parallel_until(candidates.len() * r, &s.board, ponder::deadline(), |x| {
            value(authenticated, prefix, &pending[x / r], plan.dice(&seeds, x % r))
        });
        ponder::check()?;
        let flat = without_failures(flat, r)?;
        assert!(flat.iter().all(|v| v.is_finite()));
        let means: Vec<_> = flat
            .chunks_exact(r)
            .map(|row| row.iter().copied().sum::<f64>() / r as f64)
            .collect();
        let best = (1..means.len()).fold(0, |b, k| if means[k] > means[b] { k } else { b });
        let pick = if means[best] > means[0] + margin {
            best
        } else {
            0
        };
        FIRE_STAT.with(|x| {
            let (n, o) = x.get();
            x.set((n + 1, o + u32::from(pick != 0)))
        });
        note(&means, pick);
        Ok((
            Scores {
                candidates,
                seeds,
                flat,
                means,
                pick,
                margin,
            },
            invalid,
            invalid_model,
        ))
    }

    // The policy receives only the validated roster, the initiative loser, the projected commitments and the seed.
    pub fn decide(
        s: &PublicState,
        loser: u8,
        prefix: phase_history::Prefix,
        seed: u64,
        export: bool,
    ) -> Decision {
        try_decide(s, loser, prefix, seed, export).expect("Council cannot decide here")
    }

    pub fn try_decide(
        s: &PublicState,
        loser: u8,
        prefix: phase_history::Prefix,
        seed: u64,
        export: bool,
    ) -> Result<Decision, &'static str> {
        one_pass(s, loser, prefix, seed, export, ponder::Pass::default())
    }

    pub(super) fn one_pass(s: &PublicState, loser: u8, prefix: phase_history::Prefix, seed: u64,
                           export: bool, pass: ponder::Pass) -> Result<Decision, &'static str> {
        if loser >= 2 || prefix.initiative_loser().is_some_and(|t| t != loser) {
            return Err("conflicting public initiative");
        }
        let prefix = prefix.for_initiative(loser);
        let team = prefix.observer();
        let used = prefix.turns_used();
        let ordinal = used.iter().sum();
        let authenticated = s;
        let _noted = audit::begin();
        let policy = firing_state(authenticated)?;
        let s = &policy;
        let _scope = CouncilScope(set_council(true));
        let (pool, actor, proposal, plan, scores, invalid_proposals, invalid_model_orders) =
            phase_history::with_prefix(&s.board, &prefix, || {
                if !phase_history::active(false) {
                    return Err("declarations do not alternate");
                }
                let schedule = alternating_turns::fire_turns_as(prefix.dealt(), &s.mechs, loser);
                if schedule.get(ordinal) != Some(&team)
                    || schedule[..ordinal].iter().filter(|&&t| t == 0).count() != used[0]
                {
                    return Err("wrong public turn order");
                }

                phase_history::check_planning(&s.board, &s.mechs, &prefix)?;
                let turns = &schedule[ordinal..];
                let pool = alternating_turns::in_seat(alternating_turns::fire_pool(&s.mechs, team, prefix.declared()));
                if pool.is_empty() {
                    return Err("empty firing pool");
                }
                // Price a quick salvo at focus before building the full team menu.
                let (scores, invalid, invalid_model) = if pass.fallback {
                    let mut plan: Vec<_> = pool.iter().copied().map(hold).collect();
                    if let Some(t) = s.target(team) {
                        for d in &mut plan {
                            let i = d.attacker_idx;
                            let offer = salvo(s, i, t, base_cap(&s.mechs[i], &s.mechs[t]), Some(t)).1;
                            if let Ok(options) = projected_options(s, &prefix, offer) {
                                if !options.is_empty() { *d = preferred(s, &options); }
                            }
                        }
                    }
                    (Scores { candidates: vec![plan], seeds: vec![], flat: vec![], means: vec![], pick: 0, margin: 0. }, 0, 0)
                } else {
                    let mut finished = None;
                    let fixed = pass.until.is_none();
                    match (search(s, authenticated, &prefix, turns, seed, pass, &mut finished), finished) {
                        (Err("out of time"), Some(plan)) if fixed => {
                            ponder::stopped("fire ballot");
                            (Scores { candidates: vec![plan], seeds: vec![], flat: vec![], means: vec![], pick: 0, margin: 0. }, 0, 0)
                        }
                        (other, _) => other?,
                    }
                };
                let plan = scores.candidates[scores.pick].clone();
                let actor = alternating_turns::pick_next(&s.board, &s.mechs, &plan, &pool);
                let proposal = plan
                    .iter()
                    .find(|d| d.attacker_idx == actor)
                    .copied()
                    .unwrap_or(hold(actor));
                phase_history::check_proposal(&s.mechs, &proposal)?;
                phase_history::check_volley(&s.mechs[actor], &proposal, &[])?;
                Ok((
                    pool,
                    actor,
                    proposal,
                    plan,
                    export.then_some(scores),
                    invalid,
                    invalid_model,
                ))
            })?;
        Ok(Decision {
            prefix,
            ordinal,
            team,
            pool,
            actor,
            proposal,
            plan,
            scores,
            invalid_proposals,
            invalid_model_orders,
        })
    }

    pub fn fixture_menu(authenticated:&PublicState, prefix:&phase_history::Prefix)->Result<Vec<Vec<Shot>>, &'static str> {
        let policy=firing_state(authenticated)?;
        let s=&policy;
        phase_history::check_planning(&s.board,&s.mechs,prefix)?;
        let _scope = CouncilScope(set_council(true));
        phase_history::with_prefix(&s.board, prefix, || {
        let team = prefix.observer();
        let made = prefix.declared();
        let mut sv = s.clone();
        sv.board.mines.restrict(team);
        sv.mechs = alternating_turns::view(&s.board, &s.mechs, made, team).0;
        sv.focus = std::array::from_fn(|k| s.focus[k].filter(|&f| sv.mechs[f].alive));
        let mut seen = vec![];
        let mut invalid = 0;
        let mut candidates = vec![];
        for proposal in fire_candidates(&sv, team) {
            ponder::check()?;
            let proposal = pending_rows(s, proposal)?;
            for v in expand(s, prefix, alternating_turns::merge(&proposal, made), &mut invalid)? {
                let key = volley_key(&s.mechs, &v);
                if !seen.contains(&key) {
                    seen.push(key);
                    candidates.push(v)
                }
            }
        }

        vote_weighted::fast_cache_clear();
        Ok(candidates)
        })
    }
}

pub mod council_host {
    use super::*;
    use bot_sim::{alternating_turns, combat::WeaponDeclaration as Shot, equipment_rules::BinPolicy, phase_history};
    use council_fire::Decision;

    pub struct Turn {
        pub decision: Decision,
        pub committed: Shot,
    }

    // Only for a simulator that owns the phase's complete registry; a client must not build one from received events.
    pub fn simulator_turn(
        s: &mut PublicState,
        team: u8,
        loser: u8,
        seed: u64,
        export: bool,
    ) -> Turn {
        let prefix = phase_history::capture_prefix(&s.mechs, team);
        let decision = council_fire::decide(s, loser, prefix, seed, export);
        let committed = phase_history::publish(
            &s.board,
            &mut s.mechs,
            decision.proposal,
            &decision.plan,
            BinPolicy::Drain,
        );
        Turn {
            decision,
            committed,
        }
    }

    pub struct Prepared {
        pub decision: Decision,
        binding: phase_history::PublicBinding,
        own: Vec<Shot>,
        focus: [Option<usize>; 2],
    }

    // Import on a private copy taken before any club pickup; the original is unchanged on error or success.
    pub fn prepare(
        s: &PublicState,
        binding: &phase_history::PublicBinding,
        frame: phase_history::PublicHistory<'_>,
        own: &[Shot],
        seed: u64,
        export: bool,
    ) -> Result<Prepared, &'static str> {
        if s.focus.iter().flatten().any(|&i| i >= s.mechs.len()) || !s.order.is_empty() {
            return Err("invalid firing state");
        }
        let mut view = s.clone();
        let p = phase_history::import_public(&s.board, &mut view.mechs, binding, frame)?;
        let prefix = phase_history::restore_own_bins(&p, &view.mechs, own)?;
        let turns = alternating_turns::fire_turns_as(frame.phase.dealt, &view.mechs, frame.phase.loser);
        let ordinal = prefix.turns_used().iter().sum::<usize>();
        if turns.get(ordinal) != Some(&prefix.observer()) {
            return Err("not observer's turn");
        }
        let decision = council_fire::try_decide(&view, frame.phase.loser, prefix, seed, export)?;
        Ok(Prepared {
            decision,
            binding: binding.clone(),
            own: own.to_vec(),
            focus: s.focus,
        })
    }

    impl Prepared {
        // The caller samples `current` and its own log again just before use. Consuming self prevents reuse.
        pub fn recheck(
            self,
            s: &PublicState,
            current: phase_history::PublicHistory<'_>,
            own: &[Shot],
        ) -> Result<Decision, &'static str> {
            if self.focus != s.focus
                || !s.order.is_empty()
                || self.own != own
                || phase_history::bind_public(&s.board, &s.mechs, current)? != self.binding
            {
                return Err("stale firing decision");
            }
            Ok(self.decision)
        }
    }
}

// Private records of the authority, never a policy input. The caller binds build, session and schedule and validates
// legality.
pub mod private_action {
    use bot_sim::{combat::{WeaponDeclaration, AIM_NONE, BIN_AUTO}, fire_smoke::HexAttack,
                       hex::Coord, mech::{MAX_AMMO_BINS, MAX_WEAPONS}};
    const MAGIC: &[u8;8] = b"BOT-FA01";
    const WIDE_MAGIC: &[u8;8] = b"BOT-FA02";
    use bot_sim::mek_b_records::{wide, OLD_BINS, OLD_WEAPONS};
    type Error = &'static str;

    #[derive(Clone,Copy,Debug,PartialEq,Eq)]
    pub struct Context {
        pub identity: [u8;32],
        pub round: u32,
        pub ordinal: u32,
        pub side: u8,
    }

    #[derive(Clone,Debug,Default,PartialEq,Eq)]
    pub struct Extras {
        pub hex: Vec<HexAttack>,
        pub tree: bool,
        pub standalone: Option<bot_sim::target6::Target>,
    }

    impl Extras {
        /// Take the spot order with the weapon rows, including a hold whose
        /// only public intent is a named spot.
        pub fn committed(actor:usize) -> Self {
            let (hex,tree)=bot_sim::phase_history::extras(actor);
            let standalone=bot_sim::alternating_turns::spot_orders().into_iter()
                .find_map(|(i,t)|(i==actor).then_some(t));
            Self {hex,tree,standalone}
        }
    }

    fn validate(c:Context, d:&WeaponDeclaration, e:&Extras) -> Result<(),Error> {
        if c.side>1 || c.round==0 || c.ordinal>=64 || c.identity==[0;32] { return Err("invalid frame"); }
        let m=d.weapon_mask|d.secondary_weapon_mask;
        if !d.valid_groups(64) || d.attacker_idx>=64 || d.target_idx>=64 || d.secondary_target_idx.is_some_and(|t|t>=64)
            || !matches!(d.torso_twist,-1..=1|4) || m>>MAX_WEAPONS!=0
            || d.weapon_mask&d.secondary_weapon_mask!=0 || (d.single_mask & !(m | if wide() { 0 } else { 63 << 24 })) != 0
            || d.secondary_target_idx.is_some()!=(d.secondary_weapon_mask!=0) {
            return Err("invalid declaration fields");
        }
        if !d.other_load.is_none() {return Err("a proposal, not a declaration");}
        if m==0 && (d.target_idx!=d.attacker_idx || d.single_mask!=0) {return Err("empty attack with payload");}
        for w in 0..MAX_WEAPONS {
            if (d.aim[w]!=AIM_NONE && d.aim[w]>=8) ||
               (d.bin[w]!=BIN_AUTO && d.bin[w] as usize>=MAX_AMMO_BINS) ||
               (m>>w&1==0 && (d.aim[w]!=AIM_NONE || d.bin[w]!=BIN_AUTO)) {
                return Err("unknown aim or ammunition selection");
            }
        }
        if d.x6().launches>>MAX_WEAPONS!=0 || d.x6().launches&m!=0 {return Err("invalid launch mask");}
        if e.tree && (e.standalone.is_some() || !e.hex.is_empty()
            || *d!=WeaponDeclaration::hold(d.attacker_idx)) {return Err("ambiguous actor-only action");}
        let mut used=m;
        for h in &e.hex {
            if h.attacker!=d.attacker_idx || h.w_idx>=MAX_WEAPONS || used>>h.w_idx&1!=0
                || h.twist!=d.posture() || h.hex.x<0 || h.hex.y<0 {
                return Err("invalid hex action");
            }
            if h.x6().line>2 || h.x6().spot_line>2 || h.x6().spotter==0 && h.x6().spot_line!=0
                || h.x6().spotter as usize>bot_sim::mech::MOST_UNITS { return Err("invalid hex binding"); }
            used |= 1<<h.w_idx;
        }
        use bot_sim::target6::Target;
        if matches!(e.standalone,Some(Target::Unit(i)) if i>=bot_sim::mech::MOST_UNITS)
            || e.standalone.and_then(Target::hex).is_some_and(|p| p.x<0 || p.y<0)
            || d.x6().launches&used!=0 || !bot_sim::target6::representable(&e.hex) || !bot_sim::target6::valid_sequence(d,used) {
            return Err("invalid target, binding or order");
        }
        Ok(())
    }

    fn header(c: Context, extended: bool) -> Vec<u8> {
        let mut bytes = if extended { WIDE_MAGIC } else { MAGIC }.to_vec();
        bytes.extend(c.identity);
        bytes.extend(c.round.to_le_bytes());
        bytes.extend(c.ordinal.to_le_bytes());
        bytes.push(c.side);
        bytes
    }

    pub fn encode(c:Context,d:&WeaponDeclaration,e:&Extras)->Result<Vec<u8>,Error>{
        validate(c,d,e)?;
        let extended = wide();
        let width = if extended { MAX_WEAPONS } else { OLD_WEAPONS };
        let mut b = header(c, extended);
        if !extended { validate_legacy(d, e)?; }
        b.extend([d.attacker_idx as u8,d.target_idx as u8,d.torso_twist as u8,
                  d.secondary_target_idx.map_or(255,|i|i as u8)]);
        for mask in [d.weapon_mask,d.secondary_weapon_mask,d.single_mask] {b.extend(mask.to_le_bytes());}
        if extended { b.push(d.x6().spotter); }
        b.extend(&d.aim[..width]);
        b.extend(&d.bin[..width]);
        b.extend([e.tree as u8,e.standalone.is_some() as u8,e.hex.len() as u8]);
        for h in &e.hex {
            // Main keeps the chassis twist here and the turret in the tail; the reader puts them together.
            let twist = if marked(d, e) { h.twist } else { d.torso_twist };
            b.extend([h.attacker as u8,h.w_idx as u8,twist as u8,h.secondary as u8]);
            b.extend(h.hex.x.to_le_bytes());
            b.extend(h.hex.y.to_le_bytes());
        }
        six_tail(&mut b, d, e, width);
        Ok(b)
    }

    // The records of the declaration and of its shots at hexes, behind main's bytes and only when one is not at its default:
    // "X6", the rates and levels by weapon, the charge mask, charge named, the turret, then bin, rate and level of each hex shot,
    // and last what each is aimed at (`HexAttackX6::kind`), only when one is aimed at a structure: a record without it has kind 0.
    // A record of release 0.1.3 has no such tail and is main's byte for byte.
    fn validate_legacy(d: &WeaponDeclaration, e: &Extras) -> Result<(), Error> {
        if (d.weapon_mask | d.secondary_weapon_mask | d.x6().charge_mask | d.x6().launches | d.x6().saturation) >> OLD_WEAPONS != 0
            || d.x6().sequence[OLD_WEAPONS..].iter().any(|&r| r != 0)
            || d.bin.iter().any(|&b| b != BIN_AUTO && b as usize >= OLD_BINS)
            || e.hex.iter().any(|h| h.w_idx >= OLD_WEAPONS || h.x6().bin as usize > OLD_BINS) {
            return Err("wide order in a legacy record");
        }
        Ok(())
    }

    /// Only artillery's form names launches, roll order, a spot order's target and a hex shot's lines. An untyped spot order
    /// stays main's flag without a tail.
    fn marked(d: &WeaponDeclaration, e: &Extras) -> bool {
        use bot_sim::target6::Target;
        d.x6().launches!=0 || d.x6().sequence != [0; MAX_WEAPONS] || e.standalone.is_some_and(|t| t != Target::Unknown)
            || e.hex.iter().any(|h| h.x6().ignite || h.x6().saturation || h.x6().line!=0 || h.x6().spot_line!=0)
    }

    fn six_tail(b: &mut Vec<u8>, d: &WeaponDeclaration, e: &Extras, width: usize) {
        use bot_sim::target6::Target;
        let extended = marked(d, e);
        if !extended && d.x6_empty() && e.hex.iter().all(|h| *h.x6() == Default::default()) { return; }
        let x = d.x6();
        // The I prefix adds a public spotter byte per hex. Older records
        // keep their exact length and marker.
        let indirect = e.hex.iter().any(|h| h.x6().kind == 0 && h.x6().spotter != 0);
        let lead = if x.launches!=0 {b'L'} else if extended { b'T' } else if indirect { b'I' } else { b'X' };
        let more = d.has_more();
        b.extend([lead, match (x.saturation == 0, more) { (true, false) => b'6', (false, false) => b'A', (true, true) => b'B', _ => b'C' }]);
        if x.launches!=0 { b.extend(x.launches.to_le_bytes()); }
        if x.saturation != 0 { b.extend(x.saturation.to_le_bytes()); }
        // Core p.64: a third or later target, by weapon. No older record has this mark.
        if more { x.targets[..width].iter().for_each(|tag| b.extend(tag.to_le_bytes())); }
        b.extend(&x.shots[..width]);
        b.extend(&x.level[..width]);
        b.extend(x.charge_mask.to_le_bytes());
        b.extend([x.charge_named as u8, x.turret]);
        if extended {
            b.extend(&x.sequence[..width]);
            match e.standalone {
                None => b.push(0),
                Some(Target::Unknown) => b.push(1),
                Some(Target::Unit(i)) => b.extend([2,i as u8]),
                Some(target @ (Target::Clear(at) | Target::Ignite(at) | Target::Structure(at))) => {
                    b.push(match target { Target::Clear(_) => 3, Target::Ignite(_) => 4, _ => 5 });
                    b.extend(at.x.to_le_bytes());
                    b.extend(at.y.to_le_bytes());
                }
            }
        }
        for h in &e.hex {
            b.extend([h.x6().bin, h.x6().shots, h.x6().level | (u8::from(h.x6().clear_mines) << 7)]);
            if indirect || extended { b.push(h.x6().spotter); }
            if extended { b.extend([if h.x6().saturation { 2 } else { u8::from(h.x6().ignite) },h.x6().line,h.x6().spot_line]); }
        }
        // Structures: the kinds, of which bits 2-7 are 1 + the unit that spots one. If one does, what each spotter adds follows.
        if e.hex.iter().any(|h| h.x6().kind != 0) { b.extend(e.hex.iter().map(|h| h.x6().kind | if h.x6().kind != 0 { h.x6().spotter << 2 } else { 0 })); }
        if e.hex.iter().any(|h| h.x6().kind != 0 && h.x6().spotter != 0) { b.extend(e.hex.iter().map(|h| h.x6().spot_mod as u8)); }
    }
    fn six_read(d: &mut WeaponDeclaration, e: &mut Extras, mut t: &[u8], width: usize) -> Result<(), Error> {
        if t.is_empty() { return Ok(()); }
        let mut marker = take::<2>(&mut t)?;
        let launches=if marker[0]==b'L' {
            let bits=u32::from_le_bytes(take(&mut t)?);
            if bits==0 {return Err("empty launch mask");}
            bits
        } else {0};
        let extended = launches!=0 || marker[0] == b'T';
        let indirect = extended || marker[0] == b'I';
        if indirect { marker[0] = b'X'; }
        let more = matches!(marker[1], b'B' | b'C');
        if more { marker[1] = if marker[1] == b'B' { b'6' } else { b'A' }; }
        let saturation = if marker == *b"XA" {
            let mask = u32::from_le_bytes(take(&mut t)?);
            if mask == 0 || mask & !(d.weapon_mask | d.secondary_weapon_mask) != 0 || mask >> MAX_WEAPONS != 0 {
                return Err("invalid saturation mask");
            }
            mask
        } else if marker == *b"X6" { 0 } else { return Err("invalid payload length"); };
        let mut targets = [0u16; MAX_WEAPONS];
        if more {
            for tag in &mut targets[..width] {
                *tag = u16::from_le_bytes(take(&mut t)?);
                if *tag != 0 && (!(2..MAX_WEAPONS as u16).contains(&(*tag >> 8)) || !(1..=bot_sim::mech::MOST_UNITS as u16).contains(&(*tag & 255))) {
                    return Err("invalid target field");
                }
            }
        }
        let n = e.hex.len();
        if !extended && !(0..=2).any(|k| t.len() == 2 * width + 6 + (3 + usize::from(indirect) + k) * n) { return Err("invalid payload length"); }
        let shots = slots(&mut t, width, 0)?;
        let level = slots(&mut t, width, 0)?;
        let charge_mask = u32::from_le_bytes(take(&mut t)?);
        let [named, turret] = take(&mut t)?;
        let fired = d.weapon_mask | d.secondary_weapon_mask;
        if (0..MAX_WEAPONS).any(|w| shots[w] > 6 || level[w] > 3 || fired >> w & 1 == 0 && (shots[w], level[w]) != (0, 0))
            || charge_mask >> MAX_WEAPONS != 0 || charge_mask & fired != 0 || turret > bot_sim::mek_turrets::ORDER + 215 {
            return Err("invalid equipment record");
        }
        let sequence = if extended {
            use bot_sim::target6::Target;
            let ranks=slots(&mut t, width, 0)?;
            let [kind]=take(&mut t)?;
            if (kind!=0)!=e.standalone.is_some() { return Err("standalone flag mismatch"); }
            e.standalone = match kind {
                0=>None,1=>Some(Target::Unknown),2=>Some(Target::Unit(take::<1>(&mut t)?[0] as usize)),
                3..=5=>{
                    let p=Coord::new(i16::from_le_bytes(take(&mut t)?),i16::from_le_bytes(take(&mut t)?));
                    Some(match kind {3=>Target::Clear(p),4=>Target::Ignite(p),_=>Target::Structure(p)})
                }
                _=>return Err("unknown spot kind"),
            };
            ranks
        } else { [0; MAX_WEAPONS] };
        let record = bot_sim::x6::DeclarationX6 { targets, launches, sequence, shots, level, saturation, charge_mask, charge_named: flag(named)?, turret, ..Default::default() };
        if record != Default::default() { *d.x6_mut() = record; }
        if more && !(d.has_more() && d.valid_groups(bot_sim::mech::MOST_UNITS)) { return Err("invalid target groups"); }
        for h in &mut e.hex {
            let [bin, shots, flags] = take(&mut t)?;
            let (level, clear_mines) = (flags & 127, flags & 128 != 0);
            if bin as usize > MAX_AMMO_BINS || shots > 6 || level > 3 { return Err("invalid equipment record"); }
            let spotter = if indirect { take::<1>(&mut t)?[0] } else { 0 };
            if usize::from(spotter) > bot_sim::mech::MOST_UNITS { return Err("unknown hex spotter"); }
            let [ignite,line,spot_line]=if extended {take(&mut t)?} else {[0;3]};
            *h.x6_mut() = bot_sim::x6::HexAttackX6 { bin, shots, level, clear_mines, spotter, saturation:ignite==2,ignite:ignite!=2 && flag(ignite)?,line,spot_line, ..Default::default() };
            // Before the turret fix X6 saved the chassis byte in a hex shot.
            if !extended && h.twist==0 && turret!=0 { h.twist=d.posture(); }
        }
        // What is left: the kinds, or nothing.
        let (kinds, mods) = t.split_at(n.min(t.len()));
        if kinds.len() % n.max(1) != 0 || !mods.is_empty() && mods.len() != n { return Err("invalid payload length"); }
        for (k, (h, &byte)) in e.hex.iter_mut().zip(kinds).enumerate() {
            let (kind, spotter) = (byte & 3, byte >> 2);
            if kind > bot_sim::bldfire6::AT_BRIDGE || spotter as usize > bot_sim::mech::MOST_UNITS || spotter != 0 && (kind == 0 || mods.is_empty()) {
                return Err("invalid equipment record");
            }
            h.x6_mut().kind = kind;
            if spotter != 0 { (h.x6_mut().spotter, h.x6_mut().spot_mod) = (spotter, mods[k] as i8); }
        }
        Ok(())
    }

    fn slots(bytes: &mut &[u8], width: usize, fill: u8) -> Result<[u8; MAX_WEAPONS], Error> {
        if bytes.len() < width { return Err("short weapon array"); }
        let mut values = [fill; MAX_WEAPONS];
        values[..width].copy_from_slice(&bytes[..width]);
        *bytes = &bytes[width..];
        Ok(values)
    }

    fn take<const N:usize>(b:&mut &[u8])->Result<[u8;N],Error>{
        if b.len()<N {return Err("short private record");}
        let (first,rest)=b.split_at(N);
        *b=rest;
        Ok(first.try_into().unwrap())
    }
    fn flag(x:u8)->Result<bool,Error>{
        match x {0=>Ok(false),1=>Ok(true),_=>Err("invalid boolean")}
    }

    pub fn decode(expected:Context, bytes:&[u8])->Result<(WeaponDeclaration,Extras),Error>{
        let extended = bytes.starts_with(WIDE_MAGIC);
        if extended && !wide() { return Err("wide records disabled"); }
        let width = if extended { MAX_WEAPONS } else { OLD_WEAPONS };
        let mut b = bytes.strip_prefix(header(expected, extended).as_slice()).ok_or("wrong version, phase or identity")?;
        let [a,t,tw,t2]=take(&mut b)?;
        let mut d=WeaponDeclaration{attacker_idx:a as usize,target_idx:t as usize,torso_twist:tw as i8,
            secondary_target_idx:(t2!=255).then_some(t2 as usize),
            weapon_mask:u32::from_le_bytes(take(&mut b)?),
            secondary_weapon_mask:u32::from_le_bytes(take(&mut b)?),
            single_mask:u32::from_le_bytes(take(&mut b)?), ..WeaponDeclaration::hold(a.into()) };
        let spotter = if extended {
            let [v] = take(&mut b)?;
            if v > 63 { return Err("invalid spotter"); }
            v
        } else if wide() {
            let v = ((d.single_mask >> 24) & 63) as u8;
            d.single_mask &= !(63 << 24);
            v
        } else { 0 };
        d.aim = slots(&mut b, width, AIM_NONE)?;
        d.bin = slots(&mut b, width, BIN_AUTO)?;
        let [tree,standalone,n]=take(&mut b)?;
        if n as usize>MAX_WEAPONS || b.len()<n as usize*8 {return Err("invalid payload length");}
        let (hexes,six)=b.split_at(n as usize*8);
        b=hexes;
        let mut e=Extras{hex:vec![],tree:flag(tree)?,standalone:flag(standalone)?.then_some(bot_sim::target6::Target::Unknown)};
        for _ in 0..n {
            let [actor,w,twist,sec]=take(&mut b)?;
            let x=i16::from_le_bytes(take(&mut b)?);
            let y=i16::from_le_bytes(take(&mut b)?);
            e.hex.push(HexAttack{attacker:actor as usize,w_idx:w as usize,twist:twist as i8,
                                 secondary:flag(sec)?,hex:Coord::new(x,y), x6: Default::default()});
        }
        six_read(&mut d, &mut e, six, width)?;
        if !extended { validate_legacy(&d, &e)?; }
        if spotter != 0 { d.x6_mut().spotter = spotter; }
        validate(expected,&d,&e)?;
        Ok((d,e))
    }
}

pub fn recorded_move(
    actor: usize,
    want: &str,
    legal: &[bot_sim::movement::MoveCandidate],
) -> Result<bot_sim::movement::MoveCandidate, &'static str> {
    let mut matches = legal.iter().filter(|m| {
        format!("MOVE\t{actor}\t{}\t{}\t{}\t{}\t{}\t#{m:?}",
                m.dest.x, m.dest.y, m.facing, m.mp_spent, m.mode as u8) == want
    });
    let chosen = matches.next().ok_or("no legal move matches the full recorded MOVE")?;
    if matches.next().is_some() {
        return Err("ambiguous recorded MOVE: multiple exact legal matches");
    }
    Ok(*chosen)
}

#[cfg(test)]
mod recorded_move_tests {
    use super::recorded_move;
    use bot_sim::{hex::Coord, mech::MoveMode, movement::MoveCandidate};

    #[test]
    fn full_record_required_even_for_equal_keys() {
        let want = "MOVE\t3\t14\t5\t5\t4\t3\t#MoveCandidate { dest: Coord { x: 14, y: 5 }, facing: 5, mode: Jump, hexes_moved: 4, mp_spent: 4, heat: 4, attempt_stand: false, end_prone: false, entered_water: false, run_path: RunPath(0, 0, 0), boost: 0 }";
        let dry = MoveCandidate {
            dest: Coord::new(14, 5), facing: 5, mode: MoveMode::Jump, hexes_moved: 4,
            mp_spent: 4, heat: 4, attempt_stand: false, end_prone: false, entered_water: false,
            run_path: Default::default(), boost: 0, x6: Default::default(),
        };
        let wet = MoveCandidate { entered_water: true, ..dry };
        assert_eq!(wet.key(), dry.key());
        assert_eq!(recorded_move(3, want, &[wet, dry]), Ok(dry));
        assert!(recorded_move(3, want, &[wet]).is_err());
        assert!(recorded_move(3, want, &[dry, dry]).is_err());
        assert!(recorded_move(2, want, &[dry]).is_err());
        assert!(recorded_move(3, want.split_once("\t#").unwrap().0, &[dry]).is_err());
        assert!(recorded_move(3, &want.replace("0, 0, 0", "0, 1, 0"), &[dry]).is_err());
    }
}

pub mod council_move {
    use super::*;
    use bot_sim::{alternating_turns, combat, fire_smoke, equipment_rules::BinPolicy, los, phase_history, move_rules, attack_rules, game_rules, keyed_dice::{mix, split, For, Keyed, Mode}};
    type Checked<T> = std::result::Result<T, &'static str>;

    pub struct Choice {
        pub actor: usize,
        pub movement: MoveCandidate,
        pub joint: bool,
        pub samples: usize,
        pub candidates: Vec<(usize, MoveCandidate)>,
        pub pick: usize,
        pub trace: Vec<(usize, u64, u64)>,
    }

    struct Local(bool, vote_weighted::FastCache);
    impl Local {
        fn enter() -> Self {
            let guard = Self(set_council(true), vote_weighted::fast_cache_handle());
            vote_weighted::fast_cache_adopt(Default::default());
            vote_weighted::fast_cache_clear();
            guard
        }
    }
    impl Drop for Local {
        fn drop(&mut self) {
            vote_weighted::fast_cache_adopt(self.1.clone());
            set_council(self.0);
        }
    }

    // Neither slot selection nor ranking sees a private pending order. The original serves only legality checks and
    // the forecast's resolution.
    pub fn try_weighted_vote(s:&PublicState,loser:u8,seed:u64)->Checked<(usize,MoveCandidate)> {
        let mut auth=input(s,loser)?;
        let team=auth.team();
        let ctx=context(&auth,loser)?;
        phase_history::with_prefix(&auth.board.clone(),&ctx,|| {
            let mut policy=auth.clone();
            policy.mechs=phase_history::movement_view(&auth.mechs)?;
            if !policy.mechs[policy.actor()].mid_move() {
                policy.activate_own(move_planner::activation_rule(10));
                auth.set_actor(policy.actor());
            }
            let actor=policy.actor();
            if auth.actor()!=actor || policy.team()!=team || policy.legal().is_empty() {
                return Err("the chosen unit cannot move");
            }
            let choice=forecast::with_orders(&auth,||vote_weighted::choose(&policy,seed,true).path.0);
            check_path(&auth,actor,choice)?;
            Ok((actor,choice))
        })
    }

    fn validate(s: &PublicState, loser: u8) -> Checked<()> {
        if loser > 1
            || s.order.is_empty()
            || s.mechs.len() > bot_sim::mech::MOST_UNITS
            || s.validate().is_err()
            || result(s) != "truncated"
            || overlap(s)
        {
            return Err("invalid movement state");
        }
        for (i, m) in s.mechs.iter().enumerate() {
            if m.alive && (m.pending_con_roll || m.crew2.pending_con) {
                return Err("pending consciousness");
            }
            if (m.walk_on != 0 && !s.order.contains(&i)) || (m.charge.is_some() && s.order.contains(&i)) {
                return Err("unsupported movement order");
            }
            if m.mid_move() && s.actor() != i {
                return Err("window not first");
            }
            if s.order.contains(&i) && (m.is_immobile() || (m.moved_this_turn && m.mwin.is_none()))
            {
                return Err("ineligible movement actor");
            }
            if m.alive && !m.is_immobile() && !m.moved_this_turn && !s.order.contains(&i) {
                return Err("missing movement actor");
            }
        }
        if !alternating_turns::seat_given() && s.mechs
            .iter()
            .all(|m| m.alive && !m.moved_this_turn && !m.mid_move())
        {
            let original = compute_movement_order(&s.mechs, loser, 1 - loser);
            if !original.iter().map(|&i| s.mechs[i].team).eq(s.slots()) {
                return Err("wrong initial slots");
            }
        }
        Ok(())
    }

    pub(super) fn input(raw: &PublicState, loser: u8) -> Checked<PublicState> {
        let actor = *raw.order.first().ok_or("empty movement order")?;
        let team = raw.mechs.get(actor).ok_or("invalid movement actor")?.team;
        if team > 1 {
            return Err("invalid team");
        }
        let target = raw.focus[team as usize].ok_or("missing own focus")?;
        if !raw
            .mechs
            .get(target)
            .is_some_and(|m| m.alive && m.team != team)
        {
            return Err("stale own focus");
        }
        let mut s = raw.clone();
        s.focus[(1 - team) as usize] = None;
        validate(&s, loser)?;
        phase_history::check_cd_state(&s.board, &s.mechs)?;
        let forced = s.mechs[actor].mid_move().then_some(actor);
        for side in [0, 1] {
            let mut ids: Vec<_> = s
                .order
                .iter()
                .copied()
                .filter(|&i| s.mechs[i].team == side)
                .collect();
            ids.sort_unstable_by_key(|&i| (Some(i) != forced, i));
            let mut ids = ids.into_iter();
            for slot in &mut s.order {
                if s.mechs[*slot].team == side {
                    *slot = ids.next().ok_or("unavailable team slot")?;
                }
            }
        }
        for m in &mut s.mechs {
            m.total_damage_dealt = 0;
            m.attack_crit_start = 0;
            m.spotting = false;
            m.pending_con_roll = false;
            m.crew2.pending_con = false;
        }
        Ok(s)
    }

    pub(super) fn context(s: &PublicState, loser: u8) -> Checked<phase_history::Prefix> {
        phase_history::movement_prefix(&s.board, &s.mechs, s.team(), loser)
    }

    // Public moved flags only. The opponent's focus is a forecast from public state.
    fn view(s: &PublicState, observer: u8, team: u8) -> PublicState {
        let mut v = s.clone();
        v.board.mines.restrict(team);
        for m in &mut v.mechs {
            m.total_damage_dealt = 0;
            m.attack_crit_start = 0;
            m.spotting = false;
        }
        v.focus = [None, None];
        v.focus[team as usize] = if team == observer {
            s.focus[team as usize].filter(|&i| s.mechs[i].alive)
        } else {
            select_lance_focus_target_los(&v.board, &v.mechs, team)
        };
        v
    }

    /// The most units, and moves of each, that a movement decision looks at in a large game, and by what its simulations are divided. Aimed at
    /// 30 of the 60 seconds a request may take, measured on a core of its own with one thread, 25 December 2026, provisional. Council, every
    /// unit and move: up to 28 s with 32 units on the field, 152 s with 48; six units with every simulation still 33 s with 48. Queen's
    /// search (`quick`), every unit: 13 s with 32, 50 s with 48; six units 14 s with 48.
    struct Breadth { units: usize, moves: usize, share: u32 }
    fn breadth(s: &PublicState, quick: bool) -> Option<Breadth> {
        // VIEW2 has already bound the actor. Do not apply the roster cut
        // to that unit's ballot and then cut the merged proposals again.
        // The race below charges the actual legal menu once.
        if crate::local_search::current().is_some() { return None; }
        match s.mechs.iter().filter(|m| m.alive).count() {
            0..=24 => None,
            25..=32 if quick => None,
            25..=32 => Some(Breadth { units: 8, moves: 3, share: 1 }),
            _ if quick => Some(Breadth { units: 6, moves: 3, share: 1 }),
            _ => Some(Breadth { units: 4, moves: 3, share: 2 }),
        }
    }

    mod exchange { include!("exchange.rs"); }
    mod refine { include!("refine.rs"); }
    mod offers { include!("offers.rs"); }
    mod hex_first { include!("hex_first.rs"); }

    // A real proposal can only activate our own Meks. The generic later
    // movers inside a forecast still include allies in other seats.
    pub(super) fn offer_actors(s: &PublicState, joint: bool) -> Vec<usize> {
        if joint { s.own() } else { vec![s.actor()] }
    }

    #[test]
    fn add_scout_and_prone_cannot_nominate_another_seats_unit() {
        let s = PublicState {
            board: Board::new_flat(10, 10),
            mechs: (0..3).map(|i| Mech::from_template(i, 0, 0)).collect(),
            order: vec![0, 1, 2], focus: [None, None],
        };
        alternating_turns::set_seat(Some(0b101));
        assert_eq!(offer_actors(&s, true), vec![0, 2]);
        assert_eq!(offer_actors(&s, false), vec![0]);
        alternating_turns::set_seat(None);
    }

    // The vote, duplicate endpoints and the two-per-hex shortlist can all
    // leave fewer than "each", including when just one actor remains.
    // Preserve the original order and pin. Fill only unoccupied places, in
    // two-ply order first and then by the full one-ply ranking.
    fn fill_floor(s: &PublicState, seed: u64, out: &mut Vec<(usize, MoveCandidate)>, floor: usize) {
        let mut actors = Vec::new();
        for &(i, _) in out.iter() {
            if !actors.contains(&i) { actors.push(i); }
        }
        for i in actors {
            let mut count = out.iter().filter(|c| c.0 == i).count();
            if count >= floor { continue; }
            let mut v = s.clone();
            v.set_actor(i);
            let legal = v.legal();
            for k in vote_weighted::floor_order(&v, seed, floor) {
                let m = legal[k];
                if out.iter().any(|c| c.0 == i && c.1.same_end(&m)) { continue; }
                audit::offer(i, &m, audit::RANK, count);
                out.push((i, m));
                count += 1;
                if count == floor { break; }
            }
        }
    }

    #[test]
    fn a_cancelled_ballot_does_not_publish_an_incomplete_ranking() {
        let mut s = PublicState {
            board: Board::new_flat(14, 14),
            mechs: vec![Mech::from_template(0, 0, 0), Mech::from_template(1, 1, 0)],
            order: vec![0], focus: [Some(1), Some(0)],
        };
        s.mechs[0].pos = Coord::new(5, 5);
        s.mechs[1].pos = Coord::new(11, 11);
        let legal = s.legal();
        assert!(legal.len() > 1);
        {
            let _clock = ponder::Deadline::set(Some(std::time::Instant::now()));
            assert!(matches!(vote_weighted::checked_menu(&s, 42, true, legal.clone()), Err("out of time")));
            assert!(vote_weighted::choose_menu(&s, 42, true, legal.clone()).ballot.is_none());
        }
        assert!(vote_weighted::checked_menu(&s, 42, true, legal).unwrap().ballot.is_some());
    }

    #[test]
    fn each_fills_the_final_mek_without_replacing_the_pin() {
        let mut s = PublicState {
            board: Board::new_flat(14, 14),
            mechs: vec![Mech::from_template(0, 0, 0), Mech::from_template(1, 1, 0)],
            order: vec![0], focus: [Some(1), Some(0)],
        };
        s.mechs[0].pos = Coord::new(5, 5);
        s.mechs[1].pos = Coord::new(11, 11);
        let first = (0, s.legal()[0]);
        let mut moves = vec![first];
        fill_floor(&s, 42, &mut moves, 16);
        assert_eq!(moves[0], first);
        assert_eq!(moves.len(), 16);
        assert!(moves.iter().enumerate().all(|(i, c)| !moves[..i].iter().any(|a| a.1.same_end(&c.1))));
    }

    /// At most `most` Meks on either side since the start: a destroyed Mek keeps its place in the roster.
    fn small_game(s: &PublicState, most: usize) -> bool {
        let team = s.mechs[s.actor()].team;
        let own = s.mechs.iter().filter(|m| m.team == team).count();
        own <= most && s.mechs.len() - own <= most
    }

    #[test]
    fn a_small_game_counts_the_destroyed() {
        let mech = |i: usize, team: u8| Mech::new_empty(i as u8, team, 0, "size", 50, 1000, false, bot_sim::mech::EngineType::Standard,
            false, 4, 0, 10, [10; 11], [true; 2], [true; 2]);
        let game = |a: usize, b: usize| {
            let mut mechs: Vec<_> = (0..a + b).map(|i| mech(i, u8::from(i >= a))).collect();
            for m in mechs.iter_mut().skip(1).take(a - 1) { m.alive = false; }
            PublicState { board: Board::new_flat(12, 12), mechs, order: vec![0], focus: [None; 2] }
        };
        assert!(small_game(&game(2, 2), 2) && small_game(&game(1, 1), 2) && small_game(&game(1, 2), 2));
        assert!(!small_game(&game(3, 2), 2) && !small_game(&game(1, 3), 2) && !small_game(&game(4, 4), 2) && !small_game(&game(1, 1), 0));
    }

    fn menu(
        s: &PublicState,
        seed: u64,
        w: &SearchConfig,
        joint: bool,
        exchange: &mut exchange::Offers,
        ranked: &mut refine::Ranked,
        finished: &mut Option<(usize, MoveCandidate)>,
    ) -> Checked<Vec<(usize, MoveCandidate)>> {
        let mut out = vec![];
        let plan = search_plan::plan();
        if plan.quick > 0 && (plan.duel == 0 || s.own().len() > plan.duel as usize) && !small_game(s, plan.small as usize) {
            let own = s.own();
            let first = if joint { s.pick_from(&own, move_planner::activation_rule(10)) } else { s.actor() };
            let mut units = vec![first];
            if joint { units.extend(own.into_iter().filter(|&i| i != first)); }
            if let Some(b) = breadth(s, true) {
                units.truncate(b.units);
            }
            let per = (plan.quick as usize).div_ceil(units.len()).max(2).max(plan.each as usize);
            for i in units {
                ponder::check()?;
                let mut v = s.clone();
                if joint { v.set_actor(i); }
                let legal = v.legal();
                if legal.is_empty() { return Err("empty movement menu"); }
                ponder::check()?;
                let collect = plan.refine || plan.kinds || plan.scan > 0 || plan.hex.is_some();
                if deep::tracing() || deep::reviewing_actor(&v) || collect { vote_weighted::RANK_LOG.with(|x| x.replace(Some(Default::default()))); }
                let mut choices = cheap_candidates(&v, seed, &legal, per);
                if collect { ranked.collect(i, &legal); }
                if !collect && plan.sweep.is_some() { ranked.0.push((i, legal.clone())); }
                if deep::reviewing_actor(&v) { deep::review_rank(&v, &legal, per); }
                if deep::tracing() { deep::ranking(&v, &legal, per, &choices); }
                ponder::check()?;
                if i == first && finished.is_none() {
                    *finished = choices.first().map(|&m| (i,m));
                }
                if plan.guard > 0 && i == first {
                    if let Some(b) = vote_weighted::checked_menu(&v, seed, true, legal.clone())?.ballot {
                        *finished = Some((i,legal[b.winner]));
                        let mut led = vec![legal[b.winner]];
                        let others = b.ids.iter().filter(|_| plan.guard > 1).map(|&k| legal[k]).collect::<Vec<_>>();
                        for m in others.into_iter().chain(choices) { if !led.iter().any(|x| x.same_end(&m)) { led.push(m); } }
                        choices = led;
                    }
                }
                if plan.swap_hex != 0 {
                    exchange.collect(&v, seed, &legal, &choices, per);
                }
                let ordinary = plan.swap_hex == 0 && (plan.extra || (plan.extra_last && !joint));
                if ordinary || plan.flank || plan.arcguard || plan.brawl {
                    let lap = audit::lap();
                    let extras = move_extras(&v, &legal, ordinary, plan);
                    audit::add(5, lap);
                    for (k, tag) in extras {
                        if deep::tracing() { deep::source(i, &legal[k], tag); }
                        audit::offer(i, &legal[k], audit::extra_bit(tag), 0);
                        if !choices.iter().any(|m| m.same_end(&legal[k])) { choices.push(legal[k]); }
                    }
                }
                out.extend(choices.into_iter().map(|m| (i, m)));
            }
        } else if joint {
            let own = s.own();
            let first = s.pick_from(&own, move_planner::activation_rule(10));
            let mut units = vec![first];
            units.extend(own.into_iter().filter(|&i| i != first));
            let mut per = w.k.div_ceil(units.len()).max(3).max(plan.each as usize);
            if let Some(b) = breadth(s, false) {
                units.truncate(b.units);
                per = b.moves;
            }
            for (index, i) in units.into_iter().enumerate() {
                let mut v = s.clone();
                v.set_actor(i);
                let legal = v.legal();
                if legal.is_empty() {
                    return Err("empty joint menu");
                }
                let choices = if index > 0 && council_cfg().cheap_others {
                    cheap_candidates(&v, seed, &legal, per)
                } else {
                    let vote = vote_weighted::checked_menu(&v, seed, true, legal.clone())?;
                    if index == 0 { *finished = Some((i,vote.path.0)); }
                    ranked_ids(&v,seed,&legal,10,per,vote.path.0,vote.ballot)
                };
                ponder::check()?;
                for m in choices {
                    if !legal.contains(&m) {
                        return Err("illegal joint proposal");
                    }
                    out.push((i, m));
                }
            }
        } else {
            let legal = s.legal();
            if legal.is_empty() {
                return Err("empty movement menu");
            }
            let base = vote_weighted::checked_menu(s, seed, true, legal.clone())?;
            *finished = Some((s.actor(),base.path.0));
            if let Some(b) = base.ballot {
                audit_ballot(s, &legal, &b);
                let mut ids = vec![b.winner];
                let add = |ids: &mut Vec<usize>, i: usize| {
                    if !ids.iter().any(|&j| {
                        legal[j].same_end(&legal[i])
                    }) {
                        ids.push(i)
                    }
                };
                for &i in &b.ids {
                    add(&mut ids, i);
                }
                let lap = audit::lap();
                let ranking = vote_weighted::ranked_menu(s, seed, w.k, &legal);
                audit::add(4, lap);
                for (place, &i) in ranking.iter().enumerate() { audit::offer(s.actor(), &legal[i], audit::RANK, place); }
                for i in ranking {
                    if ids.len() >= w.k.max(b.ids.len()) {
                        break;
                    }
                    add(&mut ids, i);
                }
                if w.extra && !plan.bare {
                    let lap = audit::lap();
                    let extras = wide_extras(s, &legal);
                    audit::add(5, lap);
                    for (i, tag) in extras {
                        audit::offer(s.actor(), &legal[i], audit::extra_bit(tag), 0);
                        add(&mut ids, i);
                    }
                }
                if let Some(b) = breadth(s, false) {
                    ids.truncate(b.units * b.moves);
                }
                out.extend(ids.into_iter().map(|i| (s.actor(), legal[i])));
            } else {
                if !legal.contains(&base.path.0) {
                    return Err("illegal single proposal");
                }
                out.push((s.actor(), base.path.0));
            }
        }
        if out.is_empty() {
            return Err("no movement candidate");
        }
        if plan.each > 0 && breadth(s, plan.quick > 0).is_none() {
            fill_floor(s, seed, &mut out, plan.each as usize);
        }
        if plan.add != 0 {
            let lap = audit::lap();
            let sights = (plan.add & search_plan::ADD_WAY != 0).then(|| contact::Sights::new(s, s.team()));
            for i in offer_actors(s, joint) {
                let mut v = s.clone();
                if joint { v.set_actor(i); }
                let legal = v.legal();
                let first = out.iter().find(|c| c.0 == i).map(|c| c.1);
                for (m, bit) in added_moves(&v, seed, &legal, plan.add, first, sights.as_ref()) {
                    audit::offer(i, &m, bit, 0);
                    if !out.iter().any(|c| c.0 == i && c.1.same_end(&m)) { out.push((i, m)); }
                }
            }
            audit::add(5, lap);
        }
        crate::victory::offers(s, joint, &mut out);
        if s.board.has_bld() && out.iter().any(|c| c.1.run_path.fails() != 0) {
            let offered = std::mem::take(&mut out);
            for (i, m) in offered {
                let m = bot_sim::bldmove6::honest(&s.board, &s.mechs, i, m);
                if !out.contains(&(i, m)) { out.push((i, m)); }
            }
        }
        for &(actor, candidate) in &out {
            if candidate.run_path.attack().is_some() {
                let mut positioned = s.clone();
                positioned.set_actor(actor);
                check_path(&positioned, actor, candidate)?;
            }
        }
        Ok(out)
    }

    // This guard ends before the first search worker starts.
    mod forecast {
        use super::*;
        thread_local! {
            static BOUND:std::cell::RefCell<Option<Vec<Mech>>> = const {std::cell::RefCell::new(None)};
        }
        struct Previous(Option<Vec<Mech>>);
        impl Drop for Previous {
            fn drop(&mut self) { BOUND.with(|v|{v.replace(self.0.take());}); }
        }
        pub(super) fn with_orders<T>(s:&PublicState, f:impl FnOnce()->T)->T {
            let prior=s.mechs.iter().any(|m|m.charge.is_some()).then(||s.mechs.clone());
            let _guard=Previous(BOUND.with(|v|v.replace(prior)));
            f()
        }
        pub(crate) fn evaluate(s:&mut PublicState,team:u8,seed:u64,n:usize)->f64 {
            let plan = search_plan::plan();
            let _dice = bot_sim::keyed_dice::Vote::enter(plan.vote.then_some(seed));
            if !s.mechs.iter().any(|m|m.charge.is_some_and(|o|o.mp_spent==0)) {
                return position_eval::evaluate_after_moves(s,team,seed,n);
            }
            let ready=s.before_fire(seed);
            let s=ready.as_ref().unwrap_or(&*s);
            let shots=move_planner::ShotOrders::queen(s);
            let mut resolve=s.clone();
            BOUND.with(|slot|{
                let binding=slot.borrow();
                let actual=binding.as_ref().expect("unbound projected attack");
                let public=phase_history::movement_view(actual).expect("invalid bound movement");
                let rows=phase_history::public_cd(&s.board,actual).expect("invalid displacement order");
                assert_eq!(public.len(),s.mechs.len());
                for row in &rows {
                    let i=row.actor;
                    let a=&public[i];
                    let b=&mut resolve.mechs[i];
                    assert_eq!((a.id,a.team,a.pos,a.facing),(b.id,b.team,b.pos,b.facing));
                    assert_eq!(public[row.target].id,s.mechs[row.target].id);
                    let observed=b.charge.as_mut().expect("missing prior order");
                    let expected=a.charge.unwrap();
                    assert_eq!((observed.target_idx,observed.target_pos,observed.from,observed.dfa,
                                observed.mp_spent,observed.seq,observed.forced_miss,observed.cancelled),
                               (row.target,expected.target_pos,expected.from,row.dfa,
                                0,expected.seq,false,false));
                    observed.mp_spent=actual[i].charge.unwrap().mp_spent;
                }
            });
            phase_history::check_cd_state(&resolve.board,&resolve.mechs).expect("unmatched forecast order");
            position_eval::score_orders(&mut resolve,team,&shots,seed,n)
        }
    }
    pub(super) use forecast::evaluate as forecast_score;
    mod proposals {
        include!("proposals.rs");
    }
    mod team_play { include!("team_play.rs"); }
    pub(crate) mod exposure { include!("exposure.rs"); }
    pub(super) mod deep {
        include!("audit_deep.rs");
        include!("movement_trace.rs");
        include!("move_review.rs");
    }

    /// What tells two positions of the playouts apart: the units as the mover sees them, and the rest in print.
    /// The key of the cache is `format!("{units:?}{rest}")`, which `vote_weighted::FastStore` never writes out.
    pub(super) fn cache_key(s:&PublicState)->Checked<(Vec<Mech>,String)> {
        // Validate the geometry and keep the projected order. The original
        // target hex and posture still determine DFA height after displacement.
        phase_history::public_cd(&s.board,&s.mechs)?;
        let rows=phase_history::movement_view(&s.mechs)?;
        let mut focus=[None,None];
        focus[s.team() as usize]=s.focus[s.team() as usize];
        let mut rest=format!("|{:?}|{:?}",s.order,focus);
        // What a playout has broken: two boards of one request differ in nothing else that a move asks.
        if s.board.has_bld(){
            let standing:Vec<_>=(0..s.board.hexes.len()).filter_map(|i|{let b=s.board.bld_at(i);(b.class!=0).then_some((i,b.doomed))}).collect();
            rest.push_str(&format!("|B{:?}",standing));
        }
        if s.board.mines.active() { rest.push_str(&format!("|{:?}", s.board.mines.visible(s.team()))); }
        Ok((rows,rest))
    }

    pub(super) fn check_path(s:&PublicState,i:usize,m:MoveCandidate)->Checked<()> {
        if s.order.first()!=Some(&i) {
            return Err("unavailable movement");
        }
        check_path_in(s,i,m,&s.legal())
    }

    /// A simulated entry can collapse a building while the units finish
    /// in the same positions. Keep legal menus only for one terrain state.
    #[derive(Default)]
    pub(super) struct Menus {
        kept: std::collections::HashMap<u64, Vec<(Vec<Mech>, usize, std::sync::Arc<Vec<MoveCandidate>>)>>,
        terrain: Option<Board>,
        bytes: usize,
    }
    impl Menus {
        /// Units and menus kept for one decision, at most.
        const ROOM: usize = 32 << 20;
        fn for_board(&mut self, board: &Board) {
            if !board.has_bld() && self.terrain.is_none() { return; }
            if self.terrain.as_ref().is_some_and(|b| b.width == board.width && b.height == board.height
                && b.switches == board.switches && b.hexes == board.hexes && b.structures_of() == board.structures_of()) {
                return;
            }
            self.kept.clear();
            self.bytes = 0;
            self.terrain = board.has_bld().then(|| board.clone());
        }
        fn of(this: &std::sync::Mutex<Self>, s: &PublicState) -> std::sync::Arc<Vec<MoveCandidate>> {
            let Some(&actor) = s.order.first() else { return Default::default() };
            if s.board.mines.active() { return std::sync::Arc::new(s.legal()); }
            let glance = s.mechs.iter().fold(actor as u64, |h, m| (h ^ (u64::from(m.id) | (m.pos.x as u16 as u64) << 8 | (m.pos.y as u16 as u64) << 24
                | u64::from(m.facing) << 40 | u64::from(m.prone) << 43 | u64::from(m.alive) << 44 | u64::from(m.hexes_moved) << 45
                | (m.heat as u16 as u64) << 53)).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29));
            {
                let mut cache = this.lock().unwrap();
                cache.for_board(&s.board);
                if let Some(found) = cache.kept.get(&glance).and_then(|row| row.iter().find(|x| x.1 == actor && x.0 == s.mechs)) {
                    #[cfg(feature = "check_hits")]
                    assert_eq!(*found.2, s.legal());
                    return found.2.clone();
                }
            }
            let made = std::sync::Arc::new(s.legal());
            let size = std::mem::size_of_val(&s.mechs[..]) + std::mem::size_of_val(&made[..]);
            let mut this = this.lock().unwrap();
            // Another worker can have installed a different terrain while we searched.
            this.for_board(&s.board);
            if this.bytes + size <= Self::ROOM {
                this.bytes += size;
                this.kept.entry(glance).or_default().push((s.mechs.clone(), actor, made.clone()));
            }
            made
        }
    }

    pub(super) fn check_path_in(s:&PublicState,i:usize,m:MoveCandidate,legal:&[MoveCandidate])->Checked<()> {
        if s.order.first()!=Some(&i) || !legal.contains(&m) {
            return Err("unavailable movement");
        }
        if let Some((kind,target))=m.run_path.attack() {
            use bot_sim::charge_dfa;
            if !matches!(kind,charge_dfa::CHARGE|charge_dfa::DFA) || target>=s.mechs.len()
                || s.mechs[i].mwin.is_some() || !charge_dfa::target_ok(&s.mechs,i,target) {
                return Err("invalid displacement target");
            }
        }
        Ok(())
    }

    fn step(s:&mut PublicState,i:usize,m:MoveCandidate,dice:&mut Rng)->Checked<()> {
        step_known(s,i,m,dice,None)
    }
    fn step_known(s:&mut PublicState,i:usize,m:MoveCandidate,dice:&mut Rng,menus:Option<&std::sync::Mutex<Menus>>)->Checked<()> {
        phase_history::check_cd_state(&s.board,&s.mechs)?;
        match menus {
            Some(kept) => check_path_in(s,i,m,&Menus::of(kept,s))?,
            None => check_path(s,i,m)?,
        }
        if m.run_path.attack().is_some() {
            // A failed approach may consume dice and leave the actor in an open move window.
            phase_history::apply_cd_move(&mut s.board,&mut s.mechs,&mut s.order,i,m,dice)?;
        } else {
            apply_move(&mut s.board,&mut s.mechs,i,m,dice);
            if s.mechs[i].charge.is_some(){return Err("unexpected charge or DFA");}
            if !s.mechs[i].mid_move(){s.order.remove(0);}
            drop_dead(s);
        }
        if overlap(s) {return Err("unresolved movement overlap");}
        Ok(())
    }

    // Pending actors never see the other side's hidden passes or bins. Resolve only after the schedule ends.
    fn simulated_fire(s: &mut PublicState, observer: u8, loser: u8, dice: &mut Rng) -> Checked<bot_sim::other_targets::round::Charges> {
        simulated_orders(s, observer, loser)?;
        let charges=phase_history::resolve_with_targets(&mut s.board, &mut s.mechs, &alternating_turns::declared(), dice);
        // A structure may have come down in the phase: such a board is registered again as after a fire.
        if !fire_smoke::end_ranged_phase(&mut s.board).is_empty() || s.board.has_bld() {
            los::set_model_board(Some(&s.board));
        }
        Ok(charges)
    }

    fn simulated_orders(s: &mut PublicState, observer: u8, loser: u8) -> Checked<()> {
        if !s.order.is_empty()
            || s.mechs
                .iter()
                .any(|m| m.mid_move())
        {
            return Err("unfinished movement");
        }
        phase_history::check_cd_state(&s.board, &s.mechs)?;
        let turns = alternating_turns::fire_turns(&s.mechs, loser, 1 - loser);
        let mut private = alternating_turns::blind::Phase::start(&s.mechs);
        for (n, side) in turns.into_iter().enumerate() {
            if let Some(phase) = &mut private { phase.enter(&mut s.mechs, side); }
            ponder::check()?;
            let p = phase_history::capture_prefix(&s.mechs, side).for_initiative(loser);
            if private.is_none() && p.turns_used().iter().sum::<usize>() != n {
                return Err("unexpected modeled history");
            }
            let (plan, proposal) = phase_history::with_prefix(&s.board, &p, || {
                let mut projected = s.clone();
                projected.mechs = phase_history::fire_view(&s.mechs)?;
                let policy = view(&projected, observer, side);
                phase_history::check_planning(&s.board, &policy.mechs, &p)?;
                let pool = alternating_turns::fire_pool(&policy.mechs, side, p.declared());
                if pool.is_empty() {
                    return Err("empty modeled pool");
                }
                let mut masked = policy.clone();
                masked.mechs = alternating_turns::view(&s.board, &policy.mechs, p.declared(), side).0;
                masked.focus[side as usize] =
                    masked.focus[side as usize].filter(|&i| masked.mechs[i].alive);
                let mut plan = council_fire::pending_rows(&policy, queen::fire(&masked, side))?;
                ponder::check()?;
                bot_sim::bot::free_arms_for_physical_all(&s.board, &policy.mechs, &mut plan);
                let i = alternating_turns::pick_next(&s.board, &policy.mechs, &plan, &pool);
                let d = plan
                    .iter()
                    .find(|d| d.attacker_idx == i)
                    .copied()
                    .unwrap_or(hold(i));
                let d = phase_history::fit_ammo(&s.board, &policy.mechs, d);
                phase_history::check_proposal(&policy.mechs, &d)?;
                phase_history::check_volley(&policy.mechs[i], &d, &[])?;
                Ok((plan, d))
            })?;
            phase_history::publish(&s.board, &mut s.mechs, proposal, &plan, BinPolicy::Drain);
        }
        if let Some(phase) = private { phase.finish(&mut s.mechs); }
        Ok(())
    }

    /// The later movers' moves of one simulated round, by unit and by which of its turns in the round.
    type Script = Vec<((usize, usize), MoveCandidate)>;
    /// Whether a simulated round writes its later movers' moves down, or repeats written ones where they are still legal.
    #[derive(Clone, Copy)]
    /// `Next`: which of our units takes the turn on hand, one of the seat's own or a Mek of ours that another plays.
    enum Told<'a> { No, Next(Option<usize>), Pair(usize, MoveCandidate), Keep(&'a std::sync::Mutex<Script>), Follow(&'a Script) }

    /// More candidates from a quick look at many legal moves (`search_plan::Plan::scout`). What makes a candidate dear is that every later
    /// mover plans its move again after it. Here they repeat what they did after `first`, so a move costs one resolution of the round;
    /// the best `keep` by that look become candidates, and the search then plays them in full. Looked at: for every Mek that may move its
    /// best standing ends by Pretender's score and as many drawn from all its ends, 12 for each candidate wanted.
    fn scout(s: &PublicState, v: &PublicState, ctx: &phase_history::Prefix, w: &SearchConfig, menus: &std::sync::Mutex<Menus>, joint: bool, seed: u64,
             have: &[(usize, MoveCandidate)], keep: usize) -> Checked<Vec<(usize, MoveCandidate)>> {
        let plan = search_plan::plan();
        let mut rng = Rng::new(seed ^ 0x5c0_07a1);
        let seeds = [rng.next_u64()];
        let first = have[0];
        let written = std::sync::Mutex::new(vec![]);
        let ends = if plan.keyed { 2 } else { 1 };
        leaf(s, ctx, first.0, first.1, (first.1.boost != 0).then_some(0u8), plan.dice(&seeds, 0), w, (1, 0, false), Told::Keep(&written), menus, None, None)?;
        let mut script = written.into_inner().unwrap();
        script.push(((first.0, 1), first.1));
        let units = offer_actors(v, joint);
        let each = (12 * keep).div_ceil(2 * units.len()).max(2);
        let mut pool: Vec<(usize, MoveCandidate)> = vec![];
        for &i in &units {
            let mut u = v.clone();
            if joint { u.set_actor(i); }
            let mut by_end: std::collections::HashMap<(Coord, u8), MoveCandidate> = std::collections::HashMap::new();
            for m in u.legal() {
                if m.end_prone || m.boost != 0 || m.run_path.attack().is_some() { continue; }
                let o = by_end.entry((m.dest, m.facing)).or_insert(m);
                if (m.tmm(), -i32::from(m.heat)) > (o.tmm(), -i32::from(o.heat)) { *o = m; }
            }
            let mut ends_of: Vec<MoveCandidate> = by_end.into_values().collect();
            ends_of.sort_by_key(|m| (m.dest.x, m.dest.y, m.facing));
            ends_of.retain(|m| !have.iter().any(|c| c.0 == i && c.1.same_end(m)));
            let mut scored: Vec<(f32, MoveCandidate)> = ends_of.iter().map(|m| (bot_sim::bot::score_move_candidate(&u.board, &u.mechs, i, m), *m)).collect();
            scored.sort_by(|a, b| b.0.total_cmp(&a.0));  // stable: equal scores stay in the order of the hexes
            let mut rest: Vec<MoveCandidate> = scored.split_off(each.min(scored.len())).into_iter().map(|x| x.1).collect();
            pool.extend(scored.into_iter().map(|x| (i, x.1)));
            for k in 0..each.min(rest.len()) {
                let other = k + (rng.next_u64() % (rest.len() - k) as u64) as usize;
                rest.swap(k, other);
                pool.push((i, rest[k]));
            }
        }
        if pool.is_empty() { return Ok(vec![]); }
        let played = parallel_map(pool.len(), &s.board, |x| leaf(s, ctx, pool[x].0, pool[x].1, None, plan.dice(&seeds, 0), w, (ends, 0, false), Told::Follow(&script), menus, None, None));
        let played = without_failures(played, 1)?;
        let mut order: Vec<usize> = (0..pool.len()).collect();
        order.sort_by(|&a, &b| played[b].total_cmp(&played[a]).then(a.cmp(&b)));
        Ok(order.into_iter().take(keep).map(|k| pool[k]).collect())
    }

    #[cfg(test)]
    mod round_checks { include!("round_checks.rs"); }

    #[allow(clippy::too_many_arguments)]
    fn leaf(s0: &PublicState, ctx: &phase_history::Prefix, actor: usize, first: MoveCandidate, failing: Option<u8>, dice: (u64, Option<Mode>),
            w: &SearchConfig, ends: (u32, u32, bool), told: Told, menus: &std::sync::Mutex<Menus>, follow: Option<&[(usize, contact::Way)]>,
            until: Option<std::time::Instant>) -> Checked<f64> {
        rest_of_round(s0, ctx, Some((actor, first)), failing, dice, w, ends, told, menus, follow, until)
    }

    /// One simulated round from this turn on. Without a `first` move the policy plays every turn, whichever side's comes next.
    #[allow(clippy::too_many_arguments)]
    fn rest_of_round(
        s0: &PublicState,
        ctx: &phase_history::Prefix,
        first: Option<(usize, MoveCandidate)>,
        failing: Option<u8>,
        (seed, mode): (u64, Option<Mode>),
        w: &SearchConfig,
        (ends, rolls, vary): (u32, u32, bool),
        told: Told,
        menus: &std::sync::Mutex<Menus>,
        follow: Option<&[(usize, contact::Way)]>,
        until: Option<std::time::Instant>,
    ) -> Checked<f64> {
        // The scout's first sample calls leaf directly, outside parallel_until.
        let _rounds = bot_sim::direct::in_rounds();
        let _dice = Keyed::enter(mode);
        let loser = ctx.initiative_loser().ok_or("missing public initiative")?;
        let team = ctx.observer();
        phase_history::with_prefix(&s0.board, ctx, || {
            let mut s = s0.clone();
            let mut dice = Rng::new(seed);
            let mut policy = Rng::new(seed ^ 0x6158_8C0C_A11C_E5ED);
            if let Some((actor, first)) = first {
                if s.team() != team || !s.eligible().contains(&actor) {
                    return Err("wrong candidate actor");
                }
                if s.mechs[s.actor()].mid_move() {
                    if actor != s.actor() {
                        return Err("changed actor inside window");
                    }
                } else {
                    s.set_actor(actor);
                }
                split(&mut dice, For::Move, actor, 0);
                bot_sim::boosters::decide_next(failing);
                let done = step_known(&mut s, actor, first, &mut dice, Some(menus));
                bot_sim::boosters::decide_next(None);
                done?;
            }
            let mut count = 1;
            let mut turns = [0usize; bot_sim::mech::MOST_UNITS];
            while !s.order.is_empty() && result(&s) == "truncated" {
                if ponder::expired(until) { return Err("out of time"); }
                if count >= 4 * bot_sim::mech::MOST_UNITS {
                    return Err("movement window limit");
                }
                phase_history::check_cd_state(&s.board, &s.mechs)?;
                let mut projected = s.clone();
                projected.mechs = phase_history::movement_view(&s.mechs)?;
                let mut v = view(&projected, team, s.team());
                if !v.mechs[v.actor()].mid_move() {
                    playout_activate(&mut v, team, 11, 11, &w.mc);
                    // The variety arm spends two endings per extra forecast.
                    // On either side, sometimes try the next least mobile Mek
                    // when it has nearly the same reach. No opponent identifier.
                    if vary && mix(seed, count as u64) % 3 == 0 {
                        let mut rest = v.eligible();
                        rest.retain(|&i| i != v.actor());
                        if !rest.is_empty() {
                            let second = v.pick_from(&rest, move_planner::activation_rule(11));
                            let speed = |i: usize| {
                                let m = &v.mechs[i];
                                i32::from(m.effective_run_mp().max(m.effective_jump_mp() + 1))
                            };
                            if speed(second) <= speed(v.actor()) + 2 { v.set_actor(second); }
                        }
                    }
                    // Respect the public slots. The generic enemy sees the first
                    // move, never the intention. A continuation keeps its actor.
                    if let (Told::Next(who), 1) = (told, count) {
                        let pool = match who { Some(i) => vec![i], None => v.own() };
                        if pool.is_empty() { return Err("no unit for the turn"); }
                        v.set_actor(v.pick_from(&pool, move_planner::activation_rule(11)));
                    }
                    if let Told::Pair(friend, _) = told {
                        if v.team() == team && turns[friend] == 0 && v.order.contains(&friend) {
                            v.set_actor(friend);
                        }
                    }
                    s.set_actor(v.actor());
                }
                // A unit's later decisions of the round, after a fall for example, get streams of their own.
                turns[v.actor()] += 1;
                split(&mut policy, For::Policy, v.actor(), turns[v.actor()]);
                split(&mut dice, For::Move, v.actor(), turns[v.actor()]);
                let mine = (v.actor(), turns[v.actor()]);
                let repeated = match told {
                    Told::Pair(friend, intention) if mine == (friend, 1) && !v.mechs[friend].mid_move() => {
                        // A reply may block the route. Recheck it on this board,
                        // otherwise let the usual mover replan here.
                        let legal = Menus::of(menus, &s);
                        legal.contains(&intention).then_some(intention)
                            .or_else(|| legal.iter().copied().find(|m| m.same_end(&intention)
                                && m.run_path.attack() == intention.run_path.attack()))
                    }
                    Told::Follow(script) => script.iter().find(|x| x.0 == mine).map(|x| x.1)
                        .filter(|m| m.run_path.attack().is_none() && m.boost == 0 && Menus::of(menus, &s).contains(m)),
                    _ => None,
                };
                // `group` of contact.rs: after an approach the side's other Meks take their own way to a shot, if they have one.
                let way = follow.filter(|_| s.team() == team && !s.mechs[v.actor()].mid_move()).and_then(|ways| ways.iter().find(|x| x.0 == v.actor()));
                let m = match repeated.or_else(|| way.and_then(|x| x.1.best(&Menus::of(menus, &s)).copied())) {
                    Some(m) => m,
                    // Both sides use policy 11. Share the legality check's menu only
                    // for an identical public state. No hidden orders enter the planner.
                    None => {
                        let sample = v.team() != team && exposure::model() == 2;
                        let ordinary = vote_weighted::with_legal(&v, policy.next_u64(), sample, || {
                            if v.mechs == s.mechs { (*Menus::of(menus, &v)).clone() } else { v.legal() }
                        });
                        exposure::reply(&v, team, mode, ordinary, menus)
                    }
                };
                if let Told::Keep(script) = told { script.lock().unwrap().push((mine, m)); }
                step_known(&mut s, v.actor(), m, &mut dice, Some(menus))?;
                count += 1;
            }
            if result(&s) == "truncated" {
                steps6::before_fire(&mut s.board, &mut s.mechs, loser, &mut steps6::Shared, &mut dice);
            }
            if result(&s) == "truncated" && (ends > 1 || rolls > 0 || mode.is_some_and(|m| m.heads)) {
                if deep::tracing() && mode.is_some_and(|m| m.sample == 0) && failing.unwrap_or(0) == 0 {
                    if let Some((actor, m)) = &first { deep::first_order(*actor, m, seed); }
                }
                return several_ends(s, team, loser, w, mode.ok_or("ends need dice by purpose")?, ends, rolls, &mut dice, until);
            }
            let mut others=0.;
            if result(&s) == "truncated" {
                let charges = simulated_fire(&mut s, team, loser, &mut dice)?;
                others=charges.fire;
                combat::end_attack_phase(&mut s.mechs);
                steps6::before_physical(&s.board, &mut s.mechs, loser, &mut steps6::Shared);
                phase_history::physical_continuation(&mut s.board, &mut s.mechs, loser, &mut dice)?;
                others-=charges.finish(&mut s.board, &mut s.mechs, &mut dice).pending_swarm;
            } else {
                combat::settle_displacements(&mut s.board, &mut s.mechs, &mut dice);
            }
            steps6::end_round(&mut s.board, &mut s.mechs, loser, &mut steps6::Shared, &mut dice);
            let value=worth(s, team, w)?;
            Ok(with_others(value, others))
        })
    }

    /// The value of a position after a volley that could have killed `heads` through the head (`keyed_dice::Mode::heads`): each such
    /// kill by its chance.
    pub(super) fn through_heads(s: PublicState, heads: &[(usize, f64)], value: impl Fn(PublicState) -> Checked<f64>) -> Checked<f64> {
        let lost: Vec<_> = heads.iter().filter(|h| s.mechs[h.0].alive).map(|&(i, chance)| {
            let mut t = s.clone();
            t.mechs[i].alive = false;
            (chance, t)
        }).collect();
        let v = value(s)?;
        let mut sum = v;
        for (chance, t) in lost { sum += chance * (value(t)? - v); }
        Ok(sum)
    }

    /// Points dealt to units that are no Meks, less what a squad on a Mek will do, beside a position's value. The leaf knows Meks only.
    fn with_others(value: f64, points: f32) -> f64 {
        if points == 0. { value } else { (value + f64::from(points) * 0.004).clamp(-1., 1.) }
    }

    /// The end of a simulated round for `team`.
    fn worth(mut s: PublicState, team: u8, w: &SearchConfig) -> Checked<f64> {
        if crate::victory::active() {
            s.mechs = phase_history::attack_view(&s.mechs)?;
            if let Some(v) = crate::victory::score(&s, team) { return Ok(v); }
        }
        Ok(match result(&s) {
            "north" => if team == 0 { 1. } else { -1. },
            "south" => if team == 1 { 1. } else { -1. },
            "draw" => 0.,
            _ => {
                s.mechs = phase_history::attack_view(&s.mechs)?;
                wide_leaf(&s, team, w)
            }
        })
    }

    /// The round from the first shot on, `ends` times with other dice from the same moves and orders. With `rolls` the volley is thrown
    /// so many times more, and what the played one was worth above their mean is taken off: luck, zero on average.
    fn several_ends(s0: PublicState, team: u8, loser: u8, w: &SearchConfig, mode: Mode, ends: u32, rolls: u32, dice: &mut Rng, until: Option<std::time::Instant>) -> Checked<f64> {
        let mut s0 = s0;
        simulated_orders(&mut s0, team, loser)?;
        let orders = alternating_turns::Orders::now();
        if deep::tracing() && mode.sample == 0 { deep::exchange(&s0, orders.shots()); }
        let volley = |k: u32, dice: &mut Rng| {
            let mut s = s0.clone();
            let _orders = orders.again();
            let mode = Mode { key: if k == 0 { mode.key } else { mix(mode.key, u64::from(k)) }, sample: mode.sample * (ends + rolls) + k, ..mode };
            let guard = Keyed::enter(Some(mode));
            split(dice, For::Move, usize::from(u16::MAX), 0);
            let charges = phase_history::resolve_with_targets(&mut s.board, &mut s.mechs, orders.shots(), dice);
            // Or a structure may have come down.
            let lit = !fire_smoke::end_ranged_phase(&mut s.board).is_empty() || s.board.has_bld();
            combat::end_attack_phase(&mut s.mechs);
            (s, lit, guard, charges)
        };
        // All endings use the same independent correction sample. Its head
        // events belong only to that sample, never to the next played volley.
        let mut correction = None;
        let mut sum = 0.;
        for k in 0..ends {
            if ponder::expired(until) { return Err("out of time"); }
            let (mut s, lit, _dice, charges) = volley(k, dice);
            let heads = bot_sim::keyed_dice::take_fatal_heads();
            if lit { los::set_model_board(Some(&s.board)); }
            let after = if rolls > 0 { Some(worth(s.clone(), team, w)) } else { None };
            let done = ponder::check().and_then(|_| {
                steps6::before_physical(&mut s.board, &mut s.mechs, loser, &mut steps6::Shared);
                phase_history::physical_continuation(&mut s.board, &mut s.mechs, loser, dice)
            });
            let mut others=charges.fire;
            if !ponder::cancelled() {
                others-=charges.finish(&mut s.board, &mut s.mechs, dice).pending_swarm;
                steps6::end_round(&mut s.board, &mut s.mechs, loser, &mut steps6::Shared, dice);
            }
            let done = done.and_then(|v| ponder::check().map(|_| v));
            let v = done.and_then(|_| through_heads(s, &heads, |s| worth(s, team, w)));
            if lit { los::set_model_board(Some(&s0.board)); }
            let value=v?;
            sum += with_others(value, others);
            if let Some(Ok(after)) = after {
                let mean = if let Some(v) = correction { v } else {
                    let mut mean = 0.;
                    for r in 0..rolls {
                        let (s, lit, _dice, _) = volley(ends + r, dice);
                        // Like "after", score the actual non-head position.
                        bot_sim::keyed_dice::take_fatal_heads();
                        if lit { los::set_model_board(Some(&s.board)); }
                        let v = worth(s, team, w);
                        if lit { los::set_model_board(Some(&s0.board)); }
                        mean += v? / f64::from(rolls);
                    }
                    correction = Some(mean);
                    mean
                };
                sum -= after - mean;
            }
        }
        Ok(sum / f64::from(ends))
    }

    /// Whether a unit that is no Mek should take this turn instead of a Mek. The arms: the position as it is, then twice with that turn
    /// gone and that unit where it would go now, first with our Meks next, then with our Meks last (`others_first`). Every turn of every arm is played by the same policy on the same dice, so the
    /// difference is what the enemy's moves in between are worth to our Meks, less what the other unit loses by going before them.
    /// The first seeds choose between the two ways to wait, the others judge the chosen one.
    pub fn waits(mut arms: [PublicState; 3], loser: u8, seed: u64) -> Checked<bool> {
        const CHOOSE: usize = 8;
        const JUDGE: usize = 24;
        arms[0] = input(&arms[0], loser)?;
        arms[1].focus = arms[0].focus;
        arms[2].focus = arms[0].focus;
        let _guard = Local::enter();
        let w = cur_wide();
        let ctx = context(&arms[0], loser)?;
        let plan = search_plan::plan();
        let mut rng = Rng::new(seed ^ 0x3a17_0c5d);
        let seeds: Vec<_> = (0..CHOOSE + JUDGE).map(|_| rng.next_u64()).collect();
        let menus = std::sync::Mutex::new(Menus::default());
        let play = |of: &[usize], from: usize, n: usize| -> Checked<Vec<f64>> {
            let flat = parallel_map(of.len() * n, &arms[0].board, |x| {
                rest_of_round(&arms[of[x / n]], &ctx, None, None, plan.dice(&seeds, from + x % n), w, (plan.ends, plan.luck, false), Told::No, &menus, None, None)
            });
            Ok(without_failures(flat, n)?.chunks(n).map(|v| v.iter().sum::<f64>() / n as f64).collect())
        };
        let look = play(&[1, 2], 0, CHOOSE)?;
        let arm = if look[1] > look[0] { 2 } else { 1 };
        let v = play(&[0, arm], CHOOSE, JUDGE)?;
        if env::var("BOT_MOVE_LOG").is_ok_and(|v| v == "1") { eprintln!("WAIT-LOG\t{arm}\t{:.4}\t{:.4}", v[0], v[1]); }
        Ok(v[1] > v[0])
    }

    /// Whether `ally`, a Mek of ours that another plays, should take this turn instead of one of the seat's own. Both ways are played by the
    /// same policy on the same dice, and the turns after it are the same.
    pub fn goes_first(raw: &PublicState, ally: usize, loser: u8, seed: u64) -> Checked<bool> {
        const ROUNDS: usize = 24;
        let s = input(raw, loser)?;
        if !s.mechs.get(ally).is_some_and(|m| m.ally) || !s.eligible().contains(&ally) { return Err("no turn of an ally"); }
        let _guard = Local::enter();
        let w = cur_wide();
        let ctx = context(&s, loser)?;
        let plan = search_plan::plan();
        let mut rng = Rng::new(seed ^ 0x3a17_0c5d);
        let seeds: Vec<_> = (0..ROUNDS).map(|_| rng.next_u64()).collect();
        let menus = std::sync::Mutex::new(Menus::default());
        let flat = parallel_map(2 * ROUNDS, &s.board, |x| rest_of_round(&s, &ctx, None, None, plan.dice(&seeds, x % ROUNDS), w,
            (plan.ends, plan.luck, false), Told::Next((x >= ROUNDS).then_some(ally)), &menus, None, None));
        let v = without_failures(flat, ROUNDS)?;
        let mean = |k: usize| v[k * ROUNDS..(k + 1) * ROUNDS].iter().sum::<f64>();
        Ok(mean(1) > mean(0))
    }

    /// Full-roster audit. Use the search's own leaf, booster weights and
    /// common dice, independent of the dice used to nominate each path.
    pub(super) fn compare_moves(raw: &PublicState, loser:u8, seed:u64, moves:&[(usize, MoveCandidate)]) -> Checked<[f64;2]> {
        let s = input(raw, loser)?;
        let _guard = Local::enter();
        let ctx = context(&s, loser)?;
        let w = cur_wide();
        phase_history::with_prefix(&s.board, &ctx, || {
            let menus = std::sync::Mutex::new(Menus::default());
            let mut v = s.clone();
            v.mechs = phase_history::movement_view(&s.mechs)?;
            let field = deep::Field { s:&s, v:&v, ctx:&ctx, w, menus:&menus, joint:false, seed };
            let mut dice = Rng::new(seed ^ 0x79_4269_6577);
            let seeds: Vec<_> = (0..4).map(|_| dice.next_u64()).collect();
            let scores = deep::rolled(&field, moves, &seeds, 0, seeds.len(), None)?;
            Ok(std::array::from_fn(|i| scores[i].iter().sum::<f64>() / seeds.len() as f64))
        })
    }

    pub fn try_decide(s: &PublicState, loser: u8, seed: u64) -> Checked<Choice> {
        one_pass(s, loser, seed, ponder::Pass::default())
    }

    pub(super) fn one_pass(s: &PublicState, loser: u8, seed: u64, mut pass: ponder::Pass) -> Checked<Choice> {
        let mut public = input(s, loser)?;
        if !public.mechs[public.actor()].mid_move() {
            // The first unit of the side may be another player's.
            let own = public.own();
            if !own.contains(&public.actor()) {
                public.set_actor(*own.first().ok_or("no unit of its own may move")?);
            }
        }
        let s = &public;
        if !phase_history::active(phase_history::history_off()?)
            || attack_rules::no_cap()
            || game_rules::physical_no_cap()
            || !(0..13).all(|i| move_rules::on(1u16 << i))
            || !(0..29).all(|i| attack_rules::on(1u32 << i))
            || game_rules::mask() != u32::MAX
            || game_rules::options() != (game_rules::RulesOptions {
                declarations: if alternating_turns::blind::on() { game_rules::Declarations::BlindFire }
                    else { game_rules::Declarations::Alternating },
                ..game_rules::RulesOptions::from_switches()
            })
        {
            return Err("unsupported movement rules");
        }
        // Queen's search plays on other dice than those that will judge her pick. Without an answer of hers the menu stays as it is.
        let noted = audit::begin();
        let all = audit::lap();
        let voice = if search_plan::plan().voice && !pass.fallback {
            let lap = audit::lap();
            let found = {
                let _aside = audit::wanted().then(audit::aside);
                let mut hers = queen_plan::parse(queen_plan::BUNDLE);
                hers.search.falls = bot_sim::fall_risk::on();
                hers.search.direct = bot_sim::direct::mask();
                hers.search.heat_next = (bot_sim::direct::heat_next() * 100.0).round() as u8;
                let _on = hers.enter();
                try_decide(s, loser, seed ^ 0x0ee7_0ee7).ok().map(|c| (c.actor, c.movement))
            };
            audit::add(7, lap);
            found
        } else { None };
        // For the audit's close look only: what Queen's search would pick, when Council does not ask her.
        let look = noted.is_some() && audit::drawn(s, seed) && (search_plan::plan().quick == 0 || audit::setting("BOT_COUNCIL_AUDIT_QUEEN", 0.0) > 0.0);
        let queens = if look && voice.is_none() && search_plan::plan().quick == 0 {
            let _own = audit::own();
            let mut hers = queen_plan::parse(queen_plan::BUNDLE);
            hers.search.falls = bot_sim::fall_risk::on();
            hers.search.direct = bot_sim::direct::mask();
            hers.search.heat_next = (bot_sim::direct::heat_next() * 100.0).round() as u8;
            let _on = hers.enter();
            try_decide(s, loser, seed ^ 0x0ee7_0ee7).ok().map(|c| (c.actor, c.movement))
        } else { voice };
        let _guard = Local::enter();
        let w = cur_wide();
        if w.pol != 11
            || env_u32("BOT_SEARCH_ENEMY_MODEL", 11) != 11
            || w.mc.d != 1
            || w.leaf != 1
            || council_model() != 1
            || w.k != 12
            || w.budget != 48
            || !w.margin.is_finite()
            || move_planner::activation_index()
        {
            return Err("Council's search settings are fixed");
        }
        let ctx = context(s, loser)?;
        // The next pass may replace nominees or clear its scores. Save the
        // actual move, not an index that might name a new nominee by then.
        let keep_completed = bot_sim::stability() && pass.evidence.is_none();
        let mut finished = voice;
        let mut rung = false;
        let answer = phase_history::with_prefix(&s.board, &ctx, || {
            let team = s.team();
            let mut projected = s.clone();
            projected.mechs = phase_history::movement_view(&s.mechs)?;
            let v = view(&projected, team, team);
            let joint = !v.mechs[v.actor()].mid_move() && v.own().len() > 1;
            if pass.fallback {
                let actor = if joint { v.pick_from(&v.own(), move_planner::activation_rule(10)) } else { v.actor() };
                let mut exact = s.clone();
                if joint { exact.set_actor(actor); }
                let legal = exact.legal();
                // Short one-ply comparison, including continuations and boosted runs.
                let movement = *legal.iter().take(8).max_by(|a, b| {
                    let score = |m| bot_sim::bot::score_move_candidate(&v.board, &v.mechs, actor, m);
                    score(a).total_cmp(&score(b))
                }).ok_or("empty fallback menu")?;
                check_path_in(&exact, actor, movement, &legal)?;
                return Ok(Choice { actor, movement, joint, samples: 0, candidates: vec![(actor, movement)], pick: 0, trace: vec![] });
            }
            ponder::check()?;
            let less = breadth(s, search_plan::plan().quick > 0);
            let mut exchange = exchange::Offers::default();
            let mut ranked = refine::Ranked::default();
            let mut candidates = forecast::with_orders(s, || menu(&v, seed, w, joint, &mut exchange, &mut ranked, &mut finished))?;
            if let Some((i, m)) = voice {
                audit::offer(i, &m, audit::VOICE, 0);
                if !candidates.iter().any(|c| c.0 == i && c.1.same_end(&m)) { candidates.push((i, m)); }
            }
            if let Some(enc) = &s.board.encounter {
                for &(i, m) in &enc.offers {
                    let mut exact = s.clone();
                    if joint { exact.set_actor(i); }
                    if (joint && v.own().contains(&i) || i == v.actor()) && exact.legal().contains(&m)
                        && !candidates.iter().any(|c| c.0 == i && c.1.same_end(&m)) { candidates.push((i, m)); }
                }
            }
            let parts = search_plan::plan();
            if parts.stage && !v.mechs[v.actor()].mid_move() {
                team_play::offer(&v, &mut candidates);
            }
            if parts.prone { contact::prone_choices(&v, joint, &mut candidates); }
            let mut ways = vec![];
            let lap = audit::lap();
            if contact::wanted(&v, team) {
                contact::note_wanted(&v, team);
                if pass.until.is_some() && env::var("BOT_MOVE_LOG").is_ok_and(|v| v == "1") { eprintln!("THINK-CONTACT"); }
                let sights = contact::Sights::new(&v, team);
                ponder::check()?;
                // In a large game only the units that the menu looks at.
                let seekers = v.own().into_iter().filter(|&i| less.is_none() || candidates.iter().any(|c| c.0 == i)).collect();
                for i in if joint { seekers } else { vec![v.actor()] } {
                    let mut u = v.clone();
                    if joint { u.set_actor(i); }
                    ponder::check()?;
                    let way = contact::Way::new(&sights, &v, i);
                    ponder::check()?;
                    if let Some(m) = way.best(&u.legal()) {
                        if deep::tracing() { deep::source(i, m, "contact"); }
                        audit::offer(i, m, audit::CONTACT, 0);
                        if way.only_turns(m) { contact::fired(4); }
                        if !candidates.iter().any(|c| c.0 == i && c.1.same_end(m)) { candidates.push((i, *m)); }
                    }
                    ways.push((i, way));
                }
                // `group`: the ways of the Meks that move later too, for the playouts of an approach.
                if parts.group && !joint {
                    for i in v.eligible() { if i != v.actor() { ways.push((i, contact::Way::new(&sights, &v, i))); } }
                }
            }
            audit::add(6, lap);
            // Preserve the ordinary contact offer and its deduplication too.
            let wide_count = exchange.replace(&mut candidates);
            let menus = std::sync::Mutex::new(Menus::default());
            if search_plan::plan().scout > 0 {
                let lap = audit::lap();
                for (i, m) in scout(s, &v, &ctx, w, &menus, joint, seed, &candidates, search_plan::plan().scout as usize).unwrap_or_default() {
                    audit::offer(i, &m, audit::SCOUT, 0);
                    if !candidates.iter().any(|c| c.0 == i && c.1.same_end(&m)) { candidates.push((i, m)); }
                }
                audit::add(5, lap);
            }
            let mut extra = if parts.muse > 0 || parts.reserve > 0 {
                let lap = audit::lap();
                let notes = proposals::add(&v, loser, w, joint, &mut candidates)?;
                audit::add(5, lap);
                Some(notes)
            } else { None };
            let lap = audit::lap();
            // Apply the filters to the complete menu, including voice and scout offers.
            team_play::filter_moves(&v, parts, &mut candidates);
            if let Some(enc) = &s.board.encounter {
                let clear: Vec<_> = candidates.iter().copied().filter(|c| enc.clear_on(&s.board, &v.mechs[c.0], &c.1)).collect();
                if !clear.is_empty() { candidates = clear; }
            }
            if let Some(shape) = parts.hex {
                if !ranked.0.is_empty() && pass.until.is_none() && pass.evidence.is_none()
                    && pass.moves.is_none() && parts.moves.is_some() && parts.deep == 0
                    && !parts.mirror && parts.pair == 0 && !parts.kinds && parts.scan == 0
                {
                    let field = deep::Field { s, v: &v, ctx: &ctx, w, menus: &menus, joint, seed };
                    hex_first::search(&field, &ranked, &mut candidates, shape)?;
                }
            }
            if (parts.kinds || parts.scan > 0) && !ranked.0.is_empty() && pass.until.is_none() {
                let field = deep::Field { s, v: &v, ctx: &ctx, w, menus: &menus, joint, seed };
                offers::replace(&field, &ranked, &mut candidates)?;
            }
            // A timed widening cache keys only on a first move. Pair is a
            // fixed-budget experiment, so never alias two intentions there.
            let grid = if joint && parts.pair >= 2 && pass.evidence.is_none() {
                forecast::with_orders(s, || team_play::grid(&v, seed, &candidates, w.budget / less.as_ref().map_or(1, |b| b.share)))
            } else { None };
            if let Some(g) = &grid { candidates.clone_from(&g.first); }
            // Keep the clock, paired intentions and deep audits separate.
            let sweep = parts.sweep.filter(|_| pass.until.is_none() && pass.evidence.is_none()
                && pass.moves.is_none() && grid.is_none() && parts.deep == 0);
            if let Some([a, _, _]) = sweep {
                let field = deep::Field { s, v: &v, ctx: &ctx, w, menus: &menus, joint, seed };
                offers::sweep(&field, &ranked, &mut candidates, a)?;
            }
            let pins = pass.moves.map(|moves| moves.map(|c| {
                if let Some(i) = candidates.iter().position(|v| *v == c) { return i; }
                candidates.push(c);
                candidates.len() - 1
            }));
            let trial = parts.cut.filter(|_| pass.until.is_none() && pass.evidence.is_none()
                && pins.is_none() && grid.is_none() && sweep.is_none() && parts.deep == 0
                && !parts.refine && !parts.draft && !parts.mirror && parts.swap_hex == 0)
                .and_then(|settings| parts.moves.map(|shape| cut_race::Trial::new(settings, shape, candidates.len())));
            if let Some(t) = trial { t.expand(&v, joint, seed, &mut candidates); }
            let mut approaches: Vec<bool> = candidates.iter().map(|c| parts.group && ways.iter().find(|w| w.0 == c.0).and_then(|w| w.1.gain(&c.1)).is_some_and(|g| g > 0)).collect();
            if approaches.contains(&true) { contact::fired(8); }
            let local = crate::local_search::current();
            let allowance = local.and_then(|v| {
                let crowded = v.pressure() > 0.;
                // A sampled round may visit every deck/underpass layout
                // again for each reply. Bound those draws independently of
                // machine speed. Ordinary uncut games keep the full plan.
                let layered = bot_sim::stability() && s.board.has_bld()
                    && (crowded || s.board.spans().len() >= 2);
                if !crowded && !layered { return None; }
                let (width, draws) = v.work(s.legal().len());
                Some(if layered { (width.min(8), draws.min(12)) } else { (width, draws) })
            });
            if let Some((width, _)) = allowance { candidates.truncate(width); }
            let n = candidates.len();
            let mut trace = vec![];
            let mut pick = 0;
            if n > 1 {
                let plan = search_plan::plan();
                let rolls = if plan.redice { decision_dice::refresh(seed, &v, &ctx) } else { seed };
                let mut rng = Rng::new(rolls ^ 0x6157_5900);
                let mut sizes = plan.moves.map_or(vec![], |x| x.sizes(n));
                let match_wide = plan.swap_hex == 2 && wide_count > n && grid.is_none()
                    && pass.evidence.is_none() && plan.deep == 0 && plan.moves.is_some();
                if match_wide { sizes = exchange::schedule(plan.moves.unwrap(), n, wide_count); }
                let rounds = if sweep.is_some() { 3 } else if let Some(g) = &grid { g.batches.len() as u32 } else if plan.deep > 0 { 1 } else if !sizes.is_empty() { sizes.len() as u32 } else { (usize::BITS - (n - 1).leading_zeros()).max(1) };
                let rounds = trial.map_or(rounds, |t| t.budget as u32);
                let work = allowance.map(|(_, n)| n as u32).unwrap_or(w.budget);
                let budget = (work / less.map_or(1, |b| b.share) / rounds).max(1);
                let mut sum = vec![0.; n];
                let mut last = vec![0.; n];
                let mut alive: Vec<_> = (0..n).collect();
                let mut total = 0;
                let mut batch = 0;
                let mut used = 0;
                let mut seeds = vec![];
                let mut selection = 0;
                // Never mix approximate samples into the timed evidence cache,
                // deep audits, paired intentions or contact tie-breaks.
                let fixed = grid.is_none() && pass.evidence.is_none() && ways.is_empty()
                    && plan.moves.is_some() && plan.deep == 0;
                for round in 0..rounds as usize {
                    // Keep a completed comparison if another round is likely
                    // to run past the window clock. Never rank a partial batch.
                    if allowance.is_some() && total > selection && crate::local_search::finish_round(pass.until) {
                        if keep_completed { ponder::stopped("last local rung"); }
                        break;
                    }
                    batch = if let Some(t) = trial { t.batch(alive.len(), used) }
                    else if sweep.is_some() { [3, 12, 12][round] } else if let Some(g) = &grid { g.batches[round].1 } else if plan.deep > 0 { plan.deep as usize } else if let Some(x) = plan.moves {
                        if match_wide { 1 } else { x.batch(&sizes, round, allowance.map_or(x.budget as usize, |(_, n)| n), used) }
                    } else { (budget as usize / alive.len()).max(1) };
                    ponder::check()?;
                    batch = pass.size(batch, total, round + 1 == rounds as usize);
                    seeds.extend((0..batch).map(|_| rng.next_u64()));
                    // Core p.204: a boosted move is played with every device working. Each way of failing is played too,
                    // once for all moves that it leaves in the same state, and weighed by its chance.
                    let mut jobs: Vec<_> = alive.iter().map(|&i| (i, (candidates[i].1.boost != 0).then_some(0u8))).collect();
                    let mut parts = vec![];
                    for (k, &i) in alive.iter().enumerate() {
                        let (actor, m) = candidates[i];
                        for (failed, chance) in bot_sim::boosters::outcomes(&s.mechs[actor], m.boost) {
                            let same = |j: &(usize, Option<u8>)| j.1 == Some(failed) && candidates[j.0].0 == actor && candidates[j.0].1.boost == m.boost
                                && grid.as_ref().is_none_or(|g| g.friend[j.0] == g.friend[i]);
                            let job = if failed == 0 { k } else {
                                jobs.iter().position(same).unwrap_or_else(|| { jobs.push((i, Some(failed))); jobs.len() - 1 })
                            };
                            parts.push((k, job, chance));
                        }
                    }
                    let until = pass.until.or_else(ponder::deadline);
                    let variety = pass.evidence.as_ref().and_then(|e| e.variety_from);
                    let simulate = |k: usize, j, menus: &std::sync::Mutex<Menus>, default: Told| {
                        let (i, failing) = jobs[k];
                        let (actor, m) = candidates[i];
                        let vary = variety.is_some_and(|from| j >= from);
                        let ends = if vary { 2 } else { plan.ends };
                        let told = grid.as_ref().map_or(default, |g| {
                            let (friend, intention) = g.friend[i];
                            Told::Pair(friend, intention)
                        });
                        leaf(s, &ctx, actor, m, failing, plan.dice(&seeds, j), w, (ends, plan.luck, vary), told, menus, approaches[i].then_some(&ways[..]), until)
                    };
                    let sample = |k, j, menus: &std::sync::Mutex<Menus>| simulate(k, j, menus, Told::No);
                    let played = if fixed && plan.draft && round == 0 && batch == 1 && rounds > 1 {
                        // Run job zero once. Its generic later movers suggest a
                        // route on the first seed only. Follow rechecks legality
                        // on each new board and replans missing or blocked moves.
                        let written = std::sync::Mutex::new(vec![]);
                        let first = simulate(0, 0, &menus, Told::Keep(&written));
                        let script = written.into_inner().unwrap();
                        let mut raw = vec![first];
                        raw.extend(parallel_until(jobs.len() - 1, &s.board, until, |x| {
                            let told = if first.is_ok() { Told::Follow(&script) } else { Told::No };
                            simulate(x + 1, 0, &menus, told)
                        }));
                        if raw.len() != jobs.len() || ponder::expired(until) { return Err("out of time"); }
                        without_failures(raw, batch)?
                    } else if let Some(cache) = pass.evidence.as_deref_mut() {
                        let ids: Vec<_> = jobs.iter().map(|&(i, f)| cache.move_id(candidates[i], f)).collect();
                        cache.batch(&ids, total, batch, &s.board, sample)?
                    } else {
                        let raw = parallel_until(jobs.len() * batch, &s.board, until, |x|
                            sample(x / batch, total + x % batch, &menus));
                        // A cancelled group is neither a smaller ballot nor a
                        // collection of failed simulations to be imputed.
                        if raw.len() != jobs.len() * batch || ponder::expired(until) { return Err("out of time"); }
                        without_failures(raw, batch)?
                    };
                    let mut flat = vec![0.; alive.len() * batch];
                    for (k, job, chance) in parts {
                        for j in 0..batch { flat[k * batch + j] += chance * played[job * batch + j]; }
                    }
                    for (k, &i) in alive.iter().enumerate() {
                        last[i] = 0.;
                        for j in 0..batch {
                            let score = flat[k * batch + j] + local.map_or(0., |v|
                                v.adjustment(s, candidates[i].0, &candidates[i].1));
                            if !score.is_finite() {
                                return Err("invalid score");
                            }
                            trace.push((i, seeds[total + j], score.to_bits()));
                            sum[i] += score;
                            last[i] += score;
                        }
                    }
                    total += batch;
                    used += batch * alive.len();
                    if keep_completed {
                        // Every survivor has now seen the same dice. Do this
                        // before the cut, including the first refinement cut.
                        let scores = if sweep.is_some() || plan.final_check || (w.fresh && plan.moves.is_none()) {
                            &last
                        } else { &sum };
                        finished = Some(candidates[ponder::leader(&alive, scores)]);
                        rung = true;
                    }
                    if let Some(t) = trial {
                        if t.advance(&mut alive, &sum, used) { break; }
                        continue;
                    }
                    if let Some(widths) = sweep {
                        // Keep cumulative sums for the recorder only. No protected
                        // incumbent or sample from an earlier cut gets a vote.
                        alive.sort_by(|&i, &j| last[j].total_cmp(&last[i]).then(i.cmp(&j)));
                        if let Some(&keep) = widths.get(round + 1) { alive.truncate(keep); }
                        continue;
                    }
                    if let Some(g) = &grid {
                        if let Some(&(keep, _)) = g.batches.get(round + 1) {
                            search_plan::drop_worst(&mut alive, &sum, keep);
                        }
                        continue;
                    }
                    // Measurement scores the whole field equally. Keep it
                    // intact for the recorder and any proposal diagnostics.
                    if plan.deep > 0 { break; }
                    if plan.moves.is_some() {
                        if let Some(&keep) = sizes.get(round + 1) {
                            let stop = if fixed && (plan.trim || plan.settle || plan.relay) {
                                plan.cut_moves(&mut alive, &sum, keep, total, |i| candidates[i].0)
                            } else {
                                ponder::Pass::retain(&mut alive, &sum, keep, pins);
                                false
                            };
                            if round == 0 { if let Some(x) = &mut extra { x.cut(&alive); } }
                            if stop { break; }
                            // Keep the first batch for the trace and budget only. All remaining
                            // orders start level on the next seed, including the parent.
                            if round == 0 && plan.refine && fixed && pins.is_none()
                                && !plan.mirror && !plan.hole && !plan.nodrop && !plan.relay
                                && ranked.replace(&mut candidates, &mut alive, &sum)
                            {
                                selection = total;
                                sum.fill(0.);
                                sum.resize(candidates.len(), 0.);
                                last.resize(candidates.len(), 0.);
                                approaches.resize(candidates.len(), false);
                            }
                        }
                        continue;
                    }
                    if alive.len() <= 2 {
                        break;
                    }
                    alive.sort_by(|&x, &y| sum[y].partial_cmp(&sum[x]).unwrap().then(x.cmp(&y)));
                    alive.truncate(alive.len().div_ceil(2));
                    if !alive.contains(&0) {
                        alive.pop();
                        alive.push(0);
                    }
                    if round == 0 { if let Some(x) = &mut extra { x.cut(&alive); } }
                }
                let best = alive
                    .iter()
                    .copied()
                    .fold(0, |b, i| if sum[i] > sum[b] { i } else { b });
                let (scores, k) = if sweep.is_some() || plan.final_check || (w.fresh && plan.moves.is_none()) {
                    (&last, batch)
                } else {
                    (&sum, total - selection)
                };
                if trial.is_some() || sweep.is_some() {
                    pick = alive[0];
                } else if scores[best] / k as f64 > scores[0] / k as f64 + w.margin {
                    pick = best;
                }
                if !ways.is_empty() && candidates.len() > 1 {
                    // Timed contact only breaks near ties among fully sampled finalists.
                    let gains: Vec<_> = candidates.iter().enumerate().map(|(i, c)| {
                        if pass.until.is_some() && !alive.contains(&i) { return None; }
                        ways.iter().find(|w| w.0 == c.0).and_then(|w| w.1.gain(&c.1))
                    }).collect();
                    let from = if sweep.is_some() { trace.len() - alive.len() * batch } else { 0 };
                    pick = contact::settle(pick, &trace[from..], &gains);
                }
                if let Some([_, old]) = pins {
                    if sum[pick] <= sum[old] { pick = old; }
                }
                if let Some(cache) = pass.evidence {
                    cache.clear = cache.stop && ways.is_empty() && ponder::clear_move(&trace, &alive, pick);
                }
                ponder::check()?;
            }
            let (actor, movement) = candidates[pick];
            let mut exact = s.clone();
            if !exact.mechs[exact.actor()].mid_move() { exact.set_actor(actor); }
            check_path(&exact, actor, movement)?;
            if deep::reviewing() {
                deep::review(&deep::Field { s, v: &v, ctx: &ctx, w, menus: &menus, joint, seed }, &candidates, pick);
            }
            if deep::tracing() {
                deep::record(&deep::Field { s, v: &v, ctx: &ctx, w, menus: &menus, joint, seed }, &candidates, pick, &trace);
            }
            if noted.is_some() {
                audit::add(8, lap);
                audit::add(9, all);
                let look = look && (joint || audit::setting("BOT_COUNCIL_AUDIT_JOINT", 0.0) == 0.0);
                deep::note(&deep::Field { s, v: &v, ctx: &ctx, w, menus: &menus, joint, seed }, &candidates, pick, &trace, look, queens, extra.as_ref());
            }
            Ok(Choice {
                actor,
                movement,
                joint,
                samples: trace.len(),
                candidates,
                pick,
                trace,
            })
        });
        if let (Err("out of time"), Some((actor, movement))) = (&answer, finished) {
            if keep_completed {
                let mut exact = s.clone();
                let joint = !exact.mechs[exact.actor()].mid_move() && exact.own().len() > 1;
                if joint { exact.set_actor(actor); }
                check_path(&exact, actor, movement)?;
                ponder::stopped(if rung { "move rung" } else { "move ballot" });
                return Ok(Choice { actor, movement, joint, samples: 0, candidates: vec![(actor,movement)], pick: 0, trace: vec![] });
            }
        }
        answer
    }
}

pub mod pretender_turn {
    use super::{pretender, council_move, MoveCandidate, PublicState};
    use bot_sim::{
        alternating_turns, bot, combat::WeaponDeclaration as Shot, equipment_rules::{self, BinPolicy}, phase_history,
    };
    use move_planner::Activation;

    type Checked<T> = Result<T, &'static str>;

    fn movement<T>(
        raw: &PublicState,
        loser: u8,
        decide: impl FnOnce(&PublicState, &PublicState) -> Checked<T>,
    ) -> Checked<T> {
        let mut auth = council_move::input(raw, loser)?;
        let team = auth.team();
        let prefix = council_move::context(&auth, loser)?;
        let mut projected = auth.clone();
        projected.mechs = phase_history::movement_view(&auth.mechs)?;
        phase_history::with_prefix(&raw.board, &prefix, || {
            if !projected.mechs[projected.actor()].mid_move() {
                projected.activate_own(Activation::Princess);
                auth.set_actor(projected.actor());
            }
            if projected.team() != team || projected.actor() != auth.actor() {
                return Err("Pretender's chosen unit changed between two steps");
            }
            decide(&auth, &projected)
        })
    }

    pub fn try_activate(raw: &PublicState, loser: u8) -> Checked<usize> {
        movement(raw, loser, |auth, _| Ok(auth.actor()))
    }

    pub fn try_move(raw: &PublicState, loser: u8, _seed: u64) -> Checked<(usize, MoveCandidate)> {
        movement(raw, loser, |auth, projected| {
            let legal = projected.legal();
            if legal.is_empty() {
                return Err("empty Pretender move menu");
            }
            let actor = projected.actor();
            let selected = pretender::choose_from(projected, &legal);
            if auth.mechs == projected.mechs {
                council_move::check_path_in(auth, actor, selected, &legal)?;
            } else {
                council_move::check_path(auth, actor, selected)?;
            }
            Ok((actor, selected))
        })
    }

    // The caller binds phase, ids and roster, then restores only the observer's own bin choices.
    pub fn proposal(
        authenticated: &PublicState,
        p: &phase_history::Prefix,
        side: u8,
    ) -> Checked<(Vec<Shot>, Shot)> {
        if side > 1 || p.observer() != side || !authenticated.order.is_empty() {
            return Err("wrong Pretender firing observer or phase");
        }
        let loser = p.initiative_loser().filter(|&l| l < 2).ok_or("missing firing initiative")?;
        let mut s = authenticated.clone();
        s.focus[(1 - side) as usize] = None;
        let focus = s.focus[side as usize].ok_or("missing own focus")?;
        if !s.mechs.get(focus).is_some_and(|m| m.alive && m.team != side) {
            return Err("stale own focus");
        }
        phase_history::check_cd_state(&s.board, &s.mechs)?;
        s.mechs = phase_history::fire_view(&s.mechs)?;
        phase_history::with_prefix(&s.board, p, || {
            let turns = alternating_turns::fire_turns_as(p.dealt(), &s.mechs, loser);
            let used = p.turns_used();
            let count: usize = used.iter().sum();
            let prior = turns.get(..count).ok_or("stale firing count")?;
            if prior.iter().filter(|&&team| team == 0).count() != used[0]
                || turns.get(count) != Some(&side)
            {
                return Err("wrong Pretender firing slot");
            }
            let pool = alternating_turns::in_seat(alternating_turns::fire_pool(&s.mechs, side, p.declared()));
            if pool.is_empty() {
                return Err("empty Pretender firing pool");
            }
            phase_history::check_planning(&s.board, &s.mechs, p)?;
            let (mechs, _) = alternating_turns::view(&s.board, &s.mechs, p.declared(), side);
            let mut projected = PublicState {
                board: s.board.clone(),
                mechs,
                order: Vec::new(),
                focus: s.focus,
            };
            if !projected.mechs[focus].alive {
                projected.focus[side as usize] = None;
            }
            let plan = pretender::fire(&projected, side);
            for d in &plan {
                if s.mechs[d.attacker_idx].charge.is_some() && *d != Shot::hold(d.attacker_idx) {
                    return Err("displacement actor proposed a shot or posture");
                }
            }
            let plan: Vec<_> = plan.into_iter()
                .filter(|d| s.mechs[d.attacker_idx].charge.is_none())
                .collect();
            let actor = alternating_turns::pick_next(&s.board, &s.mechs, &plan, &pool);
            if !pool.contains(&actor) {
                return Err("ineligible Pretender firing actor");
            }
            let mut selected = *plan.iter().find(|d| d.attacker_idx == actor)
                .ok_or("missing Pretender firing actor")?;
            bot::free_arms_for_physical(&s.board, &s.mechs, &mut selected);
            selected = phase_history::fit_ammo(&s.board, &s.mechs, selected);
            let named = selected.bin;
            equipment_rules::declare_bins(&s.mechs, &mut selected, BinPolicy::Princess);
            bot_sim::fire6::keep_munitions(&s.mechs[actor], &mut selected, &named);
            phase_history::check_proposal(&s.mechs, &selected)?;
            Ok((plan, selected))
        })
    }
}
static THREADS_USED:std::sync::atomic::AtomicUsize=std::sync::atomic::AtomicUsize::new(0);
/// The most threads BOT_THREADS may ask for.
const MAX_THREADS:usize=8;
static SAMPLE_COUNTS:[std::sync::atomic::AtomicUsize;MAX_THREADS]=[const{std::sync::atomic::AtomicUsize::new(0)};MAX_THREADS];

mod queen_turn {
    use super::*;
    use bot_sim::{alternating_turns, phase_history, combat::WeaponDeclaration as Shot};
    type Checked<T> = std::result::Result<T, &'static str>;

    pub fn searches(role:u8)->bool{role==12 && queen_plan::plan().moves}

    fn activated(raw:&PublicState,loser:u8,role:u8)->Checked<(PublicState,PublicState)> {
        if !matches!(role,10|12){return Err("unknown bot");}
        if role==12 {queen::set_test_bundle();let first=queen_plan::plan().first;if first!=queen::FirstMover::LeastMobile {queen::set_first_mover(first);}}
        let mut auth=council_move::input(raw,loser)?;
        let mut view=auth.clone();
        view.mechs=phase_history::movement_view(&auth.mechs)?;
        let ctx=council_move::context(&auth,loser)?;
        if !auth.mechs[auth.actor()].mid_move(){
            phase_history::with_prefix(&auth.board,&ctx,||match if role==12 {queen::first_mover(&view)} else {None} {
                Some(i)=>view.set_actor(i),
                None=>view.activate_own(move_planner::activation_rule(role)),
            });
            auth.set_actor(view.actor());
        }
        if auth.actor()!=view.actor() || auth.team()!=view.team(){return Err("the chosen unit does not match the turn");}
        Ok((auth,view))
    }

    pub fn try_activate(raw:&PublicState,loser:u8,role:u8,seed:u64)->Checked<usize>{
        if searches(role) {return Ok(try_move(raw,loser,seed,role)?.0);}
        let (auth,_)=activated(raw,loser,role)?;
        Ok(auth.actor())
    }

    /// Queen's search is Council's with the plan of `queen_plan`.
    pub fn try_move(s:&PublicState,loser:u8,seed:u64,role:u8)->Checked<(usize,MoveCandidate)>{
        if searches(role) {let _on=queen_plan::plan().enter();return council_turn::move_for(s,loser,seed,queen_plan::budget());}
        let (auth,policy)=activated(s,loser,role)?;
        let actor=auth.actor();
        let mv=if role==10 {
            let (i,m)=council_move::try_weighted_vote(s,loser,seed)?;
            if actor!=i{return Err("the chosen unit changed between two steps");}
            m
        }else{
            let prefix=council_move::context(&auth,loser)?;
            if policy.legal().is_empty(){return Err("no legal move");}
            phase_history::with_prefix(&auth.board,&prefix,||queen::choose(&policy,1,seed))
        };
        council_move::check_path(&auth,actor,mv)?;
        Ok((actor,mv))
    }

    pub fn pending_rows(s:&PublicState,mut proposed:Vec<Shot>)->Checked<Vec<Shot>>{
        for (i,d) in proposed.iter().enumerate(){
            let a=s.mechs.get(d.attacker_idx).ok_or("unknown firing actor")?;
            if proposed[..i].iter().any(|p|p.attacker_idx==d.attacker_idx){return Err("duplicate proposal");}
            if a.charge.is_some() && (*d!=Shot::hold(d.attacker_idx) || alternating_turns::fire_turn_taker(a)){
                return Err("displacement actor proposed a shot or posture");
            }
        }
        proposed.retain(|d|s.mechs[d.attacker_idx].charge.is_none());
        for d in &mut proposed {
            *d=bot_sim::area6::bot_proposal(&s.board,&s.mechs,*d);
            *d=phase_history::settled(&s.board,&s.mechs,*d);
        }
        Ok(proposed)
    }

    // p is the owning side's projection with its own orders restored. Use once per activation; the caller commits the
    // result.
    pub fn proposal(authenticated:&PublicState,p:&phase_history::Prefix,side:u8,role:u8,seed:u64)->Checked<(Vec<Shot>,Shot)>{
        if side>1 || side!=p.observer() || !authenticated.order.is_empty(){
            return Err("wrong firing observer or phase")
        }
        let q=if role==12 {queen_plan::plan()} else {queen_plan::OFF};
        let _on=(q!=queen_plan::OFF).then(||q.enter());
        if q.shots {return council_turn::fire_for(authenticated,p,side,seed,queen_plan::budget());}
        let loser=p.initiative_loser().filter(|&l|l<2).ok_or("missing firing initiative")?;
        let mut s=authenticated.clone();
        s.focus[(1-side) as usize]=None;
        let f=s.focus[side as usize].ok_or("missing own focus")?;
        if !s.mechs.get(f).is_some_and(|m|m.alive && m.team!=side){return Err("stale own focus");}
        phase_history::check_cd_state(&s.board,&s.mechs)?;
        s.mechs=phase_history::fire_view(&s.mechs)?;
        phase_history::with_prefix(&s.board,p,|| {
            let turns=alternating_turns::fire_turns_as(p.dealt(),&s.mechs,loser);
            let count:usize=p.turns_used().iter().sum();
            if turns.get(count)!=Some(&side){return Err("wrong firing slot");}
            let pool=alternating_turns::in_seat(alternating_turns::fire_pool(&s.mechs,side,p.declared()));
            if pool.is_empty(){return Err("empty firing pool");}
            phase_history::check_planning(&s.board,&s.mechs,p)?;
            let (view,_)=alternating_turns::view(&s.board,&s.mechs,p.declared(),side);
            let mut focus=s.focus;
            if !view[f].alive {focus[side as usize]=None;}
            let projected=PublicState{board:s.board.clone(),mechs:view,order:vec![],focus};
            let plan=pending_rows(&s,queen::fire(&projected,side))?;
            if plan.iter().any(|d|s.mechs[d.attacker_idx].team!=side){return Err("foreign proposal");}
            let i=alternating_turns::pick_next(&s.board,&s.mechs,&plan,&pool);
            if !pool.contains(&i){return Err("ineligible firing actor");}
            let mut shot=*plan.iter().find(|d|d.attacker_idx==i).ok_or("missing selected actor")?;
            bot_sim::bot::free_arms_for_physical(&s.board,&s.mechs,&mut shot);
            shot=phase_history::fit_ammo(&s.board,&s.mechs,shot);
            phase_history::check_proposal(&s.mechs, &shot)?;
            Ok((plan,shot))
        })
    }
}

pub mod council_turn {
    use super::*;
    use bot_sim::{combat::WeaponDeclaration as Shot, phase_history};

    type Checked<T> = std::result::Result<T, &'static str>;

    pub fn try_move(raw: &PublicState, loser: u8, seed: u64) -> Checked<(usize, MoveCandidate)> {
        move_for(raw, loser, seed, None)
    }

    pub(super) fn move_for(raw: &PublicState, loser: u8, seed: u64, budget: Option<std::time::Duration>) -> Checked<(usize, MoveCandidate)> {
        let _plan = search_plan::hold();
        if budget.is_some() && (search_plan::plan().muse > 0 || search_plan::plan().reserve > 0) {
            return Err("extra proposers require fixed search (no timed fallback)");
        }
        let choice = if local_search::current().is_some() && bot_sim::stability() {
            ponder::run(None, |mut pass| {
                pass.until = ponder::deadline();
                council_move::one_pass(raw, loser, seed, pass)
            })?
        } else if local_search::current().is_some() {
            // One pass with a shared deadline, including the generic replies.
            // A cancelled pass never returns a partial simulation as a score.
            let until = Some(std::time::Instant::now() + std::time::Duration::from_millis(3600));
            let _clock = ponder::Deadline::set(until);
            council_move::one_pass(raw, loser, seed, ponder::Pass { until, ..Default::default() })?
        } else { ponder::run(budget, |pass| council_move::one_pass(raw, loser, seed, pass))? };
        let n = choice.candidates.len();
        if choice.candidates.get(choice.pick) != Some(&(choice.actor, choice.movement))
            || choice.trace.len() != choice.samples
            || (n == 1 && choice.samples != 0)
            || (n > 1 && (0..n).any(|j| !choice.trace.iter().any(|&(i, _, _)| i == j)))
            || choice.trace.iter().any(|&(i, _, bits)| i >= n || !f64::from_bits(bits).is_finite())
        {
            return Err("Council gave an invalid move");
        }
        Ok((choice.actor, choice.movement))
    }

    pub fn proposal(raw: &PublicState, p: &phase_history::Prefix, side: u8, seed: u64)
        -> Checked<(Vec<Shot>, Shot)>
    {
        fire_for(raw, p, side, seed, None)
    }

    pub(super) fn fire_for(raw: &PublicState, p: &phase_history::Prefix, side: u8, seed: u64, budget: Option<std::time::Duration>)
        -> Checked<(Vec<Shot>, Shot)>
    {
        if side > 1 || side != p.observer() || !raw.order.is_empty() {
            return Err("wrong firing observer or phase");
        }
        let loser = p.initiative_loser().filter(|&v| v < 2).ok_or("missing firing initiative")?;
        let mut state = raw.clone();
        state.focus[(1 - side) as usize] = None;
        let focus = state.focus[side as usize].ok_or("missing own focus")?;
        if !state.mechs.get(focus).is_some_and(|m| m.alive && m.team == 1 - side) {
            return Err("stale own focus");
        }
        phase_history::check_cd_state(&state.board, &state.mechs)?;
        let _plan = search_plan::hold();
        let decision = ponder::run(budget, |pass| council_fire::one_pass(&state, loser, p.clone(), seed, true, pass))?;
        let scores = decision.scores.as_ref().ok_or("Council gave no firing scores")?;
        let n = scores.candidates.len();
        if &decision.prefix != p || decision.team != side
            || decision.actor != decision.proposal.attacker_idx
            || !decision.pool.contains(&decision.actor)
            || scores.candidates.get(scores.pick) != Some(&decision.plan)
            || (n == 1 && !(scores.seeds.is_empty() && scores.flat.is_empty() && scores.means.is_empty()))
            || (n > 1 && ((search_plan::plan().shots.is_none() && (scores.seeds.len() != 8 || scores.flat.len() != 8 * n))
                || scores.means.len() != n
                || scores.flat.iter().chain(&scores.means).any(|v| !v.is_finite())))
        {
            return Err("Council gave an invalid firing decision");
        }
        phase_history::with_prefix(&state.board, p, || {
            phase_history::check_proposal(&state.mechs, &decision.proposal)?;
            phase_history::check_volley(&state.mechs[decision.actor], &decision.proposal, &[])
        })?;
        Ok((decision.plan, decision.proposal))
    }
}

mod company;
mod local_search;

// The only entry into the bots. The caller authenticates, restores and rechecks both snapshots.
pub mod bot_turn {
    use super::{queen_turn, council_turn, pretender_turn, MoveCandidate, PublicState};
    use bot_sim::{steps6::{self, Question, Step}, tag6::{self, TagShot}};
    use bot_sim::{alternating_turns, combat::{PhysicalDeclaration, WeaponDeclaration as Shot},
                      equipment_rules::BinPolicy, phase_history};
    type Checked<T> = Result<T, &'static str>;

    pub fn bin_policy(role:u8)->Checked<BinPolicy> {
        match role {
            1 => Ok(BinPolicy::Princess),
            10 | 12 | 17 => Ok(BinPolicy::Drain),
            _ => Err("unknown bot"),
        }
    }

    // Council names an actor and its path together. The state and seed of ACT stay bound until MOVE.
    pub fn try_activate(raw:&PublicState,loser:u8,role:u8,seed:u64)->Checked<usize> {
        if matches!(role, 12 | 17) && super::company::applies(raw) {
            return super::company::choose(raw, loser).map(|v| v.0);
        }
        match role {
            1 => pretender_turn::try_activate(raw,loser),
            10 | 12 => queen_turn::try_activate(raw,loser,role,seed),
            17 => Ok(council_turn::try_move(raw,loser,seed)?.0),
            _ => Err("unknown bot"),
        }
    }

    pub fn try_move(raw:&PublicState,loser:u8,seed:u64,role:u8)
        ->Checked<(usize,MoveCandidate)> {
        if matches!(role, 12 | 17) && super::company::applies(raw) {
            return super::company::choose(raw, loser);
        }
        match role {
            1 => pretender_turn::try_move(raw,loser,seed),
            10 | 12 => queen_turn::try_move(raw,loser,seed,role),
            17 => council_turn::try_move(raw,loser,seed),
            _ => Err("unknown bot"),
        }
    }

    /// Whether another unit should take this turn instead of a Mek (`council_move::waits`). Only the bots that search ask it.
    pub fn waits(arms:[PublicState;3],loser:u8,seed:u64,role:u8)->Checked<bool> {
        if !searches(role) {return Ok(false);}
        let _on=(role==12).then(||super::queen_plan::plan().enter());
        let _plan=super::search_plan::hold();
        super::council_move::waits(arms,loser,seed)
    }

    /// Whether a Mek of ours that another plays should take this turn (`council_move::goes_first`).
    pub fn goes_first(s:&PublicState,ally:usize,loser:u8,seed:u64,role:u8)->Checked<bool> {
        if !searches(role) {return Ok(false);}
        let _on=(role==12).then(||super::queen_plan::plan().enter());
        let _plan=super::search_plan::hold();
        super::council_move::goes_first(s,ally,loser,seed)
    }

    /// The bot chooses unit and move together by search.
    pub fn searches(role:u8)->bool {role==17 || queen_turn::searches(role)}

    pub fn pending_rows(s:&PublicState,plan:Vec<Shot>,role:u8)->Checked<Vec<Shot>> {
        bin_policy(role)?;
        queen_turn::pending_rows(s,plan)
    }

    pub fn proposal(s:&PublicState,p:&phase_history::Prefix,side:u8,role:u8,seed:u64)
        ->Checked<(Vec<Shot>,Shot)> {
        let (plan,shot)=match role {
            1 => pretender_turn::proposal(s,p,side)?,
            10 | 12 => queen_turn::proposal(s,p,side,role,seed)?,
            17 => council_turn::proposal(s,p,side,seed)?,
            _ => return Err("unknown bot"),
        };
        if plan.iter().any(|d| !s.mechs.get(d.attacker_idx).is_some_and(|m|
            m.team==side && m.charge.is_none())) ||
            !plan.iter().any(|d| d.attacker_idx==shot.attacker_idx) {
            return Err("wrong firing plan");
        }
        Ok((pending_rows(s,plan,role)?,shot))
    }

    /// The switches of `side`'s units at `step` (stealth, Blue Shield, a raised shield, pods and radical sinks and the rest), in
    /// the order of their turns: what the live game has to be told. Every bot answers by the shared calculator.
    pub fn switches(s:&PublicState,step:Step,loser:u8,side:u8,role:u8)->Checked<Vec<(usize,Question,u8)>> {
        bin_policy(role)?;
        if loser>1 || side>1 {return Err("invalid initiative");}
        Ok(steps6::answers(step,&s.board,&s.mechs,loser,side,&mut steps6::Shared))
    }

    /// The next TAG turn of the side whose units `pool` may act, after the turns `made`: a shot or a pass. `None`: no unit of
    /// the pool can fire a TAG.
    pub fn tag(s:&PublicState,made:&[TagShot],pool:&[usize],role:u8)->Checked<Option<TagShot>> {
        bin_policy(role)?;
        if pool.iter().chain(made.iter().map(|d|&d.unit)).any(|&i|i>=s.mechs.len()) {return Err("unknown TAG unit");}
        Ok(tag6::next_turn(&s.board,&s.mechs,made,pool))
    }

    pub fn physical(s:&PublicState,p:&phase_history::PhysicalPrefix,role:u8)
        ->Checked<(PhysicalDeclaration,bool)> {
        bin_policy(role)?;
        if !s.order.is_empty() {return Err("movement not closed");}
        phase_history::with_physical_prefix(p,|| {
            phase_history::check_cd_state(&s.board,&s.mechs)?;
            let view=phase_history::attack_view(&s.mechs)?;
            let pool=alternating_turns::in_seat(p.pool(&s.board,&view));
            if pool.is_empty(){return Err("empty physical pool");}
            let choices=pool.into_iter().map(|i|
                phase_history::choose_physical_after(&s.board,&view,p,i)
            ).collect::<Checked<Vec<_>>>()?;
            let d=choices[alternating_turns::pick_physical(&choices)];
            Ok((d,phase_history::selected_twist(&s.mechs,&d)))
        })
    }
}

mod bridge {
// Bridge to MegaMek: one request on stdin (UTF-8, tab-separated), one reply line on stdout.
// BOT2 kind policy round actor_id width height, with kind MOVE, ACT, FIRE, PHYS, FOCUS or SCORE
// HEX x y level woods water rough road ice [building bldg_elev [fire smoke]]: every hex, zero-based
// UNIT id enemy name x y facing gun pil heat prone shutdown unconscious hits done mode hexes paid armor(11)
// internal(8) walk run jump crits(8) bins bv breached oarmor
// GONE: a destroyed unit, fields as UNIT
// SLOTS side...: later movement turns, 0 = the actor's side
// POOL id...: units that may take this turn
// WEAPON eq loc slot [id]: ready weapons with MegaMek's equipment number and first critical slot
// DECL id twist target ws target2 ws2 single aim spotter: the phase's declarations so far
// ROUNDS id loc:slot:cluster,...: what the bins of LB-X autocannons hold, 1 cluster rounds, 0 slugs
// LOAD id loc:slot:cluster,...: the load of each declared LB-X autocannon, 1 cluster, 0 slug
// WAIT id zone offset: the unit walks on this round and is not on the board yet; its UNIT row has no place. MegaMek's zone
//   (1 NW, clockwise to 8 W, 9 any edge) and how far in it lies
// BOOST id masc supercharger: each "-" or works:level:target:state. Level: turns in a row as MegaMek counts them; target:
//   the Avoid Number of the next roll; state: 0 not used this turn, 1 used, 2 failed with its damage still to come, 3 failed
// RUNONLY id: a booster of the unit failed as it declared a run; it has not moved and must run
// PHYSICAL id twist spent larm rarm [spotting [flipped]]
// WINDOW id mode hexes paid backward entered: the actor continues its move after a fall
// Games with more than two sides or players. Every enemy is of side 1, and orders of one enemy against another are left out:
// SEAT id...: the units the bot may choose in this decision
// ALLY id...: units of its side that another player moves
// TURNS side...: all turns of this firing or physical phase in order, 0 = the bot's side
// CHARGE id target dfa mp: a charge (0) or DFA (1) declared this turn
// ACHIT id loc slot: a one-slot autocannon after its first critical hit
// PENDING id doomed hit(8): damage MegaMek applies at the end of the phase
// QUIET n: completed quiet rounds known to the game host (ACT/MOVE only). Absent means no history.
// FOCUS own enemy: each side's focus target at the start of the round, or -1
// SEED n: planning seed
// END
// Replies: MOVE id x y facing mp mode[:boosters] route|route... (boosters: 1 MASC, 2 supercharger, 3 both), ACT id, FIRE id twist target eqs [target2 eqs2] [SINGLE ...]
// [AIM ...] [BIN ...] [SPOT ...], PHYS id target kind twist, PASS id, FOCUS own enemy, SCORE log_odds, UNSUPPORTED reason.
use super::*;
use bot_sim::{
    combat::{PhysicalDeclaration, PhysicalKind, WeaponDeclaration},
    hex::rotate_facing,
    mech::{CritSlot, LOC_LA, LOC_RA},
};
use std::collections::{HashMap, HashSet};

type R<T> = Result<T, String>;
fn number<T: FromStr>(s: &str) -> R<T> {
    s.parse().map_err(|_| format!("invalid number {s}"))
}
fn flag(s: &str) -> R<bool> {
    match s {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err("boolean required".into()),
    }
}
fn csv<T: FromStr, const N: usize>(s: &str) -> R<[T; N]> {
    s.split(',')
        .map(number)
        .collect::<R<Vec<_>>>()?
        .try_into()
        .map_err(|_| format!("expected {N} values"))
}

// MegaMek's Entity.getShortNameRaw(): chassis [+ " (clanname)"] [+ " " + model]
fn java_name(text: &str) -> Option<String> {
    let (mut chassis, mut clan, mut model) = (None, None, None);
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let v = v.trim().to_string();
        match k.trim().to_ascii_lowercase().as_str() {
            "chassis" if chassis.is_none() => chassis = Some(v),
            "clanname" if clan.is_none() => clan = Some(v),
            "model" if model.is_none() => model = Some(v),
            _ => {}
        }
    }
    let mut name = chassis?;
    if let Some(c) = clan.filter(|c| !c.is_empty()) {
        name += &format!(" ({c})");
    }
    if let Some(m) = model.filter(|m| !m.is_empty()) {
        name += &format!(" {m}");
    }
    Some(name)
}
fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, u64, u64)>) -> R<()> {
    for e in fs::read_dir(dir).map_err(|_| "cannot open the folder of unit files")? {
        let e = e.map_err(|_| "cannot list the unit files")?;
        let ty = e.file_type().map_err(|_| "cannot read the type of a unit file")?;
        let p = e.path();
        if ty.is_symlink() {
            continue;
        }
        if ty.is_dir() {
            walk(root, &p, out)?
        } else if p.extension().and_then(|v| v.to_str()).is_some_and(|v| v.eq_ignore_ascii_case("mtf")) {
            let md = e.metadata().map_err(|_| "cannot read the date of a unit file")?;
            let t = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            let rel = p.strip_prefix(root).map_err(|_| "unit file outside its folder")?.to_string_lossy().replace('\\', "/");
            out.push((rel, md.len(), t));
        }
    }
    Ok(())
}
/// The names in the unit files at `unread`. The first read of a file is slow (disk, virus scanner): 4,305 files took
/// 18 seconds one by one, so several threads share them.
fn read_names(root: &Path, files: &[(String, u64, u64)], unread: &[usize]) -> R<Vec<(usize, String)>> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let read = || -> R<Vec<(usize, String)>> {
        let mut out = vec![];
        while let Some(&i) = unread.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            let bytes = fs::read(root.join(&files[i].0)).map_err(|_| "cannot read a unit file")?;
            out.push((i, java_name(&String::from_utf8_lossy(&bytes)).unwrap_or_default()));
        }
        Ok(out)
    };
    std::thread::scope(|s| {
        let threads: Vec<_> = (0..unread.len().min(8)).map(|_| s.spawn(read)).collect();
        let mut out = vec![];
        for t in threads {
            out.extend(t.join().map_err(|_| "cannot read a unit file")??);
        }
        Ok(out)
    })
}
/// name -> relative paths. Cached next to the executable by (path, size, mtime); never written into the data folder.
fn index(root: &Path) -> R<HashMap<String, Vec<String>>> {
    let mut files = vec![];
    walk(root, root, &mut files)?;
    files.sort();
    // One cache per data root (FNV-1a of the path).
    let tag = root.display().to_string().bytes().fold(0xcbf29ce484222325u64, |h, c| (h ^ u64::from(c)).wrapping_mul(0x100000001b3));
    let cache = env::current_exe().ok().map(|p| p.with_file_name(format!("mtf-index-{tag:016x}.tsv")));
    let key = format!("ROOT\t{}", root.display());
    let mut old: HashMap<String, (u64, u64, String)> = HashMap::new();
    if let Some(text) = cache.as_ref().and_then(|c| fs::read_to_string(c).ok()) {
        let mut lines = text.lines();
        if lines.next() == Some(key.as_str()) {
            for l in lines {
                let t: Vec<_> = l.split('\t').collect();
                if let [rel, len, time, name] = t[..] {
                    if let (Ok(len), Ok(time)) = (len.parse(), time.parse()) {
                        old.insert(rel.to_string(), (len, time, name.to_string()));
                    }
                }
            }
        }
    }
    let mut names: Vec<Option<String>> = files
        .iter()
        .map(|(rel, len, time)| old.get(rel).filter(|(l, t, _)| l == len && t == time).map(|(_, _, n)| n.clone()))
        .collect();
    let unread: Vec<usize> = (0..files.len()).filter(|&i| names[i].is_none()).collect();
    let changed = old.len() != files.len() || !unread.is_empty();
    for (i, name) in read_names(root, &files, &unread)? {
        names[i] = Some(name);
    }
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    let mut rows = String::new();
    for ((rel, len, time), name) in files.into_iter().zip(names) {
        let name = name.unwrap_or_default();
        rows += &format!("{rel}\t{len}\t{time}\t{name}\n");
        if !name.is_empty() {
            out.entry(name).or_default().push(rel);
        }
    }
    if changed {
        if let Some(c) = cache {
            let tmp = c.with_extension(format!("tmp{}", std::process::id()));
            if fs::write(&tmp, format!("{key}\n{rows}")).is_ok() {
                let _ = fs::rename(&tmp, &c);
            }
        }
    }
    Ok(out)
}

/// The index, made once: the program keeps the list of unit files while it runs. A second caller waits for the first.
fn unit_files(root: &Path) -> R<&'static HashMap<String, Vec<String>>> {
    static FILES: std::sync::OnceLock<R<HashMap<String, Vec<String>>>> = std::sync::OnceLock::new();
    FILES.get_or_init(|| index(root)).as_ref().map_err(String::clone)
}

/// Import a spent slot. No damage, explosions or pilot checks.
fn spent_slot(b: &Board, m: &mut Mech, loc: usize, slot: usize) {
    if m.crit_hit[loc][slot] {
        return;
    }
    match m.crits[loc][slot] {
        // A one-slot autocannon takes two hits to the same slot (Core p.183). MegaMek marks the slot at the second.
        CritSlot::Weapon(i) if m.weapons[i as usize].wtype.is_autocannon() && m.weapons[i as usize].wtype.spec().crit_slots == 1 => {
            m.crit_hit[loc][slot] = true;
            m.weapons[i as usize].destroyed = true;
        }
        // Structure and armour slots (Endo Steel, Ferro-Fibrous, CASE) have no simulated effect.
        CritSlot::Empty | CritSlot::Cockpit => m.crit_hit[loc][slot] = true,
        CritSlot::Ammo(i) => {
            m.crit_hit[loc][slot] = true;
            m.ammo[i as usize].shots = 0;
            m.ammo[i as usize].destroyed = true;
        }
        CritSlot::Weapon(i) if m.weapons[i as usize].wtype == bot_sim::mech::WeaponType::Hvac10 => {
            m.crit_hit[loc][slot] = true;
            let gun = &mut m.weapons[i as usize];
            gun.destroyed |= gun.ac_damaged;
            gun.ac_damaged = true;
        }
        CritSlot::Weapon(i) if m.weapons[i as usize].wtype.spec().explosive => {
            m.crit_hit[loc][slot] = true;
            m.weapons[i as usize].destroyed = true;
        }
        _ => bot_sim::combat::live_spent_crit(b, m, loc, slot),
    }
}

// The worker's unit directory is fixed for its lifetime, like unit_files.
// Cache the source and admission checks, never a damaged or seat-specific Mek.
#[derive(Default)]
struct DesignFile {
    text: String,
    items: std::sync::OnceLock<Vec<Item>>,
    missing: std::sync::OnceLock<Vec<String>>,
}
fn design_file(path: &Path) -> R<std::sync::Arc<DesignFile>> {
    use std::sync::{Arc, Mutex, OnceLock};
    static DESIGNS: OnceLock<Mutex<HashMap<PathBuf, Arc<DesignFile>>>> = OnceLock::new();
    let mut files = DESIGNS.get_or_init(Default::default).lock().unwrap();
    if let Some(file) = files.get(path) { return Ok(file.clone()); }
    let text = fs::read_to_string(path).map_err(|e| format!("failed to read {path:?}: {e}"))?;
    let file = Arc::new(DesignFile { text, ..Default::default() });
    files.insert(path.into(), file.clone());
    Ok(file)
}
impl DesignFile {
    fn needs_wire6(&self) -> bool {
        wire6_items(self.items.get_or_init(|| bot_sim::unit_file::new_items(&self.text)))
    }
    fn missing(&self, m: &Mech) -> &[String] {
        use bot_sim::unit_file::{active_admission, unrecorded};
        self.missing.get_or_init(|| unrecorded(&self.text, m, active_admission()))
    }
    fn admission(&self, m: &Mech) -> R<()> {
        let missing = self.missing(m);
        if !missing.is_empty() { return Err(missing.join(", ")); }
        Ok(())
    }
}

// The lab's league and game graph use the same missing-slot check without the live wire gate.
fn unmodelled(path: &Path, m: &Mech) -> Vec<String> {
    design_file(path).map(|file| file.missing(m).to_vec()).unwrap_or_else(|_| vec!["(unreadable MTF)".into()])
}

/// DESIGN file [name:damage:short:medium:long:slots ...]: a unit file, its line breaks as `^`, and its guns. The answer is the file that
/// stands for it in a GUEST row (`unit_file::stand_in`), or DESIGN alone if there is none.
fn design_request(raw: &str) -> R<String> {
    let mut fields = raw.trim_end_matches('\n').split('\t').skip(1);
    let text = fields.next().ok_or("DESIGN fields")?.replace('^', "\n");
    let guns = fields.map(|field| {
        let v: Vec<_> = field.rsplitn(6, ':').collect();
        let [slots, long, medium, short, damage, name] = v[..] else { return Err("DESIGN gun".into()) };
        Ok(bot_sim::unit_file::stand_in::Gun { name: name.into(), damage: number(damage)?,
            ranges: [number(short)?, number(medium)?, number(long)?], slots: number(slots)? })
    }).collect::<R<Vec<_>>>()?;
    Ok(match bot_sim::unit_file::stand_in::design(&text, &guns) {
        Ok(new) => format!("DESIGN\t{}", new.trim_end().replace('\n', "^")),
        Err(why) => { eprintln!("no stand-in: {why}"); "DESIGN".into() }
    })
}

struct Row {
    needs_wire6: bool,
    mp: [u8; 3],
    id: i32,
    m: Mech,
    /// The unit without the damage MegaMek applies at the end of the phase (PENDING).
    view: Option<Mech>,
}
type Pending = (u8, [u16; 8]);
fn unit(t: &[&str], idx: &HashMap<String, Vec<String>>, root: &Path, guest: Option<&String>, bins: &[&str], fresh: Option<&mut Vec<Mech>>, b: &Board, pending: Option<Pending>) -> R<Row> {
    if t.len() != 28 {
        return Err(format!("UNIT fields {} expected 28", t.len()));
    }
    let id: i32 = number(t[1])?;
    let index = u8::try_from(id).map_err(|_|"unrepresentable entity ID")?;
    let team: u8 = number(t[2])?;
    if id < 0 || team > 1 {
        return Err("invalid unit id or side".into());
    }
    let oarmor: u32 = number(t[27])?;
    let none = vec![];
    let paths = if guest.is_some() { &none } else { idx.get(t[3]).ok_or_else(|| format!("no unit file for {}", t[3]))? };
    // With duplicate names, take the first file whose armour matches MegaMek's original armour. The parser refuses a
    // design with equipment it does not model and names the item.
    let mut m = None;
    let mut refused: Vec<String> = vec![];
    let own = guest.map(|text| Ok(std::sync::Arc::new(DesignFile { text: text.clone(), ..Default::default() })));
    for file in own.into_iter().chain(paths.iter().map(|rel| design_file(&root.join(rel)))) {
        let file = match file {
            Ok(file) => file,
            Err(e) => { refused.push(e); continue; }
        };
        match mtf::parse_mtf_str(&file.text, index, team) {
            Ok(x) if x.max_armor.iter().map(|&a| u32::from(a)).sum::<u32>() + u32::from(x.x6().center_leg[2]) == oarmor => {
                m = Some((x, file));
                break;
            }
            Ok(_) => {}
            Err(e) => refused.push(format!("{e}")),
        }
    }
    let (mut m, file) = m.ok_or_else(|| if refused.is_empty() {
        format!("the unit file does not match MegaMek's armour: {}", t[3])
    } else {
        format!("unmodelled equipment {}: {}", t[3], refused.join("; "))
    })?;
    file.admission(&m).map_err(|why| format!("unmodelled equipment {}: {why}", t[3]))?;
    m.pos = Coord::new(number(t[4])?, number(t[5])?);
    m.facing = number(t[6])?;
    m.gunnery = number(t[7])?;
    m.piloting = number(t[8])?;
    if let Some(fresh) = fresh {
        // Standalone requests carry current BV. Recover starting BV and undamaged weapons
        // from the same public design. A design without a BV calculator keeps the wire BV.
        let mut start = m;
        start.bv = bot_sim::battle_value::Design::parse(&file.text.bytes().map(char::from).collect::<String>())
            .map(|d| d.live_value(&start).min(u16::MAX.into()) as u16).unwrap_or(number(t[25])?);
        fresh.push(start);
    }
    m.heat = number(t[9])?;
    m.prone = flag(t[10])?;
    m.shutdown = flag(t[11])?;
    m.pilot_unconscious = flag(t[12])?;
    m.pilot_hits = number(t[13])?;
    m.moved_this_turn = flag(t[14])?;
    m.move_mode = match t[15] {
        "0" => MoveMode::Stationary,
        "1" => MoveMode::Walk,
        "2" => MoveMode::Run,
        "3" => MoveMode::Jump,
        _ => return Err("movement type".into()),
    };
    m.hexes_moved = number(t[16])?;
    let _paid: u16 = number(t[17])?;
    if t[0] == "GONE" {
        // A destroyed unit keeps its roster slot: the evaluations count its team and BV.
        let armor: [u8; 11] = csv(t[18])?;
        let inside: [u8; 8] = csv(t[19])?;
        for k in 0..11 {
            m.armor[k] = armor[k].min(m.max_armor[k]);
        }
        for k in 0..8 {
            m.internal[k] = inside[k].min(m.max_internal[k]);
        }
        m.bv = number(t[25])?;
        m.alive = false;
        return Ok(Row { needs_wire6: file.needs_wire6(), id, m, view: None, mp: [0; 3] });
    }
    if !b.in_bounds(m.pos) || m.facing > 5 || m.heat < 0 || m.pilot_hits >= 6 && !m.is_tripod() {
        return Err("invalid unit".into());
    }
    if !m.moved_this_turn {
        m.move_mode = MoveMode::Stationary;
        m.hexes_moved = 0;
    }
    m.movement_heat = match m.move_mode {
        MoveMode::Jump => m.jump_heat(m.hexes_moved),
        v => v as u8,
    };
    let armor: [u8; 11] = csv(t[18])?;
    let inside: [u8; 8] = csv(t[19])?;
    if armor.iter().zip(m.max_armor).any(|(a, max)| *a > max)
        || inside.iter().zip(m.max_internal).any(|(a, max)| *a > max)
        || (inside[0] == 0 && !m.torso_cockpit()) // Core p.90
        || inside[1] == 0
    {
        return Err(format!("armor/structure mismatch {}", m.name()));
    }
    let mp: [u8; 3] = [number(t[20])?, number(t[21])?, number(t[22])?];
    let masks: [u16; 8] = csv(t[23])?;
    // Caseless doubles capacity. Apply the complete loadout before checking
    // remaining rounds or spending any slots, irrespective of row order.
    if !bins.is_empty() {
        wire6_loadout(&mut m, &file.text, bins, bot_sim::unit_file::admitted(Item::SpecialMunition))?;
    }
    let mut spent_pods = [0u16; 8];
    // Ammunition by (location, first critical slot), independent of bin order.
    let mut seen = vec![false; m.num_ammo as usize];
    if t[24] != "-" {
        for bin in t[24].split(',') {
            let [loc, slot, shots]: [u16; 3] = bin
                .split(':')
                .map(number)
                .collect::<R<Vec<_>>>()?
                .try_into()
                .map_err(|_| "ammo field")?;
            let (loc, slot) = (loc as usize, slot as usize);
            if loc >= 8 || slot >= 12 {
                return Err("ammo slot".into());
            }
            if let CritSlot::Ammo(i) = m.crits[loc][slot] {
                let i = i as usize;
                if seen[i] || shots > m.ammo[i].shots {
                    return Err(format!("ammo count {} {loc}:{slot}", m.name()));
                }
                seen[i] = true;
                m.ammo[i].shots = shots;
            } else if m.crits[loc][slot] == CritSlot::CoolantPod {
                if shots > 1 { return Err("coolant pod rounds".into()); }
                if shots == 0 { spent_pods[loc] |= 1 << slot; }
            }
        }
    }
    if seen.iter().any(|s| !s) {
        return Err(format!("unreported ammo bin {}", m.name()));
    }
    m.bv = number(t[25])?;
    // Breached locations, one bit per location; "-" = none.
    let breached: u8 = if t[26] == "-" { 0 } else { number(t[26])? };
    if masks.iter().any(|&k| k >= 4096) || pending.is_some_and(|(_, p)| p.iter().any(|&k| k >= 4096)) {
        return Err("invalid critical mask".into());
    }
    let fresh = m.clone();
    damage(b, &mut m, armor, inside, masks, breached);
    if !m.alive {
        return Err("dead or inconsistent unit".into());
    }
    // For the self-check: MegaMek applies the phase's damage to MP and piloting only at the end of the phase. The
    // decision state holds all damage (Core p.90).
    let view = match pending {
        None => None,
        Some((doomed, hit)) => {
            let mut v = fresh;
            let mut vin = inside;
            let mut vmask = masks;
            for loc in 0..8 {
                vmask[loc] &= !hit[loc];
                if doomed & (1 << loc) != 0 {
                    vin[loc] = vin[loc].max(1);
                }
            }
            damage(b, &mut v, armor, vin, vmask, breached);
            Some(v)
        }
    };
    // Core p.208. The slot stays hittable. Damage already accounted for
    // destroyed pods, and X6 supplies the live count once for the whole Mek.
    for (loc, mut mask) in spent_pods.into_iter().enumerate() {
        while mask != 0 {
            let k = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            m.crits[loc][k] = CritSlot::Inert;
        }
    }
    Ok(Row { needs_wire6: file.needs_wire6() || m.x6().big_version!=0, id, m, view, mp })
}

// Core pp.195–196. Java's shield getters already include current slot hits
// and wear. Other PENDING damage still waits for the end of the phase.
fn check_mp(id: i32, m: &Mech, view: &mut Option<Mech>, mp: [u8; 3]) -> R<()> {
    if !m.alive { return Ok(()); }
    if let Some(v) = view.as_mut() { v.weather.wind_mp = m.weather.wind_mp; }
    if let Some(v) = view.as_mut().filter(|_| m.x6().shield_size != [0; 2]) {
        v.x6_mut().shield_da = m.x6().shield_da;
        v.x6_mut().shield_dc = m.x6().shield_dc;
    }
    // Modular armour that is used up: Entity.getDamageReductionFromModularArmor destroys the plate at once if the hit was larger, and at
    // the end of the phase if it was exactly as large. The row says only that nothing is left, so the MP decide which it was.
    let fitted = m.crits.iter().flatten().any(|s| matches!(s, CritSlot::Modular(_)));
    if fitted && m.x6().mek_c1 & bot_sim::mek_c::PLATES == 0 {
        let mut other = *view.as_ref().unwrap_or(m);
        let seen = |v: &Mech| [v.effective_walk_mp(), v.effective_run_mp()] == mp[..2];
        if !seen(&other) {
            let flags = other.x6().mek_c1 ^ bot_sim::mek_c::PLATES;
            other.x6_mut().mek_c1 = flags;
            if seen(&other) { *view = Some(other); }
        }
    }
    let v = view.as_ref().unwrap_or(m);
    let observed = [v.effective_walk_mp(), v.effective_run_mp(), v.effective_jump_mp()];
    if !v.is_immobile() && observed[..2] != mp[..2] {
        return Err(format!("unit {id} has MP {observed:?} here but {mp:?} in MegaMek"));
    }
    Ok(())
}

/// Apply the imported damage to a unit built from its MTF: destroyed locations, spent and flooded slots, then armour
/// and structure.
fn damage(b: &Board, m: &mut Mech, armor: [u8; 11], inside: [u8; 8], masks: [u16; 8], breached: u8) {
    for (loc, h) in inside.iter().enumerate() {
        if *h == 0 && m.internal[loc] != 0 {
            bot_sim::combat::destroy_location(m, loc)
        }
    }
    for (loc, mask) in masks.into_iter().enumerate() {
        if inside[loc] == 0 {
            continue;
        }
        for k in 0..12 {
            if mask & (1 << k) != 0 {
                spent_slot(b, m, loc, k);
            }
        }
    }
    for loc in 0..8 {
        if breached & (1 << loc) != 0 {
            bot_sim::combat::live_flood_hull(m, loc);
        }
    }
    m.settle_loads();
    m.count_ams_ammo();
    m.armor = armor;
    m.internal = inside;
    // Lost limbs do not lie where the unit is now; LIMBS rows tell where.
    m.limbs_left = [None; 4];
}

#[derive(Clone)]
struct Snap {
    limit: Option<round_limit::Clock>,
    victory_rows: Vec<Vec<String>>,
    kind: String,
    policy: String,
    round: i32,
    quiet: u32,
    actor: usize,
    b: Board,
    units: Vec<Mech>,
    ids: Vec<i32>,
    meta: Vec<Vec<String>>,
    contacts: Vec<MixedContact>,
    targets: Option<bot_sim::unit::MixedState>,
    /// The rows of the v6 wire (wire6.rs); empty in a request of release 0.1.3.
    six: Vec<Vec<String>>,
}
include!("local_request.rs");
mod field_orders { include!("field_orders.rs"); }
mod ground_search { include!("ground_search.rs"); }
fn parse(rd: &mut dyn io::BufRead) -> R<Snap> { parse_position(rd, false) }
fn parse_position(rd: &mut dyn io::BufRead, ground: bool) -> R<Snap> {
    let root = PathBuf::from(env::args_os().nth(1).or_else(|| env::var_os("BOT_UNIT_FILES")).ok_or("no folder of unit files given")?);
    parse_snapshot(rd, root, ground)
}

#[test]
fn snow_rows_enable_slides_only_for_that_request() {
    use bot_sim::equipment_switches::{EquipmentSwitches, AVALANCHE};
    let root = PathBuf::from(env::var_os("BOT_TEST_MEKS").unwrap());
    let request = include_str!("../tests/dead_focus_move.txt").trim_start();
    for wet in [false, true, false] {
        let text = request.replace("END\n", if wet { "SNOW\t1\t1\nEND\n" } else { "END\n" });
        let snap = parse_from(&mut text.as_bytes(), root.clone()).unwrap();
        let expected = if wet { env::var_os("BOT_CORE_AVALANCHE").is_none_or(|v| v != "0") }
            else { EquipmentSwitches::of_program().on(AVALANCHE) };
        assert_eq!(snap.b.switches.on(AVALANCHE), expected);
    }
}

fn parse_from(rd: &mut dyn io::BufRead, root: PathBuf) -> R<Snap> {
    parse_snapshot(rd, root, false)
}

fn parse_snapshot(rd: &mut dyn io::BufRead, root: PathBuf, ground: bool) -> R<Snap> {
    let mut lines = rd.lines();
    let head = lines.next().ok_or("empty request")?.map_err(|_| "the request header is not UTF-8")?;
    let t: Vec<_> = head.split('\t').collect();
    if t.len() != 7 || t[0] != "BOT2" {
        return Err("malformed request header".into());
    }
    let (kind, policy) = (t[1].to_string(), t[2].to_string());
    let round: i32 = number(t[3])?;
    let id: i32 = number(t[4])?;
    let w: i16 = number(t[5])?;
    let h: i16 = number(t[6])?;
    if w <= 0 || h <= 0 || w as i32 * h as i32 > 16384 || round < 1 {
        return Err("invalid board size or round".into());
    }
    let mut b = Board::new_flat(w, h);
    let mut seen = vec![false; b.hexes.len()];
    let mut rows = vec![];
    let mut meta: Vec<Vec<String>> = vec![];
    let mut contacts = Vec::new();
    // GUEST id file: a Mek that the unit files do not describe to this program, or not as it is now. The file goes in place of its own.
    let mut guests: HashMap<i32, String> = HashMap::new();
    let mut mixed_game = false;
    let mut sheets = String::new();
    let mut return_fire = Vec::new();
    let mut quiet = None;
    let mut limit_row = None;
    let mut victory_rows = Vec::new();
    let mut six: Vec<Vec<String>> = vec![];
    let mut ended = false;
    for line in lines.take(4 * b.hexes.len() + 1024) {
        let line = line.map_err(|_| "invalid utf8")?;
        let t: Vec<_> = line.split('\t').collect();
        if wire6_take(&t, &mut meta, &mut six)? {
            continue;
        }
        match t[0] {
            "HEX" if t.len() == 9 || t.len() == 11 || t.len() == 13 => {
                let c = Coord::new(number(t[1])?, number(t[2])?);
                if !b.in_bounds(c) || seen[b.index(c)] {
                    return Err("hex off the board or sent twice".into());
                }
                seen[b.index(c)] = true;
                let water: u8 = number(t[5])?;
                let ice = flag(t[8])?;
                *b.get_mut(c) = Hex {
                    elevation: number(t[3])?,
                    woods: number::<u8>(t[4])?.min(2),
                    water: if ice { 0 } else { water },
                    ice: ice.then_some(water),
                    // 2: rough terrain beside the rubble of the RUBBLE row
                    rough: t[6] == "2" || flag(t[6])?,
                    rough_too: t[6] == "2",
                    road: flag(t[7])?,
                    // Optional building class and height; absent = no building.
                    building_class: if t.len() >= 11 { number(t[9])? } else { 0 },
                    building_height: if t.len() >= 11 { number(t[10])? } else { 0 },
                    ..Hex::default()
                };
                // Optional fire and smoke (Core pp.102, 123-124): fire 1 set this turn, 2 burning since an earlier
                // turn; smoke 1 light, 2 heavy.
                if t.len() == 13 {
                    let (fire, smoke): (u8, u8) = (number(t[11])?, number(t[12])?);
                    if fire > 2 || smoke > 2 {
                        return Err("fire or smoke level".into());
                    }
                    put_hex_fire(b.get_mut(c), fire, smoke);
                }
            }
            "SIMFIRE" => {
                if t != ["SIMFIRE", "1"] || !matches!(kind.as_str(), "ACT" | "MOVE" | "FIRE")
                    || meta.iter().any(|r| r[0] == "SIMFIRE") {
                    return Err("invalid SIMFIRE row".into());
                }
                meta.push(vec!["SIMFIRE".into(), "1".into()]);
            }
            "QUIET" => {
                if !matches!(kind.as_str(), "ACT" | "MOVE") || t.len() != 2 || quiet.is_some() {
                    return Err("invalid QUIET row".into());
                }
                let n: u32 = number(t[1])?;
                if n >= round as u32 {
                    return Err("too many quiet rounds".into());
                }
                quiet = Some(n);
            }
            "GUEST" if t.len() == 3 => {
                if guests.insert(number(t[1])?, t[2].replace('^', "\n")).is_some() { return Err("GUEST row repeated".into()); }
            }
            "MIXED_GAME" if t.as_slice() == ["MIXED_GAME", "1"] && !mixed_game => {
                mixed_game = true;
                if kind == "FIRE" { meta.push(vec!["MIXED_GAME".into(), "1".into()]); }
            }
            "XACT1" if kind == "FIRE" => meta.push(t.iter().map(|s| s.to_string()).collect()),
            "RT1" if matches!(kind.as_str(), "MOVE" | "ACT") => return_fire.push(line),
            "UNITS" | "U1" | "L1" | "W1" | "B1" | "A1" if matches!(kind.as_str(), "MOVE" | "ACT" | "FIRE") => {
                sheets.push_str(&line);
                sheets.push('\n');
            }
            "CONTACT" if matches!(kind.as_str(),
                "MOVE" | "ACT" | "FOCUS" | "DEPLOY" | "STEP" | "TAG" | "SIGHT" | "DISPLACE") => {
                contacts.push(mixed_contact(&b, &t)?);
            }
            "UNIT" | "GONE" if rows.len() < bot_sim::mech::MOST_UNITS => rows.push(line),
            "VICTORY1" | "VUNIT1" | "ZONES1" | "ZONE1" => victory_rows.push(t.iter().map(|s| s.to_string()).collect()),
            "LIMIT" if limit_row.is_none() => limit_row = Some(line),
            "BAESCORT1" if matches!(kind.as_str(), "ACT" | "MOVE") && t.len() == 1 => meta.push(vec![t[0].to_string()]),
            "BAMASK1" if kind == "FIRE" && t.len()==4 => meta.push(t.iter().map(|s|s.to_string()).collect()),
            "MOVECTX" | "SLOTS" | "POOL" | "WAITS" | "WEAPON" | "PHYSICAL" | "EXCLUDE" | "FOCUS" | "SEED" | "CHECK" | "WINDOW" | "SHOULDER" | "PENDING" | "CHARGE" | "DECL" | "PHASE" | "USED" | "PDECL" | "CDORDER" | "XHEX" | "XFIND" | "XSPOT" | "OWNBIN" | "HELD" | "RUBBLE" | "LIMBS" | "ROUNDS" | "LOAD" | "RUNONLY" | "BOOST" | "TAGGED" | "WAIT" | "ACHIT" | "SWAMP" | "SAND" | "MUD" | "LOW" | "PIT" | "IMPASSABLE" | "ACID" | "MAGMA" | "STUCK" | "WARM" | "LOWVIS" | "WEATHER" | "OPTIONS" | "GRAVITY" | "RAPIDS" | "SNOW" | "PLACE" | "SIDE" | "SEAT" | "ALLY" | "TURNS" => meta.push(t.iter().map(|s| s.to_string()).collect()),
            "END" if t.len() == 1 => {
                ended = true;
                break;
            }
            _ => return Err("unknown or malformed row".into()),
        }
    }
    if !ended || seen.contains(&false) {
        return Err("incomplete request".into());
    }
    // The ground rows are applied later. JUNGLE needs the slide bit at board layout.
    if meta.iter().any(|r| r[0] == "SNOW") {
        b.switches = b.switches.with_snow();
    }
    wire6_board(&six, &mut b)?;
    let idx = unit_files(&root)?;
    let mut fresh = (matches!(kind.as_str(), "ACT" | "MOVE") && (crate::muse_input::enabled11() || match policy.as_str() {
        "council" => search_plan::plan().muse > 0,
        "queen" => queen_plan::plan().search.muse > 0,
        _ => false,
    })).then(Vec::new);
    let mut units: Vec<Mech> = vec![];
    let mut ids = vec![];
    let mut views: Vec<Option<Mech>> = vec![];
    let mut reported_mp = Vec::with_capacity(rows.len());
    let mut bins: HashMap<i32, Vec<&str>> = HashMap::new();
    for r in six.iter().filter(|r| r[0] == "ROUNDS") {
        bins.entry(number(&r[1])?).or_default().push(&r[2]);
    }
    if !six.is_empty() && !six.iter().any(|r| r[0] == "WIRE6") {
        return Err("v6 rows without WIRE6".into());
    }
    // PENDING id doomed m0,..,m7: damage MegaMek applies at the end of the phase.
    let mut pend: HashMap<i32, Pending> = HashMap::new();
    for r in meta.iter().filter(|r| r[0] == "PENDING") {
        if r.len() != 4 {
            return Err("PENDING row".into());
        }
        if pend.insert(number(&r[1])?, (number(&r[2])?, csv(&r[3])?)).is_some() {
            return Err("PENDING row repeated".into());
        }
    }
    let mut waits: HashMap<i32, u8> = HashMap::new();
    for r in meta.iter().filter(|r| r[0] == "WAIT") {
        let [_, id, zone, offset] = r.as_slice() else { return Err("WAIT fields".into()) };
        let (zone, offset): (usize, u8) = (number(zone)?, number(offset)?);
        let zone = *[4u8, 0, 5, 1, 6, 2, 7, 3, 8].get(zone.wrapping_sub(1)).ok_or("WAIT zone")?;
        if !matches!(kind.as_str(), "FOCUS" | "ACT" | "MOVE" | "DEPLOY" | "STEP") || offset > 24 || i32::from(offset) * 2 >= i32::from(b.width.min(b.height))
            || waits.insert(number(id)?, zone + 10 * offset).is_some() {
            return Err("WAIT row".into());
        }
    }
    let mut to_place: HashSet<i32> = HashSet::new();
    for r in meta.iter().filter(|r| r[0] == "PLACE") {
        if kind != "DEPLOY" || r.len() != 4 || waits.contains_key(&number(&r[1])?) || !to_place.insert(number(&r[1])?) {
            return Err("PLACE row".into());
        }
    }
    let mut boosts: HashMap<i32, [bot_sim::boosters::Booster; 2]> = HashMap::new();
    for r in meta.iter().filter(|r| r[0] == "BOOST") {
        let [_, id, masc, supercharger] = r.as_slice() else { return Err("BOOST fields".into()) };
        let mut both = [bot_sim::boosters::Booster::default(); 2];
        for (b, text) in both.iter_mut().zip([masc, supercharger]).filter(|x| x.1 != "-") {
            let v: Vec<&str> = text.split(':').collect();
            let [works, level, _, state] = v[..] else { return Err("BOOST device".into()) };
            let state: u8 = number(state)?;
            if state > 3 {
                return Err("BOOST state".into());
            }
            *b = bot_sim::boosters::Booster { works: flag(works)?, level: number(level)?, used: state > 0, failed: state > 1, owed: state == 2 };
        }
        if boosts.insert(number(id)?, both).is_some() {
            return Err("BOOST row repeated".into());
        }
    }
    let window: Option<i32> = meta.iter().find(|r| r[0] == "WINDOW").and_then(|r| r.get(1)?.parse().ok());
    let mut needs_wire6 = false;
    for line in rows {
        let t: Vec<&str> = line.split('\t').collect();
        let pending = t.get(1).and_then(|v| v.parse::<i32>().ok()).and_then(|v| pend.get(&v).copied());
        let loads = bins.remove(&number::<i32>(t.get(1).ok_or("missing UNIT id")?)?).unwrap_or_default();
        let guest = guests.remove(&number::<i32>(t[1])?);
        let mut r = unit(&t, idx, &root, guest.as_ref(), &loads, fresh.as_mut(), &b, pending)?;
        needs_wire6 |= r.needs_wire6;
        reported_mp.push(r.mp);
        // What a device can do comes from MegaMek alone.
        r.m.boosters = boosts.get(&r.id).copied().unwrap_or_default();
        if ids.contains(&r.id) {
            return Err("ambiguous roster or overlap".into());
        }
        ids.push(r.id);
        units.push(r.m);
        views.push(r.view);
    }
    if !guests.is_empty() { return Err("GUEST of no unit".into()); }
    if !bins.is_empty() { return Err("ROUNDS of no unit".into()); }
    // Already checked against the design before spending any rounds.
    six.retain(|r| r[0] != "ROUNDS");
    if let Some(fresh) = fresh {
        crate::muse_input::set_roster(crate::muse_input::Roster::new(&fresh, Box::new(|_, m| m.bv)));
    }
    for team in 0..2 {
        let mut zones: Vec<u8> = waits.values().copied().collect();
        zones.sort_unstable();
        zones.dedup();
        for zone in zones {
            let k: Vec<usize> = (0..units.len()).filter(|&k| units[k].team == team && waits.get(&ids[k]) == Some(&zone)).collect();
            if k.iter().any(|&k| !units[k].alive || units[k].moved_this_turn) {
                return Err("WAIT of a unit that is gone or moved".into());
            }
            if !bot_sim::map_entry::park(&b, &mut units, &k, zone) {
                return Err("WAIT zone has no entry hex".into());
            }
        }
    }
    if waits.keys().any(|id| !ids.contains(id)) {
        return Err("WAIT of no unit".into());
    }
    read_seat(&ids, &meta, &mut units)?;
    // Core pp.78–80,114. STEP Physical already sees the post-Ranged
    // falls. Keep the accepted attack in sequence as a forced miss.
    let physical = kind == "PHYS" || kind == "STEP" && wire6_step_name(&six) == Some("Physical");
    if ground && kind == "GROUND" {
        ground_search::bind_legacy_order(&ids, &units, &mut meta)?;
    }
    // GROUND also forecasts the physical phase. An already fallen
    // attacker stays in the announced queue as a forced miss.
    read_charge_orders(&b, &ids, &meta, &mut units, physical || ground && kind == "GROUND")?;
    // Airborne status is known only after CDORDER. An open move window may share a hex too.
    let fixed = |i: usize| occupies_ground(&units[i]) && window != Some(ids[i])
        && !waits.contains_key(&ids[i]) && !to_place.contains(&ids[i]);
    // The Heat step is asked while a death from above still waits over an occupied hex, its order already gone. Nothing in it depends on places.
    let heat_step = kind == "STEP" && wire6_step_name(&six) == Some("Heat");
    if !heat_step && (0..units.len()).any(|i| fixed(i) && (0..i).any(|j| units[j].pos == units[i].pos && fixed(j) && !wire6_apart(&six, &b, units[i].pos, ids[i], ids[j]))) {
        return Err("ambiguous roster or overlap".into());
    }
    // SHOULDER id left right: 1 = the shoulder actuator works (Core pp.77, 83).
    for r in meta.iter().filter(|r| r[0] == "SHOULDER" && r.len() == 4) {
        let Ok(sid) = r[1].parse::<i32>() else { continue };
        let Some(k) = ids.iter().position(|&v| v == sid) else { continue };
        for arm in 0..2 {
            if units[k].alive && r[2 + arm] == "0" && units[k].internal[[LOC_LA, LOC_RA][arm]] > 0 {
                units[k].arm_shoulder_hit[arm] = true;
            }
        }
    }
    // Exclude a covered mount only in this request-local firing projection, like TAG below.
    // Never apply a critical or change the carrier sheet. A fresh request rebuilds readiness.
    if kind == "FIRE" {
        let mut covered = HashSet::new();
        for row in meta.iter().filter(|row|row[0]=="BAMASK1") {
            let host:i32=number(&row[1])?;
            let rider:i32=number(&row[2])?;
            let k=ids.iter().position(|&id|id==host).ok_or("unknown carrier")?;
            if rider<0 || ids.contains(&rider) {return Err("invalid rider ID".into())}
            let w=weapon_at(&units[k],&row[3])?;
            if !covered.insert((k,w)) {return Err("duplicate rider block".into())}
            units[k].weapons[w].destroyed=true;
        }
    }
    // MegaMek fires TAG in a phase of its own, before this one. It does no damage, so no plan here needs it.
    if kind == "FIRE" {
        for m in &mut units {
            m.weapons.iter_mut().filter(|w| w.wtype.is_tag()).for_each(|w| w.destroyed = true);
        }
    }
    // Only a negotiated vehicle frame can have no acting Mek.
    let vehicle = ground && kind == "GROUND";
    if ground && (!vehicle || meta.iter().any(|r| r[0] == "WINDOW")) {
        return Err("invalid ground snapshot".into());
    }
    let actor = if vehicle { 0 } else { ids.iter().position(|&v| v == id).ok_or("unknown actor")? };
    // WINDOW id mode hexes paid backward entered (Core p.51). Mode 1 walk, 2 run; hexes since the last reversal; MP
    // spent this turn; travel direction into the hex, or 6.
    if let Some(r) = meta.iter().find(|r| r[0] == "WINDOW") {
        read_window(&b, &six, &kind, id, &mut units[actor], r)?;
    }
    // Firing has the sheets for artillery alone, as bystanders of a blast.
    let firing = kind == "FIRE";
    let mut unasked = vec![];
    let targets = target_policy::movement_sheets(&sheets, &ids, &b, if firing { &mut unasked } else { &mut contacts })?;
    if let Some(state) = &targets {
        let encounter = bot_sim::other_targets::round::Encounter::new(state, &ids, &return_fire)?;
        b.bystanders = Some(std::sync::Arc::new(encounter.bind(&units)));
        if !firing { b.encounter = b.bystanders.clone(); }
    } else if !return_fire.is_empty() { return Err("orphan RT1".into()); }
    if !vehicle && (units[actor].team != 0 || !units[actor].alive
        || !(units.iter().any(|x| x.alive && x.team == 1) || contacts.iter().any(|c| c.enemy && c.position.is_some())
            || mixed_game && matches!(kind.as_str(), "MOVE" | "ACT" | "FOCUS" | "DEPLOY" | "STEP"))) {
        return Err("the unit is not ours, or no enemy is left".into());
    }
    bot_sim::combat::refresh_pods(&b, &mut units);
    let limit = limit_row.map(|line| round_limit::Clock::parse(
        &line.split('\t').collect::<Vec<_>>(), round as u32, units.len()
    )).transpose()?;
    let mut s = Snap { kind, policy, round, quiet: quiet.unwrap_or(0), actor, b, units, ids, meta, six, limit, victory_rows, contacts, targets };
    read_items(&mut s)?;
    wire6_read_snapshot(&mut s, needs_wire6)?;
    wire6_tripod_views(&s,&mut views)?;
    for (i, mp) in reported_mp.into_iter().enumerate() {
        let settled = views[i].is_none();
        check_mp(s.ids[i], &s.units[i], &mut views[i], mp)?;
        // With no damage waiting, MegaMek goes on counting a plate that went with its limb: plan with its MP.
        if settled {
            if let Some(as_counted) = views[i].take() { s.units[i] = as_counted; }
        }
    }
    import_check(&s.ids, &s.units, &views, &s.meta, round);
    if env::var_os("BOT_DUMP_UNITS").is_some() {
        for (id, m) in s.ids.iter().zip(&s.units) {
            eprintln!("MEK\t{id}\t{m:?}");
        }
    }
    Ok(s)
}
/// SEAT and ALLY rows. Every request sets the seat anew.
fn read_seat(ids: &[i32], meta: &[Vec<String>], units: &mut [Mech]) -> R<()> {
    let mut rows = meta.iter().filter(|r| r[0] == "SEAT");
    let seat = rows.next();
    if rows.next().is_some() || seat.is_none() && meta.iter().any(|r| matches!(r[0].as_str(), "ALLY" | "TURNS")) {
        return Err("SEAT rows".into());
    }
    for id in meta.iter().filter(|r| r[0] == "ALLY").flat_map(|r| &r[1..]) {
        let i = actor_index(ids, id)?;
        if units[i].team != 0 {
            return Err("ALLY of an enemy".into());
        }
        units[i].ally = true;
    }
    let mut chosen = None;
    if let Some(row) = seat {
        let mut mask = 0u64;
        for id in &row[1..] {
            let i = actor_index(ids, id)?;
            if units[i].team != 0 || units[i].ally {
                return Err("SEAT of another player".into());
            }
            mask |= 1 << i;
        }
        chosen = Some(mask);
    }
    bot_sim::alternating_turns::set_seat(chosen);
    Ok(())
}
/// The TURNS row, or None.
fn dealt(s: &Snap) -> R<Option<bot_sim::alternating_turns::Dealt>> {
    let mut rows = s.meta.iter().filter(|r| r[0] == "TURNS");
    let Some(row) = rows.next() else { return Ok(None) };
    let sides = row[1..].iter().map(|t| number(t)).collect::<R<Vec<u8>>>()?;
    match bot_sim::alternating_turns::Dealt::new(&sides) {
        Some(d) if rows.next().is_none() => Ok(Some(d)),
        _ => Err("TURNS row".into()),
    }
}
/// The planning seed: a SEED row, or a fixed hash of round and actor.
fn test_seed(s: &Snap) -> R<Option<u64>> {
    match s.meta.iter().find(|r| r[0] == "SEED") {
        Some(r) => Ok(Some(number(r.get(1).ok_or("SEED row")?)?)),
        None => Ok(None),
    }
}
fn seed(s: &Snap) -> R<u64> {
    Ok(test_seed(s)?.unwrap_or(0x61589_u64 ^ ((s.round as u64) << 24) ^ ((s.ids[s.actor] as u64) << 8)))
}
/// The own side's focus target from the FOCUS row; the enemy's is never given.
fn focus(s: &Snap) -> R<[Option<usize>; 2]> {
    // BotWire.roundStart clears the row before asking. On a failed ask or
    // reconnect there is no held target. Use the same public choice as for
    // a lost target. Never replace a supplied (possibly invalid) commitment.
    // Game Log deliberately omits bot plans. Review also has no held focus in older logs.
    if (!s.six.is_empty() || council_move::deep::reviewing()) && !s.meta.iter().any(|r| r[0] == "FOCUS") {
        return Ok([bot_sim::queen_bot::focus_or_next(&s.b, &s.units, 0, None), None]);
    }
    let [_, own, masked] = unique_meta(s, "FOCUS")? else {return Err("FOCUS fields".into())};
    if masked != "-1" {return Err("opposing focus".into())}
    let id: i32 = number(own)?;
    if id == -1 && !s.units.iter().any(|m|m.alive && m.team==1) {return Ok([None,None])}
    let k=s.ids.iter().position(|&v|v==id).ok_or("unknown focus")?;
    if id < 0 || s.units[k].team != 1 {return Err("stale own focus".into())}
    // The target may have been destroyed earlier in the round.
    Ok([bot_sim::queen_bot::focus_or_next(&s.b, &s.units, 0, Some(k)),None])
}
fn state(s: &Snap, order: Vec<usize>) -> R<PublicState> {
    Ok(PublicState { board: s.b.clone(), mechs: s.units.clone(), order, focus: focus(s)? })
}
fn role(policy: &str) -> R<u8> {
    match policy {
        "queen" => Ok(12),
        _ => Err("unknown policy".into()),
    }
}

fn read_window(b: &Board, six: &[Vec<String>], kind: &str, id: i32, m: &mut Mech, r: &[String]) -> R<()> {
    let [_, wid, mode, hexes, paid, back, entered] = &r[..] else { return Err("WINDOW row".into()) };
    let wid: i32 = number(wid)?;
    if wid != id {
        return Err("WINDOW row for another unit".into());
    }
    m.move_mode = match mode.as_str() {
        "1" => MoveMode::Walk,
        "2" => MoveMode::Run,
        _ => return Err("window mode".into()),
    };
    m.moved_this_turn = true;
    m.hexes_moved = number(hexes)?;
    m.movement_heat = bot_sim::build6::movement_heat(m, m.move_mode, m.hexes_moved);
    let entered: u8 = number(entered)?;
    let paid: u8 = number(paid)?;
    if entered > 6 || !m.prone && !wire6_continuation(b, six, m.pos, paid, kind) {
        return Err("window state".into());
    }
    m.mwin = Some(bot_sim::move_window::MoveWindow { paid, backward: flag(back)?, entered });
    Ok(())
}

// Route letters: H hold, F/B step, L/R turn, J jump, S stand, P drop prone.
fn ground_routes(b: &Board, units: &[Mech], i: usize, mv: &MoveCandidate, limit: usize) -> Vec<String> {
    let m = &units[i];
    let run = mv.mode == MoveMode::Run;
    let restricted = m.has_hip_or_leg_level_restriction();
    let max_elev: i8 = if restricted { 1 } else { 2 };
    let enemy: HashSet<Coord> = units.iter().filter(|u| occupies_ground(u) && u.team != m.team).map(|u| u.pos).collect();
    type St = (Coord, u8, u8, u8); // pos, facing, mp, hexes
    let stand = if mv.attempt_stand { 2u8 } else { 0 };
    let start: St = (m.pos, m.facing, stand, 0);
    let mut pred: HashMap<St, Vec<(St, char)>> = HashMap::new();
    let mut layer: Vec<HashSet<St>> = vec![HashSet::new(); mv.mp_spent as usize + 1];
    if stand > mv.mp_spent {
        return vec![];
    }
    layer[stand as usize].insert(start);
    pred.insert(start, vec![]);
    for mp in stand as usize..=mv.mp_spent as usize {
        let states: Vec<St> = layer[mp].iter().copied().collect();
        for st @ (pos, f, _, hexes) in states {
            let mut push = |n: St, a: char, layer: &mut Vec<HashSet<St>>| {
                if n.2 as usize <= mv.mp_spent as usize && n.3 <= mv.hexes_moved {
                    let e = pred.entry(n).or_default();
                    if !e.iter().any(|x| x.0 == st && x.1 == a) {
                        e.push((st, a));
                    }
                    layer[n.2 as usize].insert(n);
                }
            };
            for (a, df) in [('L', -1i8), ('R', 1i8)] {
                push((pos, rotate_facing(f, df), mp as u8 + 1, hexes), a, &mut layer);
            }
            let dirs: &[(char, u8)] = if run { &[('F', 0)] } else { &[('F', 0), ('B', 3)] };
            for &(a, rot) in dirs {
                let to = pos.neighbor((f + rot) % 6);
                if !b.in_bounds(to) || enemy.contains(&to) {
                    continue;
                }
                let (from_h, to_h) = (b.get(pos), b.get(to));
                if a == 'B' && from_h.floor_elevation().abs_diff(to_h.floor_elevation()) > u8::from(!restricted) {
                    continue;
                }
                if let Some(cost) = bot_sim::movement::step_mp_on(b, pos, to, max_elev) {
                    push((to, f, mp as u8 + cost, hexes + 1), a, &mut layer);
                }
            }
        }
    }
    let goal: St = (mv.dest, mv.facing, mv.mp_spent, mv.hexes_moved);
    let mut out = vec![];
    // Depth-first over predecessors; the first route prefers forward steps and late turns.
    fn back(
        st: (Coord, u8, u8, u8),
        start: (Coord, u8, u8, u8),
        pred: &HashMap<(Coord, u8, u8, u8), Vec<((Coord, u8, u8, u8), char)>>,
        tail: &mut Vec<char>,
        out: &mut Vec<String>,
        limit: usize,
        budget: &mut usize,
    ) {
        if out.len() >= limit || *budget == 0 {
            return;
        }
        *budget -= 1;
        if st == start {
            out.push(tail.iter().rev().collect());
            return;
        }
        let Some(ps) = pred.get(&st) else { return };
        for &(p, a) in ps {
            tail.push(a);
            back(p, start, pred, tail, out, limit, budget);
            tail.pop();
        }
    }
    let mut budget = 20000;
    back(goal, start, &pred, &mut vec![], &mut out, limit, &mut budget);
    let prefix = if mv.attempt_stand { "S" } else { "" };
    out.into_iter()
        .map(|r| {
            let s = format!("{prefix}{r}");
            if s.is_empty() { "H".to_string() } else { s }
        })
        .collect()
}
fn turns(from: u8, to: u8) -> String {
    let right = (to + 6 - from) % 6;
    if right <= 3 { "R".repeat(right as usize) } else { "L".repeat((6 - right) as usize) }
}
/// Core pp.50-51: a jump follows a shortest path on the board and may not enter a hex above start level + Jumping MP.
/// Of these, send paths whose highest hex is lowest.
fn jump_routes(b: &Board, units: &[Mech], i: usize, mv: &MoveCandidate, limit: usize) -> Vec<String> {
    let m = &units[i];
    if mv.jump_route() != 0 {
        let Some(dirs) = bot_sim::bldcivil6::directions(m.pos, mv) else { return vec![] };
        let mut route = String::from("J");
        let mut facing = m.facing;
        for d in dirs {
            route.push_str(&turns(facing, d));
            route.push('F');
            facing = d;
        }
        route.push_str(&turns(facing, mv.facing));
        return vec![route];
    }
    // Use the menu's surfaces in both passes, including the forbidden first
    // hex from indoors (p.132) and the distinct landing below a bridge.
    let flat = if mv.x6().stand == bot_sim::bld6::UNDER {
        bot_sim::bldmove6::jump_board_under(b, m, mv.dest)
    } else {
        bot_sim::bldmove6::jump_board(b, m)
    };
    // A closed first hex from indoors also bars a landing below the deck.
    if b.has_bld() && flat.is_none() { return vec![]; }
    let b = flat.as_ref().unwrap_or(b);
    let (o, d) = (m.pos, mv.dest);
    let total = o.distance(d);
    let level = |c: Coord| i32::from(b.get(c).floor_elevation());
    let on_dag = |c: Coord| b.in_bounds(c) && o.distance(c) + c.distance(d) == total;
    // best[c] = the lowest possible highest level from c (exclusive) to the destination (inclusive).
    let mut best: HashMap<Coord, i32> = HashMap::new();
    best.insert(d, i32::MIN);
    let mut layer = vec![d];
    for _ in 0..total {
        let mut next: Vec<Coord> = vec![];
        for &c in &layer {
            let via = best[&c].max(level(c));
            for k in 0..6u8 {
                let p = c.neighbor(k);
                if !on_dag(p) || p.distance(d) != c.distance(d) + 1 {
                    continue;
                }
                let e = best.entry(p).or_insert(i32::MAX);
                if via < *e {
                    *e = via;
                }
                if !next.contains(&p) {
                    next.push(p);
                }
            }
        }
        layer = next;
    }
    let Some(&goal) = best.get(&o) else { return vec![] };
    if flat.is_some() && goal > level(o) + i32::from(bot_sim::movement::launch_mp(m, b.get(o))) {
        return vec![];
    }
    let mut out: Vec<String> = vec![];
    // Depth-first along optimal steps, the current heading first (fewest turns), then lower direction.
    fn dfs(c: Coord, f: u8, s: &mut String, d: Coord, goal: i32, best: &HashMap<Coord, i32>, b: &Board,
           out: &mut Vec<String>, end_facing: u8, limit: usize, budget: &mut usize) {
        if out.len() >= limit || *budget == 0 {
            return;
        }
        *budget -= 1;
        if c == d {
            let r = format!("{s}{}", turns(f, end_facing));
            if !out.contains(&r) {
                out.push(r);
            }
            return;
        }
        let mut dirs: Vec<u8> = (0..6u8).collect();
        dirs.sort_by_key(|&k| (k != f, k));
        for k in dirs {
            let n = c.neighbor(k);
            let Some(&bn) = best.get(&n) else { continue };
            if n.distance(d) + 1 != c.distance(d) || bn.max(i32::from(b.get(n).floor_elevation())) > goal {
                continue;
            }
            let len = s.len();
            if s.starts_with("JK") {
                // A mechanical booster jumps without changing facing. The six
                // legal translations cost one MP each, including side steps.
                let letter = ['F', 'W', 'X', 'B', 'Z', 'Q'][usize::from((k + 6 - f) % 6)];
                s.push(letter);
                dfs(n, f, s, d, goal, best, b, out, end_facing, limit, budget);
            } else {
                s.push_str(&turns(f, k));
                s.push('F');
                dfs(n, k, s, d, goal, best, b, out, end_facing, limit, budget);
            }
            s.truncate(len);
        }
    }
    let mut budget = 5000;
    let prefix = if m.has_mechanical_jump() { "JK" } else { "J" };
    dfs(o, m.facing, &mut String::from(prefix), d, goal, &best, b, &mut out, mv.facing, limit, &mut budget);
    out
}
fn declared_attack(mv: &MoveCandidate) -> Option<(u8, usize)> {
    mv.run_path.attack()
}
fn routes(b: &Board, units: &[Mech], i: usize, mv: &MoveCandidate) -> Vec<String> {
    let m = &units[i];
    if m.walk_on != 0 {
        // Core p.37: "E<x>.<y>.<facing>:" names the entry hex; the steps from there follow. H: the unit cannot enter and stays off.
        if mv.mode == MoveMode::Stationary { return vec!["H".into()]; }
        let Some((u, e)) = bot_sim::map_entry::at_origin_beside(b, m, mv, units) else { return vec![] };
        let mut on = units.to_vec();
        on[i] = u;
        if b.has_bld() && mv.mode == MoveMode::Jump {
            // p.224. The edge is the first hex crossed, not an indoor
            // takeoff. Use exactly the surfaces used to select this edge.
            let Some((flat, _)) = bot_sim::bldmove6::jump_on_view(b, m, mv, units) else { return vec![] };
            return jump_routes(&flat, &on, i, mv, 3).into_iter()
                .map(|r| format!("E{}.{}.{}:{r}", e.x, e.y, u.facing)).collect();
        }
        if b.has_bld() {
            let stand = bot_sim::bldmove6::edge_stand(b, e, mv);
            bot_sim::bldhit6::put(&mut on[i], (e, stand));
            if !wire6_ground_end(b, &on[i], mv) { return vec![]; }
        }
        let deploy_only = mv.mode != MoveMode::Jump && mv.dest == e && mv.facing == u.facing
            && (!b.has_bld() || mv.run_path.fields().0 == 0);
        let steps = if deploy_only { vec![String::new()] } else { routes(b, &on, i, mv) };
        return steps.into_iter().map(|r| format!("E{}.{}.{}:{r}", e.x, e.y, u.facing)).collect();
    }
    // Core p.51: a standing unit's drop is the same move standing, then P (1 MP, same facing).
    if mv.end_prone && !m.prone {
        let mut up = mv.clone();
        up.end_prone = false;
        up.mp_spent = mv.mp_spent.saturating_sub(1);
        if up.mp_spent == 0 {
            return if up.dest == m.pos && up.facing == m.facing { vec!["P".into()] } else { vec![] };
        }
        return routes(b, units, i, &up).into_iter().map(|r| if r == "H" { "P".into() } else { format!("{r}P") }).collect();
    }
    // MP already spent this turn; the route continues the same move.
    let paid = m.mwin.map_or(0, |w| w.paid);
    if m.run_only && mv.mp_spent == 0 {
        return vec!["H".into()];
    }
    if mv.end_prone {
        // Prone units may hold or turn in place.
        if mv.dest == m.pos && (mv.mode == MoveMode::Stationary || (m.mwin.is_some() && mv.facing == m.facing && mv.mp_spent == paid)) {
            return vec!["H".into()];
        }
        let r = turns(m.facing, mv.facing);
        if mv.dest == m.pos && (mv.hexes_moved == 0 || m.mwin.is_some()) && !r.is_empty() && mv.mp_spent as usize == paid as usize + usize::from(m.turn_cost(r.len() as i8)) {
            return vec![r];
        }
        return vec![];
    }
    // Core p.133: a unit that still stands after its entry brought a building down goes on with its move, and may end it there.
    if (b.has_bld() || b.switches.on(bot_sim::equipment_switches::STRUCTURES)) && !m.prone && !mv.attempt_stand && mv.dest == m.pos && mv.facing == m.facing
        && m.mwin.is_some_and(|w| w.paid > 0 && w.paid == mv.mp_spent) {
        return vec!["H".into()];
    }
    match mv.mode {
        MoveMode::Stationary => vec!["H".into()],
        MoveMode::Jump => jump_routes(b, units, i, mv, 3),
        _ => {
            if b.has_bld() && !wire6_ground_end(b, m, mv) { return vec![]; }
            if let Some(path) = wire6_path(m, mv) {
                return vec![path];
            }
            let mut v = vec![];
            // The candidate's own path: two bits per MP (1 step, 2 left, 3 right); bit k of the mask = the step at MP
            // k is backward. A stand stores its free facing in the first two MP.
            {
                let (raw, back) = mv.run_path.fields();
                let (mut s, first) = if mv.attempt_stand {
                    (format!("S{}", turns(m.facing, (raw & 7) as u8 % 6)), 2)
                } else {
                    (String::new(), 0)
                };
                for k in first..bot_sim::movement::RunPath::MAX_MP {
                    match (raw >> (2 * k)) & 3 {
                        1 => s.push(if back >> k & 1 == 1 { 'B' } else { 'F' }),
                        2 => s.push('L'),
                        3 => s.push('R'),
                        _ => {}
                    }
                }
                // Keep it only if it ends where the candidate does.
                let (mut pos, mut f) = (m.pos, m.facing);
                for c in s.chars() {
                    match c {
                        'L' => f = rotate_facing(f, -1),
                        'R' => f = rotate_facing(f, 1),
                        'F' => pos = pos.neighbor(f),
                        'B' => pos = pos.neighbor((f + 3) % 6),
                        _ => {}
                    }
                }
                if !s.is_empty() && pos == mv.dest && f == mv.facing {
                    v.push(s);
                }
            }
            if m.mwin.is_some() {
                // After a stand in a window only the candidate's own path is valid: ground_routes counts MP from the
                // start of the turn.
                return v;
            }
            // Send the candidate's own path, never another route to the same end state: they differ in rolls and
            // modifiers. A charge's MP include entering the target's hex.
            if !v.is_empty() || declared_attack(mv).is_some() {
                return if v.is_empty() { vec![String::new()] } else { v };
            }
            // A substitute path may use a different floor or different entry rolls.
            if b.has_bld() { return v; }
            for r in ground_routes(b, units, i, mv, 4) {
                if !v.contains(&r) {
                    v.push(r);
                }
            }
            v
        }
    }
}

fn required_seed(s: &Snap) -> R<u64> {
    let [_, value] = unique_meta(s, "SEED")? else {return Err("SEED fields".into())};
    number(value)
}

// INIT1 is relative to the requesting side, like UNIT and FOCUS.
// Only convert when converting the roster to absolute team numbers.
fn absolute_board(s: &Snap, observer: u8) -> Board {
    let mut b = s.b.clone();
    if observer == 1 {
        b.initiative.base.swap(0, 1);
        if let Some(die) = &mut b.initiative.die { die.swap(0, 1); }
    }
    b
}

fn movement_state(s: &Snap) -> R<(PublicState, u8)> {
    let [_, observer, loser] = unique_meta(s, "MOVECTX")? else {
        return Err("MOVECTX fields".into());
    };
    let observer: u8 = number(observer)?;
    let loser: u8 = number(loser)?;
    if observer > 1 || loser > 1 || s.units[s.actor].team != 0 {
        return Err("invalid movement teams".into());
    }
    let mut slots = s.meta.iter().filter(|r| r[0] == "SLOTS");
    let slot_row = slots.next();
    if slot_row.is_some_and(|r| r.len() == 1) || slots.next().is_some() {
        return Err("empty or repeated SLOTS".into());
    }
    let later = slot_row.map_or(&[][..], |r| &r[1..]);
    let mut windows = s.meta.iter().filter(|r| r[0] == "WINDOW");
    let window = windows.next();
    if windows.next().is_some()
        || window.is_some() != s.units[s.actor].mwin.is_some()
        || window.is_some() && s.kind != "MOVE"
    {
        return Err("invalid movement window".into());
    }
    let mut seeds = s.meta.iter().filter(|r| r[0] == "SEED");
    if seeds.next().is_some_and(|r| r.len() != 2) || seeds.next().is_some() {
        return Err("invalid SEED row".into());
    }
    if s.meta.iter().any(|r| !matches!(
        r[0].as_str(), "SIMFIRE" | "MOVECTX" | "SLOTS" | "POOL" | "FOCUS" | "WINDOW" |
        "SEED" | "WAITS" | "BAESCORT1" | "CHECK" | "SHOULDER" | "PENDING" | "HELD" | "CDORDER" | "LIMBS" | "ROUNDS" | "RUBBLE" | "RUNONLY" | "BOOST" | "WAIT" | "ACHIT" | "SWAMP" | "SAND" | "MUD" | "LOW" | "PIT" | "IMPASSABLE" | "ACID" | "MAGMA" | "STUCK" | "WARM" | "LOWVIS" | "WEATHER" | "OPTIONS" | "GRAVITY" | "RAPIDS" | "SNOW" | "SEAT" | "ALLY"
    )) {
        return Err("unexpected movement metadata".into());
    }

    let eligible = |m: &Mech| m.alive && !m.moved_this_turn && !m.is_immobile();
    let own = bot_sim::alternating_turns::in_seat((0..s.units.len()).filter(|&i| s.units[i].team == 0 && eligible(&s.units[i])).collect());
    let actor = &s.units[s.actor];
    if !eligible(actor) && !(actor.alive && !actor.is_immobile() && window.is_some()) {
        return Err("ineligible movement actor".into());
    }
    let anchor = if super::bot_turn::searches(role(&s.policy)?) && !actor.mid_move() {
        *own.first().ok_or("no unit may move")?
    } else {
        s.actor
    };
    if s.kind == "ACT" && anchor != s.actor {
        return Err("ACT must name the first unit that may move".into());
    }
    let mut remaining = [Vec::new(), Vec::new()];
    for (i, m) in s.units.iter().enumerate() {
        if m.team > 1 {
            return Err("invalid movement roster team".into());
        }
        if i != anchor && eligible(m) {
            remaining[m.team as usize].push(i);
        }
    }
    if s.kind == "ACT" {
        let mut pool = unique_meta(s, "POOL")?[1..].iter()
            .map(|id| actor_index(&s.ids, id)).collect::<R<Vec<_>>>()?;
        pool.sort_unstable();
        if pool != own {
            return Err("ACT pool differs from eligible actors".into());
        }
    } else if s.kind != "MOVE" || s.meta.iter().any(|r| r[0] == "POOL") {
        return Err("unexpected movement pool or request".into());
    }
    let mut remaining = remaining.map(|actors| actors.into_iter());
    let mut order = vec![anchor];
    for slot in later {
        let side = match slot.as_str() {
            "0" => 0,
            "1" => 1,
            _ => return Err("invalid SLOTS side".into()),
        };
        if let Some(actor) = remaining[side].next() {
            order.push(actor);
        } else if !council_move::deep::reviewing_meks_only() {
            return Err("extra movement slot".into());
        }
    }
    if remaining.iter_mut().any(|actors| actors.next().is_some()) {
        return Err("missing movement slot".into());
    }
    let [own_focus, None] = focus(s)? else {
        return Err("unexpected opponent focus".into());
    };
    let mut absolute_focus = [None; 2];
    absolute_focus[observer as usize] = own_focus;
    let mut units = s.units.clone();
    for unit in &mut units {
        unit.team ^= observer;
    }
    Ok((PublicState { board: absolute_board(s, observer), mechs: units, order, focus: absolute_focus }, loser))
}

/// Council's answer to an ACT request, for the MOVE request that follows it: the search is the same.
struct Chosen { asked: Vec<u8>, turn: Turn, unit: usize, movement: MoveCandidate }
/// What a request makes of its rows besides the board and the units: the order, the focus targets, the initiative
/// loser and the seed.
type Turn = (Vec<usize>, [Option<usize>; 2], u8, u64);
static CHOSEN: std::sync::Mutex<Option<Chosen>> = std::sync::Mutex::new(None);

/// Every byte of the request except its kind, its unit and the POOL and WAITS rows, in which an ACT and its MOVE must differ.
fn same_turn(raw: &[u8]) -> Option<Vec<u8>> {
    let mut lines = raw.split_inclusive(|&c| c == b'\n');
    let head: Vec<&[u8]> = lines.next()?.split(|&c| c == b'\t').collect();
    if head.len() != 7 || !matches!(head[1], b"ACT" | b"MOVE") {
        return None;
    }
    let mut out = Vec::with_capacity(raw.len());
    for k in [0, 2, 3, 5, 6] {
        out.extend_from_slice(head[k]);
        out.push(b'\t');
    }
    lines.filter(|l| !l.starts_with(b"POOL\t") && !l.starts_with(b"WAITS\t")).for_each(|l| out.extend_from_slice(l));
    Some(out)
}

/// An engine that stalled in the failed stand or the fall leaves nothing of the move, yet MegaMek asks how it goes on: the unit
/// stays. `Entity.isActive` does not look at a stall.
fn stalled_window(s: &Snap) -> Option<String> {
    let m = &s.units[s.actor];
    if !(m.alive && m.mwin.is_some() && m.x6().stalled() && !m.pilot_unconscious) { return None; }
    let row = s.meta.iter().find(|r| r[0] == "WINDOW")?;
    Some(format!("MOVE\t{}\t{}\t{}\t{}\t{}\t{}\tH", s.ids[s.actor], m.pos.x, m.pos.y, m.facing, row.get(4)?, row.get(2)?))
}

fn movement(s: &Snap, chosen: Option<Chosen>) -> R<String> {
    if let Some(stays) = stalled_window(s) { return Ok(stays); }
    let (mut state, loser) = movement_state(s)?;
    sheet_offers(s, &mut state, &[s.actor])?;
    if !mek_enemy(s) {
        return move_line(s, s.actor, contact_move(s, &state, None)?, true);
    }
    let (role, seed) = (role(&s.policy)?, required_seed(s)?);
    let (i, mv) = match chosen {
        Some(c) if c.turn == (state.order.clone(), state.focus, loser, seed) => (c.unit, c.movement),
        _ => {
            watch_move(s, &state, loser, seed, None);
            super::bot_turn::try_move(&state, loser, seed, role)?
        }
    };
    // The host can commit a different legal actor after fallback or a
    // restart. An ACT path is valid only for its own Mek. Replan with the
    // same board, slots and policy, narrowing this seat to the named actor.
    let (i, mv) = if i != s.actor && !s.six.is_empty() && state.own().contains(&s.actor)
        && !state.mechs[s.actor].ally && !state.mechs[s.actor].mid_move() {
        use bot_sim::alternating_turns::{in_seat, seat_given, set_seat};
        let old = seat_given().then(|| in_seat((0..state.mechs.len()).collect())
            .into_iter().fold(0u64, |mask, k| mask | (1u64 << k)));
        set_seat(Some(1u64 << s.actor));
        let replanned = super::bot_turn::try_move(&state, loser, seed, role);
        set_seat(old);
        replanned?
    } else { (i, mv) };
    let mv = if i == s.actor && !s.contacts.is_empty() { contact_move(s, &state, Some(mv))? } else { mv };
    let mv = if i == s.actor && s.meta.iter().any(|r| r[0] == "BAESCORT1") {
        escort::weigh(s, &state, mv)
    } else { mv };
    move_line(s, i, mv, true)
}

fn move_line(s: &Snap, i: usize, mv: MoveCandidate, log: bool) -> R<String> {
    if i != s.actor {
        return Err("MOVE names another unit than the bot chose".into());
    }
    let mut paths = routes(&s.b, &s.units, i, &mv);
    if let Some((kind, target)) = mv.run_path.attack() {
        let target = s.ids.get(target).ok_or("unknown target of a charge or DFA")?;
        let suffix = match kind {
            1 => format!("C{target}"),
            2 => format!("D{target}"),
            _ => return Err("neither a charge nor a DFA".into()),
        };
        paths = paths.into_iter().map(|path| {
            if path == "H" { suffix.clone() } else { path + &suffix }
        }).collect();
    }
    if paths.is_empty() {
        return Err(format!("no route for {mv:?}"));
    }
    let reply = format!(
        "MOVE\t{}\t{}\t{}\t{}\t{}\t{}{}\t{}",
        s.ids[i], mv.dest.x, mv.dest.y, mv.facing, mv.mp_spent,
        // MegaMek keeps the declared run of a unit that then stands still.
        if s.units[i].run_only && mv.mp_spent == 0 { 0 } else { mv.mode as u8 },
        if mv.boost == 0 { String::new() } else { format!(":{}", mv.boost) }, paths.join("|")
    );
    if log && env::var_os("BOT_MOVE_LOG").as_deref() == Some(std::ffi::OsStr::new("1")) {
        eprintln!("MOVE-LOG\t{}\t{}\t{}\t{}\t{:?}", s.ids[i], required_seed(s)?, mv.key(),
                  mv.entered_water, mv.run_path.attack());
    }
    if s.six.is_empty() { Ok(reply) } else { Ok(reply + &wire6_move(s, i, &mv)?) }
}

fn activation(s: &Snap, asked: Option<Vec<u8>>) -> R<String> {
    let (mut state, loser) = movement_state(s)?;
    if s.targets.is_some() { sheet_offers(s, &mut state, &turn_pool(s)?.ok_or("missing ACT pool")?)?; }
    if !mek_enemy(s) {
        let mut best = None;
        for actor in turn_pool(s)?.ok_or("missing ACT pool")? {
            let mut request = s.clone();
            request.actor = actor;
            let movement = contact_move(&request, &state, None)?;
            let score = contact_score(&request, &movement, None, loss_weight(&request));
            if best.as_ref().is_none_or(|&(previous, _)| score < previous) {
                best = Some((score, actor));
            }
        }
        return Ok(format!("ACT\t{}", s.ids[best.ok_or("empty ACT pool")?.1]));
    }
    let (role, seed) = (role(&s.policy)?, required_seed(s)?);
    if let Some(row) = s.meta.iter().find(|r| r[0] == "WAITS") {
        let goes = match &row[1..] {
            [id] => super::bot_turn::goes_first(&state, actor_index(&s.ids, id)?, loser, seed, role)?,
            _ => super::bot_turn::waits(others_first(s, &state, row)?, loser, seed, role)?,
        };
        if goes {
            return Ok(format!("WAIT\t{}", row[1]));
        }
    }
    let i = if let (true, Some(asked)) = (super::bot_turn::searches(role), asked) {
        watch_move(s, &state, loser, seed, Some(&asked));
        let (unit, movement) = super::bot_turn::try_move(&state, loser, seed, role)?;
        *CHOSEN.lock().unwrap() = Some(Chosen { asked, turn: (state.order.clone(), state.focus, loser, seed), unit, movement });
        unit
    } else {
        super::bot_turn::try_activate(&state, loser, role, seed)?
    };
    if !state.order.contains(&i) || state.mechs[i].team != state.mechs[s.actor].team {
        return Err("ACT choice outside the eligible pool".into());
    }
    Ok(format!("ACT\t{}", s.ids[i]))
}

/// Where a unit is placed on the map. PLACE id kind hexes: a unit still to be placed, its kind of zone and one bit for each hex,
/// row by row, four to a digit. POOL: the units that may take this turn. SIDE: 1 if the bot's team has the higher number.
fn deployment(s: &Snap) -> R<String> {
    use super::deploy::{choose, Table, Zone};
    if s.meta.iter().any(|r| matches!(r[0].as_str(), "MOVECTX" | "WINDOW" | "CHARGE" | "DECL" | "PDECL" | "PHASE" | "PENDING")) {
        return Err("unexpected deployment metadata".into());
    }
    let [_, side] = unique_meta(s, "SIDE")? else { return Err("SIDE fields".into()) };
    let side = u8::from(flag(side)?);
    let (n, w) = (s.units.len(), s.b.width as usize);
    let mut t = Table { board: absolute_board(s, side), mechs: s.units.clone(), placed: s.units.iter().map(|m| m.alive && m.walk_on == 0).collect(),
        zones: vec![vec![]; n], kinds: vec![Zone::Other; n], turns: vec![0], may: None };
    for r in s.meta.iter().filter(|r| r[0] == "PLACE") {
        let i = actor_index(&s.ids, &r[1])?;
        t.placed[i] = false;
        t.kinds[i] = match r[2].as_str() { "0" => Zone::Any, "1" => Zone::Frame, "2" => Zone::Other, _ => return Err("PLACE kind".into()) };
        if r[3].len() != s.b.hexes.len().div_ceil(4) { return Err("PLACE hexes".into()); }
        for (k, c) in r[3].chars().enumerate() {
            let bits = c.to_digit(16).ok_or("PLACE hexes")?;
            for j in (0..4).filter(|j| bits >> (3 - j) & 1 != 0) {
                let at = k * 4 + j;
                if at >= s.b.hexes.len() { return Err("PLACE hexes".into()); }
                if !s.b.hexes[at].impassable {
                    t.zones[i].push(Coord::new((at % w) as i16, (at / w) as i16));
                }
            }
        }
    }
    let pool = unique_meta(s, "POOL")?[1..].iter().map(|id| actor_index(&s.ids, id)).collect::<R<Vec<_>>>()?;
    if pool.is_empty() || pool.iter().any(|&i| t.placed[i] || s.units[i].team != 0) { return Err("POOL of a deployment".into()); }
    for r in s.meta.iter().filter(|r| r[0] == "SLOTS") {
        for x in &r[1..] { t.turns.push(u8::from(flag(x)?)); }
    }
    t.may = Some(pool);
    for m in &mut t.mechs { m.team ^= side; }
    for x in &mut t.turns { *x ^= side; }
    if !mek_enemy(s) {
        let targets: Vec<_> = s.contacts.iter().filter(|c| c.enemy).filter_map(|c| c.position).collect();
        let centre = Coord::new(s.b.width / 2, s.b.height / 2);
        let at = t.zones[s.actor].iter().filter(|&&p| !t.placed.iter().enumerate().any(|(i, &on)| on && t.mechs[i].pos == p))
            .min_by_key(|&&p| (targets.iter().map(|&target| p.distance(target)).min(), p.distance(centre)))
            .ok_or("no deployment site")?;
        let target = targets.into_iter().min_by_key(|&p| p.distance(*at));
        return Ok(format!("DEPLOY\t{}\t{}\t{}\t{}", s.ids[s.actor], at.x, at.y, target.map_or(0, |p| at.direction_to(p))));
    }
    let place = choose(&t, required_seed(s)? ^ (s.round as u64) << 32 ^ (t.turns.len() as u64) << 40)?.place;
    Ok(format!("DEPLOY\t{}\t{}\t{}\t{}", s.ids[place.unit], place.hex.x, place.hex.y, place.facing))
}

/// MegaMek's equipment number of each weapon of unit `k`.
fn weapon_map(s: &Snap, k: usize) -> R<Vec<Option<u32>>> {
    let a = &s.units[k];
    let mut map: Vec<Option<u32>> = vec![None; a.num_weapons as usize];
    for row in s.meta.iter().filter(|r| r[0] == "WEAPON") {
        let (eq, loc, slot, owner) = match &row[..] {
            [_, eq, loc, slot] => (eq, loc, slot, s.actor),
            [_, eq, loc, slot, id] => {
                let id: i32 = number(id)?;
                (eq, loc, slot, s.ids.iter().position(|&v| v == id).ok_or("WEAPON unit")?)
            }
            _ => return Err("WEAPON row".into()),
        };
        if owner != k {
            continue;
        }
        let (eq, loc, slot): (u32, usize, usize) = (number(eq)?, number(loc)?, number(slot)?);
        if loc >= 8 || slot >= 12 {
            return Err("weapon slot".into());
        }
        if let CritSlot::Weapon(w) = a.crits[loc][slot] {
            let w = w as usize;
            if w < map.len() && map[w].is_none() && a.weapons[w].loc as usize == loc {
                map[w] = Some(eq);
            }
        }
    }
    Ok(map)
}

/// The POOL row of a FIRE or PHYS request, ascending.
fn turn_pool(s: &Snap) -> R<Option<Vec<usize>>> {
    let Some(row) = s.meta.iter().find(|r| r[0] == "POOL") else { return Ok(None) };
    let mut pool = vec![];
    for id in &row[1..] {
        let id: i32 = number(id)?;
        let k = s.ids.iter().position(|&v| v == id).ok_or("missing candidate")?;
        if s.units[k].team != 0 || !s.units[k].alive || pool.contains(&k) {
            return Err("ineligible candidate".into());
        }
        pool.push(k);
    }
    if pool.is_empty() {
        return Err("empty pool".into());
    }
    pool.sort_unstable();
    Ok(Some(pool))
}

// Restore public commitments on the real board once the planner's masked views are discarded.
fn read_items(s: &mut Snap) -> R<()> {
    use bot_sim::mech::MeleeWeapon;
    let mut seen = HashSet::new();
    // The bins come first: the guns are loaded from them.
    for row in s.meta.iter().filter(|r| r[0] == "ROUNDS") {
        let [_, id, bins] = row.as_slice() else { return Err("ROUNDS fields".into()) };
        let m = &mut s.units[actor_index(&s.ids, id)?];
        for bin in bins.split(',') {
            let (key, load) = bin.rsplit_once(':').ok_or("ROUNDS bin")?;
            let CritSlot::Ammo(b) = crit_at(m, key)? else { return Err("ROUNDS of no bin".into()) };
            if !m.set_rounds(b as usize, number(load)?) {
                return Err("ROUNDS of another weapon".into());
            }
        }
        m.settle_loads();
    }
    let mut limbs = vec![];
    for row in &s.meta {
        match row[0].as_str() {
            "HELD" => {
                let [_, id, kind] = row.as_slice() else { return Err("HELD fields".into()) };
                let i = actor_index(&s.ids, id)?;
                if !seen.insert(i) || s.units[i].melee_weapon[bot_sim::mech::HELD] != MeleeWeapon::None {
                    return Err("duplicate or occupied HELD".into());
                }
                s.units[i].melee_weapon[bot_sim::mech::HELD] = match kind.as_str() {
                    "TREE" => MeleeWeapon::TreeClub,
                    "CLUB" => MeleeWeapon::Club,
                    _ => return Err("HELD kind".into()),
                };
            }
            "RUNONLY" => {
                let [_, id] = row.as_slice() else { return Err("RUNONLY fields".into()) };
                let m = &mut s.units[actor_index(&s.ids, id)?];
                if m.moved_this_turn || m.mwin.is_some() {
                    return Err("RUNONLY of a unit that moved".into());
                }
                m.run_only = true;
            }
            "LOAD" => {
                let [_, id, guns] = row.as_slice() else { return Err("LOAD fields".into()) };
                let i = actor_index(&s.ids, id)?;
                for gun in guns.split(',') {
                    let (key, load) = gun.rsplit_once(':').ok_or("LOAD gun")?;
                    let w = weapon_at(&s.units[i], key)?;
                    if !s.units[i].set_load(w, number(load)?) {
                        return Err("LOAD of another weapon".into());
                    }
                }
            }
            "RUBBLE" | "SWAMP" | "SAND" | "MUD" | "LOW" | "PIT" | "IMPASSABLE" | "ACID" | "SNOW" => {
                let [kind, x, y] = row.as_slice() else { return Err("ground fields".into()) };
                let hex = Coord::new(number(x)?, number(y)?);
                if !s.b.in_bounds(hex) { return Err("ground bounds".into()); }
                let h = s.b.get_mut(hex);
                *match kind.as_str() {
                    "RUBBLE" => &mut h.rubble,
                    "SWAMP" => &mut h.swamp,
                    "SAND" => &mut h.sand,
                    "MUD" => &mut h.mud,
                    "LOW" => &mut h.low,
                    "ACID" => &mut h.acid,
                    "IMPASSABLE" => &mut h.impassable,
                    "SNOW" => &mut h.snow,
                    _ => &mut h.pit,
                } = true;
            }
            "MAGMA" => {
                let [_, x, y, level] = row.as_slice() else { return Err("MAGMA fields".into()) };
                let (hex, level) = (Coord::new(number(x)?, number(y)?), number::<u8>(level)?);
                if !s.b.in_bounds(hex) || !(1..=2).contains(&level) { return Err("MAGMA bounds".into()); }
                s.b.get_mut(hex).magma = level;
            }
            "RAPIDS" => {
                let [_, x, y, level] = row.as_slice() else { return Err("RAPIDS fields".into()) };
                let (hex, level) = (Coord::new(number(x)?, number(y)?), number::<u8>(level)?);
                if !s.b.in_bounds(hex) || !(1..=2).contains(&level) { return Err("RAPIDS bounds".into()); }
                s.b.get_mut(hex).rapids = level;
            }
            "OPTIONS" => {
                let [_, option] = row.as_slice() else { return Err("OPTIONS fields".into()) };
                if option != "floating_crits" { return Err("unknown game option".into()); }
                s.b.floating_crits = true;
            }
            "WEATHER" => {
                // Attack modifiers of energy, ballistic, missile and other weapons, piloting modifier, heat taken off, 1 for rain.
                let [_, energy, ballistic, missile, other, balance, cooling, rain, extra @ ..] = row.as_slice() else { return Err("WEATHER fields".into()) };
                let mut weather = bot_sim::mech::Weather {
                    shots: [number(energy)?, number(ballistic)?, number(missile)?, number(other)?],
                    balance: number(balance)?,
                    cooling: number(cooling)?,
                    ..s.units.first().map_or(Default::default(), |m| m.weather)
                };
                if weather.shots.iter().chain([&weather.balance]).any(|n| !(0..=20).contains(n)) { return Err("WEATHER bounds".into()); }
                bot_sim::core_weather::read(&mut weather, &mut s.b, extra)?;
                s.units.iter_mut().for_each(|m| m.weather = weather);
                if flag(rain)? { s.b.hexes.iter_mut().for_each(|h| h.rain = true); }
            }
            "GRAVITY" => {
                // Tenths of a G above Terran standard (Core p.121).
                let [_, tenths] = row.as_slice() else { return Err("GRAVITY fields".into()) };
                let tenths: i8 = number(tenths)?;
                if tenths < -9 || tenths == 0 { return Err("GRAVITY bounds".into()); }
                s.units.iter_mut().for_each(|m| m.weather.gravity = tenths);
            }
            "LOWVIS" => {
                let [_, id, seen] = row.as_slice() else { return Err("LOWVIS fields".into()) };
                let i = actor_index(&s.ids, id)?;
                s.units[i].obscured = 1 + u8::from(flag(seen)?);
            }
            "STUCK" => {
                // 1 stuck in magma, 2 stuck again once it stands up, 3 both
                let [_, id, how] = row.as_slice() else { return Err("STUCK fields".into()) };
                let i = actor_index(&s.ids, id)?;
                let how: u8 = number(how)?;
                (s.units[i].stuck, s.units[i].held_prone) = (how & 1 != 0, how & 2 != 0);
            }
            "WARM" => {
                // Heat from outside so far this turn: fire and hits, and magma
                let [_, id, outside, magma] = row.as_slice() else { return Err("WARM fields".into()) };
                let i = actor_index(&s.ids, id)?;
                (s.units[i].outside_heat, s.units[i].magma_heat) = (number(outside)?, number(magma)?);
            }
            "TAGGED" => {
                // A hit with TAG in the phase before this one.
                let [_, id, target] = row.as_slice() else { return Err("TAGGED fields".into()) };
                let (i, t) = (actor_index(&s.ids, id)?, actor_index(&s.ids, target)?);
                s.units[i].tagged = Some(t);
            }
            "ACHIT" => {
                // The first critical hit on a one-slot autocannon (Core p.183). MegaMek leaves its slot undamaged, so the
                // slots of the UNIT row do not show it.
                let [_, id, loc, slot] = row.as_slice() else { return Err("ACHIT fields".into()) };
                let m = &mut s.units[actor_index(&s.ids, id)?];
                let w = weapon_at(m, &format!("{loc}:{slot}"))?;
                let w = &mut m.weapons[w];
                if !w.wtype.is_autocannon() || w.wtype.spec().crit_slots != 1 { return Err("ACHIT weapon".into()); }
                w.ac_damaged = true;
            }
            "LIMBS" => {
                // Severed limbs in a hex. MegaMek keeps their number, not whose they were, and any unit may pick up any of
                // them. So each goes to a limb that is gone, no matter which.
                let [_, x, y, count] = row.as_slice() else { return Err("LIMBS fields".into()) };
                let hex = Coord::new(number(x)?, number(y)?);
                if !s.b.in_bounds(hex) { return Err("LIMBS bounds".into()); }
                limbs.extend(std::iter::repeat_n(hex, usize::from(number::<u8>(count)?)));
            }
            _ => {}
        }
    }
    // The board of a junkyard has more of them than the units have limbs: the nearest count, the rest is out of reach for now.
    if limbs.len() > 4 * s.units.len() {
        limbs.sort_by_key(|&h| s.units.iter().filter(|m| m.alive).map(|m| m.pos.distance(h)).min().unwrap_or(0));
        limbs.truncate(4 * s.units.len());
    }
    for hex in limbs {
        let free = |gone: bool| (0..s.units.len()).flat_map(|i| (0..4).map(move |k| (i, k)))
            .find(|&(i, k)| s.units[i].limbs_left[k].is_none() && (!gone || s.units[i].internal[LOC_LA + k] == 0));
        let (i, k) = free(true).or_else(|| free(false)).ok_or("more severed limbs than units have")?;
        s.units[i].limbs_left[k] = Some(hex);
    }
    Ok(())
}

fn actor_index(ids: &[i32], text: &str) -> R<usize> {
    let id: i32 = number(text)?;
    ids.iter().position(|&v| v == id).ok_or("unknown unit id".into())
}

fn finish_fire_line(s: &Snap, i: usize, d: &WeaponDeclaration, map: &[Option<u32>], mut reply: String) -> R<String> {
    use bot_sim::{alternating_turns, equipment_rules, mech::MeleeWeapon};
    let id = s.ids[i];
    if bot_sim::standalone_spot::enabled() && reply.starts_with("PASS\t") {
        if let Some((_, bot_sim::target6::Target::Unit(t))) = alternating_turns::spot_orders().into_iter().find(|&(actor,_)|actor == i) {
            return Ok(format!("SPOT1\t{id}\t{}",s.ids[t]));
        }
    }
    let finders = alternating_turns::club_finders();
    if named_spotter(d).is_some_and(|k| finders.contains(&k)) { return Err("a unit cannot both spot and pick up a club".into()); }
    if finders.contains(&i) {
        if bot_sim::spotter_plan::bound(&s.b,&s.units,i,&alternating_turns::declared()) {
            return Err("a unit cannot both spot and pick up a club".into());
        }
        let m = &s.units[i];
        let source = match equipment_rules::findable_club(&s.b, m) {
            _ if equipment_rules::limb_in_hex(&s.units, m.pos).is_some() => "LIMB",
            Some(MeleeWeapon::Club) => "GIRDER",
            Some(MeleeWeapon::TreeClub) => "TREE",
            _ => return Err("missing club source".into()),
        };
        return Ok(format!("FIND\t{id}\t{source}"));
    }
    for a in alternating_turns::hex_attacks().iter().filter(|a| a.attacker == i) {
        let eq = map.get(a.w_idx).copied().flatten().ok_or("MegaMek gave no equipment number for a flamer")?;
        let twist=if bot_sim::area6::armed(&s.units[i]) {d.torso_twist} else {a.twist};
        if reply.starts_with("PASS\t") {
            reply = format!("FIRE\t{id}\t{}\t-1\t-", twist);
        }
        reply += &format!("\tXHEX\t{eq}:{}:{}:{}:{}", a.hex.x, a.hex.y, u8::from(a.secondary), twist);
        // A shot at a structure gets its kind and its spotter in `wire6_fire`.
        let ground = a.x6().kind == bot_sim::bldfire6::AT_GROUND;
        if a.x6.clear_mines { reply.push_str(":4"); }
        else if bot_sim::mines6::order(&s.units[i],a) { reply.push_str(":5"); }
        else if ground && (a.x6().ignite || a.x6().spotter!=0 || bot_sim::area6::cannon(s.units[i].weapons[a.w_idx].wtype)) {
            reply += if a.x6().ignite {":2"} else {":0"};
        }
        if a.x6().spotter != 0 {
            let k = usize::from(a.x6().spotter-1);
            if finders.contains(&k) { return Err("hex spotter picked up a club".into()); }
            if ground { reply += &format!(":I:{}", s.ids.get(k).ok_or("unknown hex spotter")?); }
        }
    }
    wire6_fire(s, i, d, map, reply)
}

// Request decoder: rejects lossy encodings; the simulator validates history and state.
use bot_sim::phase_history::{self, Finder, PublicHistory, PublicPhase};

struct Captured {
    phase: PublicPhase,
    ids: Vec<u32>,
    shots: Vec<WeaponDeclaration>,
    own: Vec<WeaponDeclaration>,
    own_hex: Vec<(usize, usize, u8)>,
    hex: Vec<bot_sim::fire_smoke::HexAttack>,
    finders: Vec<Finder>,
    standalone: Vec<bot_sim::target6::SpotOrder>,
}

impl Captured {
    fn public(&self) -> PublicHistory<'_> {
        PublicHistory { phase: self.phase, actor_ids: &self.ids, shots: &self.shots, hex: &self.hex,
                        finders: &self.finders, standalone: &self.standalone }
    }
}

fn crit_at(m: &Mech, key: &str) -> R<CritSlot> {
    let (loc, slot) = key.split_once(':').ok_or("expected location:slot")?;
    let (l, k): (usize, usize) = (number(loc)?, number(slot)?);
    if l >= 8 || k >= 12 || key != format!("{l}:{k}") { return Err("bad mount coordinates".into()); }
    Ok(m.crits[l][k])
}

fn weapon_at(m: &Mech, key: &str) -> R<usize> {
    match crit_at(m, key)? {
        CritSlot::Weapon(w) if w < m.num_weapons => Ok(w as usize),
        _ => Err("not a weapon mount".into()),
    }
}

fn unique_meta<'a>(s: &'a Snap, kind: &str) -> R<&'a [String]> {
    let mut matches = s.meta.iter().filter(|r| r[0] == kind);
    let row = matches.next().ok_or_else(||format!("missing {kind}"))?;
    if matches.next().is_some() { return Err(format!("repeated {kind}")); }
    Ok(row)
}

fn capture(s: &Snap) -> R<Captured> {
    let [_, session, round, observer, loser] = unique_meta(s, "PHASE")? else { return Err("PHASE fields".into()) };
    let [_, used0, used1] = unique_meta(s, "USED")? else { return Err("USED fields".into()) };
    let mut phase = PublicPhase {session: number(session)?, round: number(round)?, observer: number(observer)?,
                             loser: number(loser)?, used: [number(used0)?, number(used1)?], dealt: dealt(s)?};
    if s.kind != "FIRE" || phase.session == 0 || phase.observer > 1 || phase.loser > 1
        || s.round < 1 || phase.round != s.round as u32 || s.units.len() > bot_sim::mech::MOST_UNITS || s.ids.iter().any(|&id| id < 0)
        || s.meta.iter().any(|r| matches!(r[0].as_str(), "WINDOW" | "SLOTS" | "PHYSICAL")) {
        return Err("invalid FIRE context".into());
    }
    if bot_sim::alternating_turns::blind::on() {
        if phase.dealt.is_some() || phase.used[1-phase.observer as usize] != 0 {
            return Err("foreign blind firing history".into());
        }
        let mut ms = s.units.clone();
        for m in &mut ms { m.team ^= phase.observer; }
        phase.dealt = bot_sim::alternating_turns::blind::schedule(&ms, phase.observer);
    }
    let actor = |id: &str| actor_index(&s.ids, id);
    let pool = turn_pool(s)?.ok_or("missing POOL")?;
    unique_meta(s, "POOL")?;
    if !pool.contains(&s.actor) {return Err("the unit is not in POOL".into());}
    let mut equipment = HashSet::new();
    let mut weapons = HashSet::new();
    let mut hex = vec![];
    let mut finders = vec![];
    let mut standalone = vec![];
    let mut own_bins = vec![];
    let mut never_fired = HashSet::new();
    let mut bins = HashSet::new();
    let mut shots = vec![];
    for row in &s.meta {
        match row[0].as_str() {
            "WEAPON" => {
                let [_, eq, l, k, id] = row.as_slice() else {return Err("WEAPON fields".into())};
                let i = actor(id)?;
                let w = weapon_at(&s.units[i], &format!("{l}:{k}"))?;
                if !pool.contains(&i) || !equipment.insert((i, number::<u32>(eq)?)) || !weapons.insert((i,w)) {
                    return Err("duplicate or unavailable WEAPON".into());
                }
            }
            "DECL" => {
                let [_, id, twist, t1, w1, t2, w2, single, aim, spot] = row.as_slice() else {return Err("DECL fields".into())};
                let i = actor(id)?;
                let m = &s.units[i];
                let mut d = WeaponDeclaration::hold(i);
                d.torso_twist = number(twist)?;
                let mut arms = [vec![], vec![]];
                let secondary = t2.strip_prefix("T1:").unwrap_or(t2);
                let targets: Vec<_> = secondary.split(',').collect();
                let lists: Vec<_> = w2.split(';').collect();
                if targets.len() != lists.len() || targets.len() > 1 && (!t2.starts_with("T1:") || targets.contains(&"-1")) {
                    return Err("invalid extended targets".into());
                }
                for (n, (target, ws)) in std::iter::once((t1.as_str(),w1.as_str())).chain(targets.into_iter().zip(lists)).enumerate() {
                    if (target == "-1") != (ws == "-") { return Err("unpaired target and weapon list".into()); }
                    if target == "-1" {continue;}
                    let t = actor(target)?;
                    if n == 1 && (d.weapon_mask == 0 || d.target_idx == t) { return Err("invalid split".into()); }
                    let mut mask = 0u32;
                    for key in ws.split(',') {
                        let w = weapon_at(m, key)?;
                        if !weapons.insert((i,w)) { return Err("repeated declared mount".into()); }
                        mask |= 1 << w;
                        if n >= 2 {
                            if n >= bot_sim::mech::MAX_WEAPONS { return Err("too many targets".into()); }
                            d.set_extra(w,n,t);
                        }
                        if m.weapons[w].arm().is_some() { arms[n.min(1)].push(w); }
                    }
                    if n == 0 { d.target_idx = t; d.weapon_mask = mask; }
                    else { d.secondary_target_idx.get_or_insert(t); d.secondary_weapon_mask |= mask; }
                }
                let fired = d.weapon_mask | d.secondary_weapon_mask;
                if single != "-" {
                    for key in single.split(',') {
                        let bit = 1 << weapon_at(m, key)?;
                        if fired & bit == 0 || d.single_mask & bit != 0 {return Err("invalid SINGLE".into());}
                        d.single_mask |= bit;
                    }
                }
                if aim != "-" {
                    for value in aim.split(',') {
                        let (key, target_loc) = value.rsplit_once(':').ok_or("AIM fields")?;
                        let w = weapon_at(m, key)?;
                        let l: u8 = number(target_loc)?;
                        if fired & (1 << w) == 0 || d.aim[w] != bot_sim::combat::AIM_NONE || l >= 8 {
                            return Err("invalid AIM".into());
                        }
                        d.aim[w] = l;
                    }
                }
                if spot != "-1" {
                    let k = actor(spot)?;
                    if k == i || fired == 0 && !s.six.iter().any(|r| r[0] == "XHEX" && r.len() >= 6
                        && &r[1] == id && r[4] == "I" && &r[5] == spot) {return Err("orphan spotter".into());}
                    set_named_spotter(&mut d, Some(k));
                    if named_spotter(&d) != Some(k) {return Err("unencodable spotter".into());}
                }
                if pool.contains(&i) {return Err("POOL contains prior shooter".into());}
                if arms.iter().any(|v| v.is_empty()) {
                    let lost = phase_history::prone_arm_losses(m, &arms.concat());
                    if let Some(kept) = (lost != 0).then(|| phase_history::without_losses(&s.b, &s.units, d, lost)).flatten() {
                        never_fired.extend(arms.concat().into_iter().filter(|w| lost >> w & 1 == 1).map(|w| (i, w)));
                        d = kept;
                    }
                }
                shots.push(d);
            }
            "XHEX" => {
                let [_, id, key, x, y, secondary, twist] = row.as_slice() else {return Err("XHEX fields".into())};
                let i = actor(id)?;
                let w = weapon_at(&s.units[i], key)?;
                if !weapons.insert((i,w)) {return Err("duplicate flamer".into());}
                hex.push(bot_sim::fire_smoke::HexAttack {attacker:i, w_idx:w,
                    hex: Coord::new(number(x)?,number(y)?), secondary:flag(secondary)?, twist:number(twist)?, x6: Default::default()});
            }
            "XFIND" => {
                let [_, id, kind] = row.as_slice() else {return Err("XFIND fields".into())};
                finders.push(match kind.as_str() {
                    "TREE" => Finder::Tree(actor(id)?),
                    "LIMB" => Finder::Limb(actor(id)?),
                    "GIRDER" => Finder::Girder(actor(id)?),
                    _ => return Err("only trees, limbs and girders are supported as clubs".into()),
                });
            }
            "XSPOT" => {
                // A unit that spots by an order of its own; target -1 is not a unit.
                use bot_sim::target6::Target;
                let (id,target) = match row.as_slice() {
                    [_, id, t] if t=="-1" => (id,Target::Unknown),
                    [_, id, t] => (id,Target::Unit(actor(t)?)),
                    [_, id, h, kind, x, y] if h=="H" => {
                        let p=Coord::new(number(x)?,number(y)?);
                        if !s.b.in_bounds(p) {return Err("off-board hex spot".into());}
                        (id,match kind.as_str() {
                            "clear"=>Target::Clear(p),"ignite"=>Target::Ignite(p),"structure"=>Target::Structure(p),
                            _=>return Err("unsupported spot target".into()),
                        })
                    }
                    _=>return Err("XSPOT fields".into()),
                };
                standalone.push((actor(id)?,target));
            }
            "OWNBIN" => {
                let [_, id, key, bin] = row.as_slice() else {return Err("OWNBIN fields".into())};
                let i = actor(id)?;
                let m = &s.units[i];
                if m.team != 0 {return Err("foreign private order".into());}
                let w = weapon_at(m, key)?;
                let CritSlot::Ammo(b) = crit_at(m, bin)? else {return Err("invalid ammo slot".into())};
                if b >= m.num_ammo || !bins.insert((i,w)) {return Err("bad or duplicate own bin".into());}
                own_bins.push((i,w,b));
            }
            _ => {}
        }
    }
    wire6_declared(s, &mut shots, &mut hex)?;
    // A public action can outlive all its projected mounts. Empty enemy packets
    // have no actor in BotWire: never recover one from USED, POSE or done flags.
    let mixed = s.meta.iter().any(|r| r[0] == "MIXED_GAME");
    let mut visible = HashSet::new();
    for row in s.meta.iter().filter(|r| r[0] == "XACT1") {
        let i = actor(row.get(1).ok_or("missing public actor")?)?;
        let d = shots.iter_mut().find(|d| d.attacker_idx == i).ok_or("public action without DECL")?;
        if !visible.insert(i) { return Err("duplicate public action".into()); }
        match row.as_slice() {
            [_, _] if s.units[i].team == 1 && !bot_sim::alternating_turns::blind::on()
                && *d == WeaponDeclaration::hold(i) => d.x6_mut().public_action = true,
            // An Arrow IV launched at a hex stands in IVNOW, not in DECL. It marks the turn by itself.
            [_, _] if s.units[i].team == 1 && !bot_sim::alternating_turns::blind::on() && d.x6().launches != 0 => {
                let mut bare = *d;
                bare.x6_mut().launches = 0;
                if bare != WeaponDeclaration::hold(i) { return Err("invalid public action".into()); }
            }
            [_, _, kind] if mixed && kind == "FIRE" && s.units[i].team == 0
                && d.weapon_mask | d.secondary_weapon_mask == 0 => d.x6_mut().outside_attack = true,
            [_, _, source, target, cost] if mixed => {
                let source = number::<i32>(source)?;
                let t = actor(target)?;
                if source < 0 || s.ids.contains(&source) || named_spotter(d).is_some()
                    || !d.groups(&s.units).iter().any(|g| g.0 == t) {
                    return Err("invalid public spotter".into());
                }
                let mut x = d.x6_mut();
                x.outside_target = (t + 1) as u8;
                x.outside_mod = number(cost)?;
            }
            _ => return Err("invalid public action".into()),
        }
    }
    // rc2 mixed frames predate XACT1. In alternating fire Sides.holds
    // supplied only friendly passes. A named enemy DECL in these paired
    // snapshots came from a public action, even if its spotter was filtered.
    if mixed && phase.dealt.is_some() && !bot_sim::alternating_turns::blind::on() {
        for d in &mut shots {
            let i = d.attacker_idx;
            if s.units[i].team == 1 && *d == WeaponDeclaration::hold(i)
                && !hex.iter().any(|h| h.attacker == i) && !standalone.iter().any(|s| s.0 == i)
                && !s.meta.iter().any(|r| r[0] == "XFIND" && r[1] == s.ids[i].to_string()) {
                d.x6_mut().public_action = true;
            }
        }
    }
    let mut own: Vec<_> = shots.iter().copied().filter(|d| s.units[d.attacker_idx].team == 0).collect();
    let mut own_hex = vec![];
    for (i,w,b) in own_bins {
        if never_fired.contains(&(i,w)) {continue;}
        if hex.iter().any(|h| h.attacker == i && h.w_idx == w) {
            own_hex.push((i,w,b));
            continue;
        }
        own.iter_mut().find(|d| d.attacker_idx == i).ok_or("missing own declaration")?.bin[w] = b;
    }
    Ok(Captured {phase, ids:s.ids.iter().map(|&id|id as u32).collect(), shots, own, own_hex, hex, finders, standalone})
}

fn fire_alt(s: &Snap, pool: Vec<usize>, rd: &mut dyn io::BufRead, phase: Option<&str>) -> R<String> {
    let now = parse(rd)?;
    if !s.six.iter().filter(|r| matches!(r[0].as_str(),"IV6"|"IVNOW"|"IVSPOT"|"IVLOCK1"|"IVHEX1")).eq(now.six.iter().filter(|r| matches!(r[0].as_str(),"IV6"|"IVNOW"|"IVSPOT"|"IVLOCK1"|"IVHEX1"))) {
        return Err("changed Arrow IV flight history".into());
    }
    let current = capture(&now)?;
    let p = current.phase;
    let header = format!("{},{},{},{},{},{}",p.session,p.round,p.observer,p.loser,p.used[0],p.used[1]);
    if phase != Some(header.as_str())
        || s.actor != now.actor || s.policy != now.policy || s.meta != now.meta || s.limit != now.limit || s.victory_rows != now.victory_rows {
        return Err("changed client view".into());
    }
    let absolute = |r: &Snap| {
        let mut mechs = r.units.clone();
        for m in &mut mechs {m.team ^= p.observer;}
        mechs
    };
    let expected = phase_history::bind_public(&now.b, &absolute(&now), current.public())?;
    let supplied = capture(s)?;
    let mut mechs = absolute(s);
    let prefix = phase_history::import_public(&s.b, &mut mechs, &expected, supplied.public())?;
    if supplied.own != current.own || supplied.own_hex != current.own_hex {return Err("changed own records".into());}
    let prefix = phase_history::restore_own_bins_with_hex(&prefix, &mechs, &current.own, &current.own_hex)?;
    let prefix = if s.six.iter().any(|r| matches!(r[0].as_str(),"IV6"|"IVNOW")) {
        use bot_sim::arrow6::wire::{read, Audience};
        prefix.with_flights(read(&s.six, p.round, &s.ids, &mechs, &s.b, Audience::Side(p.observer))?)
    } else { prefix };
    let prefix = prefix.with_arrow_spots(arrow_spots6(s)?);
    let team = prefix.observer();
    let turns = bot_sim::alternating_turns::fire_turns_as(p.dealt,&mechs,p.loser);
    if turns.get(prefix.turns_used().iter().sum::<usize>()) != Some(&team) {
        return Err("not observer's turn".into());
    }
    // Reject a changed order of the published pool before planning.
    if s.meta.iter().any(|r| matches!(r[0].as_str(), "MOVECTX" | "EXCLUDE")) {
        return Err("unsupported context or retry".into());
    }
    let current_pool = bot_sim::alternating_turns::in_seat(bot_sim::alternating_turns::fire_pool(&mechs,team,prefix.declared()));
    if pool != current_pool {
        let ids = |p: &[usize]| p.iter().map(|&i| s.ids[i].to_string()).collect::<Vec<_>>().join(",");
        return Err(format!("inconsistent shooting pool: sent {}, expected {}", ids(&pool), ids(&current_pool)).into());
    }
    let mut f = focus(s)?;
    if team == 1 {f.swap(0,1);}
    let auth = PublicState {board:absolute_board(s, team), mechs:mechs.clone(), order:vec![], focus:f};
    if queen_plan::budget().is_some() {
        if WATCH.with(|w| w.borrow().is_some()) && !rd.fill_buf().map_err(|_| "request tail")?.is_empty() {
            return Err("trailing request bytes".into());
        }
        FRAME.with(|f| *f.borrow_mut() = Some(Frame::Fire(s.clone(), pool.clone(), mechs.clone(), prefix.clone())));
    }
    let (plan,shot) = super::bot_turn::proposal(&auth,&prefix,team,role(&s.policy)?,required_seed(s)?)?;
    commit_line(s, &pool, mechs, &prefix, &plan, shot)
}

fn commit_line(s: &Snap, pool: &[usize], mut mechs: Vec<Mech>, prefix: &phase_history::Prefix,
               plan: &[WeaponDeclaration], shot: WeaponDeclaration) -> R<String> {
    let i = shot.attacker_idx;
    if !pool.contains(&i) {return Err("selected actor outside public pool".into())}
    let map = weapon_map(s,i)?;
    phase_history::with_prefix(&s.b,&prefix,|| {
        phase_history::check_volley(&mechs[i],&shot,&[])?;
        let d = phase_history::publish(&s.b,&mut mechs,shot,&plan,super::bot_turn::bin_policy(role(&s.policy)?)?);
        let fired = d.weapon_mask | d.secondary_weapon_mask;
        if let Some(w) = (0..32).find(|&w|fired & (1u32<<w) != 0 && map.get(w).copied().flatten().is_none()) {
            return Err(format!("unmapped committed weapon {w} of unit {}: {:?}", s.ids[i], mechs[i].weapons.get(w)));
        }
        let spots: Vec<_> = named_spotter(&d).into_iter().flat_map(|k|
            indirect_targets(&s.b,&mechs,&d).into_iter().map(move |t| (k,t,0))).collect();
        finish_fire_line(s,i,&d,&map,fire_line(s,&mechs[i],i,&d,&map,&spots)?)
    })
}

/// The FIRE reply for attacker `i`'s declaration `d`, `a` being the attacker with that load in its guns; PASS when it fires nothing MegaMek can fire.
fn fire_line(s: &Snap, a: &Mech, i: usize, d: &WeaponDeclaration, map: &[Option<u32>], spots: &[(usize, usize, i32)]) -> R<String> {
    // MegaMek resolves the weapons as listed: in the order the simulated volley used.
    let eqs = |t: usize, mask: u32| -> Vec<String> {
        bot_sim::shot_order::of(&s.b, a, &s.units[t], d, mask).filter_map(|k| map.get(k).copied().flatten().map(|e| e.to_string())).collect()
    };
    let first = eqs(d.target_idx, d.weapon_mask);
    let expanded = d.has_more().then(|| d.groups(&s.units));
    let second = d.secondary_target_idx.map(|t| (t, eqs(t, expanded.as_ref().map_or(d.secondary_weapon_mask, |g| g[1].1)))).filter(|x| !x.1.is_empty());
    if first.is_empty() && second.is_none() {
        return Ok(format!("PASS\t{}", s.ids[i]));
    }
    let mut out = format!("FIRE\t{}\t{}\t{}\t{}", s.ids[i], d.torso_twist, s.ids[d.target_idx],
                          if first.is_empty() { "-".into() } else { first.join(",") });
    if let Some((t, e)) = second {
        out += &format!("\t{}\t{}", s.ids[t], e.join(","));
    }
    if let Some(groups) = expanded {
        for (t,mask,_) in groups.into_iter().skip(2) {
            out += &format!("\t{}\t{}",s.ids[t],eqs(t,mask).join(","));
        }
    }
    out += &shot_fields(d, a, |k| map[k].map(|e| e.to_string()));
    // Core p.72. The bin is named by location and critical slot, since its index is private to the MTF parser.
    let mut bins = vec![];
    for (w, eq) in map.iter().enumerate() {
        if (d.weapon_mask | d.secondary_weapon_mask) & (1 << w) == 0 {
            continue;
        }
        // The gun may hold another load: one with a choice always names its bin.
        let only = || bot_sim::equipment_rules::bin_options(a, w).first().copied().filter(|_| !a.weapons[w].wtype.loads().is_empty());
        if let Some(bin) = named_bin(d, w).or_else(only) {
            let eq = eq.ok_or("unmapped weapon with named bin")?;
            let loc = a.ammo[bin as usize].loc as usize;
            let slot = a.crits[loc].iter().position(|&c| c == CritSlot::Ammo(bin)).ok_or("unmapped ammo bin")?;
            bins.push(format!("{eq}:{loc}:{slot}"));
        }
    }
    if !bins.is_empty() {
        out += &format!("\tBIN\t{}", bins.join(","));
    }
    out += &spot_fields(spots, |k| s.ids[k].to_string());
    Ok(out)
}

/// The side's declarations as resolved, and attacker `i`'s spotters (spotter, target, modifier).
fn side_spotters(b: &Board, mechs: &[Mech], all: Vec<WeaponDeclaration>, i: usize) -> R<(Vec<WeaponDeclaration>, Vec<(usize, usize, i32)>)> {
    let (all, named) = assign_spotters(b, mechs, all);
    if !named {
        let spots = planned_spotters(b, mechs, &all, i)?;
        return Ok((all, spots));
    }
    let spots = all.iter().filter(|d| d.attacker_idx == i).flat_map(|d| {
        let k = named_spotter(d);
        indirect_targets(b, mechs, d).into_iter().filter_map(move |t| k.map(|k| (k, t, 0)))
    }).collect();
    Ok((all, spots))
}

/// "SINGLE eq,...": rapid-fire weapons firing one shot (Core p.182). "AIM eq:loc,...": aimed shots (Core p.70), loc
/// in the order H CT LT RT LA RA LL RL.
fn shot_fields(d: &WeaponDeclaration, a: &Mech, eq: impl Fn(usize) -> Option<String>) -> String {
    let fired = d.weapon_mask | d.secondary_weapon_mask;
    let mut single = vec![];
    let mut aim = vec![];
    for k in 0..a.num_weapons as usize {
        if fired & (1 << k) == 0 {
            continue;
        }
        let Some(e) = eq(k) else { continue };
        if d.single_mask & (1 << k) != 0 {
            single.push(e.clone());
        }
        if d.aim[k] != bot_sim::combat::AIM_NONE {
            aim.push(format!("{e}:{}", d.aim[k]));
        }
    }
    let mut o = String::new();
    if !single.is_empty() {
        o += &format!("\tSINGLE\t{}", single.join(","));
    }
    if !aim.is_empty() {
        o += &format!("\tAIM\t{}", aim.join(","));
    }
    o
}

/// The spotter of each of attacker `i`'s indirect volleys (Core p.62): (spotter, target, modifier). Must agree with
/// `combat::plan_spotters`.
fn planned_spotters(b: &Board, mechs: &[Mech], decls: &[WeaponDeclaration], i: usize) -> R<Vec<(usize, usize, i32)>> {
    let attacking: Vec<bool> = (0..mechs.len())
        .map(|k| decls.iter().any(|d| d.attacker_idx == k && (d.weapon_mask | d.secondary_weapon_mask) != 0))
        .collect();
    let mut spots: Vec<Option<usize>> = vec![None; mechs.len()];
    let mut pairs: Vec<(usize, usize, i32, usize)> = vec![];
    for d in decls {
        let a = &mechs[d.attacker_idx];
        if !a.alive || a.shutdown || a.pilot_unconscious || a.charge.is_some() {
            continue;
        }
        let sec_mask = d.secondary_weapon_mask & !d.weapon_mask;
        let second = match d.secondary_target_idx {
            Some(s) if s != d.target_idx => (s, sec_mask),
            _ => (d.target_idx, 0),
        };
        let more: Vec<_> = if d.has_more() { d.groups(mechs).into_iter().map(|g| (g.0, g.1)).collect() } else { vec![(d.target_idx, d.weapon_mask), second] };
        for (t, mask) in more {
            if mask == 0 || pairs.iter().any(|p| p.0 == d.attacker_idx && p.1 == t) {
                continue;
            }
            let lrm = (0..a.num_weapons as usize).any(|w| mask & (1u32 << w) != 0 && a.weapons[w].wtype.spec().is_lrm);
            let tgt = &mechs[t];
            if !lrm || !tgt.alive || bot_sim::los::combat_los(b, a, tgt).has_los {
                continue;
            }
            let mut best: Option<(i32, usize)> = None;
            for (k, m) in mechs.iter().enumerate() {
                if k == d.attacker_idx || !m.alive || m.team != a.team || m.shutdown || m.pilot_unconscious
                    || m.charge.is_some() || spots[k].is_some_and(|x| x != t)
                {
                    continue;
                }
                let los = bot_sim::los::combat_los(b, m, tgt);
                if !los.has_los {
                    continue;
                }
                let cost = m.spotter_move_mod() + los.modifier - i32::from(los.target_woods) - i32::from(los.partial_cover)
                    - bot_sim::probe::spotter_relief(b, a, m, tgt)
                    + i32::from(attacking[k]);
                if best.map_or(true, |x| cost < x.0) {
                    best = Some((cost, k));
                }
            }
            if let Some((cost, k)) = best {
                spots[k] = Some(t);
                pairs.push((d.attacker_idx, t, cost, k));
            }
        }
    }
    let plan = bot_sim::combat::plan_spotters(b, mechs, decls);
    let mine: Vec<(usize, usize, i32)> = pairs.iter().map(|p| (p.0, p.1, p.2)).collect();
    if mine != plan.pairs || (0..mechs.len()).any(|k| spots[k].map(bot_sim::target6::Target::Unit) != plan.spots[k]) {
        return Err("the spotter plan differs from the simulator's".into());
    }
    Ok(pairs.iter().filter(|p| p.0 == i).map(|p| (p.3, p.1, p.2)).collect())
}

/// "SPOT spotter@target:modifier,..."; empty when no volley is indirect.
fn spot_fields(spots: &[(usize, usize, i32)], id: impl Fn(usize) -> String) -> String {
    if spots.is_empty() {
        return String::new();
    }
    let v: Vec<String> = spots.iter().map(|&(k, t, c)| format!("{}@{}:{c}", id(k), id(t))).collect();
    format!("\tSPOT\t{}", v.join(","))
}

fn physical(s: &Snap) -> R<String> {
    let i = s.actor;
    let mut units = s.units.clone();
    for row in s.meta.iter().filter(|r| r[0] == "PHYSICAL") {
        // PHYSICAL id twist spent larm rarm [spotting [flipped]] (Core p.70). Flipped arms count as used this turn:
        // no punch or push.
        let (id, twist, spent, larm, rarm, spot, flip) = match &row[..] {
            [_, id, twist, spent, larm, rarm] => (id, twist, spent, larm, rarm, None, None),
            [_, id, twist, spent, larm, rarm, spot] => (id, twist, spent, larm, rarm, Some(spot), None),
            [_, id, twist, spent, larm, rarm, spot, flip] => (id, twist, spent, larm, rarm, Some(spot), Some(flip)),
            _ => return Err("PHYSICAL row".into()),
        };
        let k = s.ids.iter().position(|&v| v.to_string() == *id).ok_or("unknown physical unit")?;
        units[k].torso_twist = number(twist)?;
        units[k].twisted_in_weapon_phase = flag(spent)?;
        units[k].arm_fired_this_turn = [flag(larm)?, flag(rarm)?];
        if let Some(sp) = spot {
            units[k].spotting = flag(sp)?;
        }
        if let Some(f) = flip {
            if flag(f)? {
                units[k].arm_fired_this_turn = [true, true];
            }
        }
    }
    // The physical attack, with the unit's torso twist after it: -1, 0 or 1 (Core p.61).
    let i = match turn_pool(s)? {
        Some(p) if turns_alternate() => {
            let c: Vec<PhysicalDeclaration> = p.iter().map(|&k| choose_physical_declaration(&s.b, &units, k)).collect();
            p[next_attacker(&c)]
        }
        Some(p) if !p.contains(&i) => return Err("actor not in POOL".into()),
        _ => i,
    };
    let d = choose_physical_declaration(&s.b, &units, i);
    let note = String::new();
    let kind = match d.kind {
        PhysicalKind::None => return Ok(format!("PASS\t{}{note}", s.ids[i])),
        PhysicalKind::Kick => "Kick",
        PhysicalKind::PunchLeft => "PunchLeft",
        PhysicalKind::PunchRight => "PunchRight",
        PhysicalKind::PunchBoth => "PunchBoth",
        PhysicalKind::Push => "Push",
        PhysicalKind::MeleeLeft => "ClubLeft",
        PhysicalKind::MeleeRight | PhysicalKind::Club => "ClubRight",
        k => return Err(format!("unsupported physical {k:?}")),
    };
    Ok(format!("PHYS\t{}\t{}\t{kind}\t{}{note}", s.ids[i], s.ids[d.target_idx], d.physical_twist))
}

fn greedy_jump_routes(units: &[Mech], i: usize, mv: &MoveCandidate) -> Vec<String> {
    let m = &units[i];
    let mut out: Vec<String> = vec![];
    for pref in [0u8, 1] {
        let (mut pos, mut f, mut s) = (m.pos, m.facing, String::from("J"));
        while pos != mv.dest {
            let d = pos.distance(mv.dest);
            let mut best: Vec<u8> = (0..6u8).filter(|&k| pos.neighbor(k).distance(mv.dest) < d).collect();
            best.sort_by_key(|&k| (k != f, if pref == 0 { k } else { 5 - k }));
            let k = best[0];
            s += &turns(f, k);
            s.push('F');
            f = k;
            pos = pos.neighbor(k);
        }
        s += &turns(f, mv.facing);
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// Every jump destination of every standing unit, with its routes: "R id x y facing mp route".
fn jump_table(s: &Snap) -> R<String> {
    let mut out = vec![];
    for k in 0..s.units.len() {
        let m = &s.units[k];
        if !m.alive || m.prone || m.effective_jump_mp() == 0 {
            continue;
        }
        let mut units = s.units.clone();
        units[k].moved_this_turn = false;
        units[k].mwin = None;
        let st = PublicState { board: s.b.clone(), mechs: units.clone(), order: vec![k], focus: [None; 2] };
        let mut seen = HashSet::new();
        for mv in st.legal().into_iter().filter(|c| c.mode == MoveMode::Jump) {
            if !seen.insert(mv.dest) {
                continue;
            }
            let r = jump_routes(&s.b, &units, k, &mv, 3);
            if r.is_empty() {
                out.push(format!("R\t{}\t{}\t{}\t{}\t{}\t-", s.ids[k], mv.dest.x, mv.dest.y, mv.facing, mv.mp_spent));
            }
            for route in r {
                out.push(format!("R\t{}\t{}\t{}\t{}\t{}\t{route}", s.ids[k], mv.dest.x, mv.dest.y, mv.facing, mv.mp_spent));
            }
            for route in greedy_jump_routes(&units, k, &mv) {
                out.push(format!("O\t{}\t{}\t{}\t{}\t{}\t{route}", s.ids[k], mv.dest.x, mv.dest.y, mv.facing, mv.mp_spent));
            }
        }
    }
    Ok(out.join("\n"))
}

/// Each side's focus target, asked once at the start of the Movement Phase.
fn focus_request(s: &Snap) -> R<String> {
    if !mek_enemy(s) { return Ok("FOCUS\t-1\t-1".into()); }
    let id = |t: u8| select_lance_focus_target_los(&s.b, &s.units, t).map_or(-1, |k| s.ids[k]);
    Ok(format!("FOCUS\t{}\t-1", id(0)))
}

/// How the game stands, for a graph of it: the fitted position score as the log odds that the side of the header's unit wins.
/// It reads the board and the units and decides nothing.
fn score_request(s: &Snap) -> R<String> {
    let mechs = bot_sim::phase_history::attack_view(&s.units).unwrap_or_else(|_| s.units.clone());
    Ok(format!("SCORE\t{:.4}", position_score::log_odds(&PublicState { board: s.b.clone(), mechs, order: vec![], focus: [None; 2] })))
}

fn decide() -> R<String> {
    if env::args().nth(2).as_deref() == Some("--review-move") {
        let order = env::args().nth(3).ok_or("missing review order")?;
        council_move::deep::background_priority()?;
        return council_move::deep::with_review(&order, || answer(&mut io::stdin().lock(), None, None, None));
    }
    let arg = env::args().nth(3).filter(|_|env::args().nth(2).as_deref()==Some("--phase"));
    answer(&mut io::stdin().lock(), arg.as_deref(), None, None)
}
fn answer(rd: &mut dyn io::BufRead, phase: Option<&str>, asked: Option<Vec<u8>>, chosen: Option<Chosen>) -> R<String> {
    let s = parse(rd)?;
    victory::set(victory::parse(&s.victory_rows, &s.ids, &s.units, s.limit)?);
    round_limit::set(s.limit);
    if s.meta.iter().any(|r| r[0] == "SIMFIRE") { bot_sim::alternating_turns::blind::enable(); }
    if phase.is_some() && !matches!(s.kind.as_str(), "FIRE" | "PHYS") {return Err("unexpected phase".into());}
    queen_plan::allow_clock(u16::from(role(&s.policy)?));
    if matches!(s.kind.as_str(), "ACT" | "MOVE") && WATCH.with(|w| w.borrow().is_some())
        && !rd.fill_buf().map_err(|_| "request tail")?.is_empty() {
        return Err("trailing request bytes".into());
    }
    // Only the host sees a game in order. Two snapshots with the same unit IDs
    // need not even be from the same game. same_turn includes the QUIET row.
    super::contact::set_quiet(s.quiet);
    // The hit-zone models read the game's board.
    bot_sim::los::set_model_board(Some(&s.b));
    match s.kind.as_str() {
        "FOCUS" => focus_request(&s),
        "SCORE" => score_request(&s),
        "ACT" => activation(&s, asked),
        "PHYS" => physical_request(&s, rd, phase),
        "MOVE" if council_move::deep::reviewing() => {
            if role(&s.policy)? != 12 || !s.contacts.is_empty() || !mek_enemy(&s) {
                return Err("unsupported review position".into());
            }
            let (state, loser) = movement_state(&s)?;
            council_move::deep::bind_review(&s.ids)?;
            let seed = required_seed(&s).unwrap_or(0xd167_560d ^ (s.round as u64));
            super::bot_turn::try_move(&state, loser, seed, 12)?;
            council_move::deep::review_answer()
        }
        "MOVE" => movement(&s, chosen),
        "DEPLOY" => deployment(&s),
        "STEP" | "TAG" | "SIGHT" | "DISPLACE" => wire6_request(&s),

        "FIRE" => fire_alt(&s, turn_pool(&s)?.ok_or("missing FIRE pool")?, rd, phase),

        _ => Err("unknown request".into()),
    }
}

// One worker process per seat. Each request runs in its own thread with fresh rules, board, caches and registries;
// Only the immediately matching ACT can supply a decision to the next request.
fn worker_answer(body: Vec<u8>) -> R<String> {
    use std::io::Cursor;
    bot_sim::move_rules::set_all_off(false);
    bot_sim::attack_rules::set_all_off(false);
    bot_sim::game_rules::set_all_off(false);
    bot_sim::game_rules::set_options(None);
    let cut = body.iter().position(|&c| c == b'\n').ok_or("missing line break after the phase")?;
    let header = std::str::from_utf8(&body[..cut]).map_err(|_| "phase encoding")?;
    if header.len()>256 || !header.bytes().all(|x| x.is_ascii_digit() || x == b',') {
        return Err("invalid phase argument".into());
    }
    let raw = &body[cut+1..];
    if header.is_empty() && raw.starts_with(b"FLEET2\t") {
        CHOSEN.lock().unwrap().take();
        let frame = std::str::from_utf8(raw).map_err(|_| "fleet encoding")?;
        let policy = frame.split_whitespace().nth(1).ok_or("missing fleet policy")?;
        return bot_sim::battle_armor::riding::fleet(frame, role(policy)?).map_err(String::from);
    }
    if header.is_empty() && raw.starts_with(b"RIDE1\t") {
        CHOSEN.lock().unwrap().take();
        let frame = std::str::from_utf8(raw).map_err(|_| "ride encoding")?;
        let policy = frame.split('\t').nth(1).ok_or("missing ride policy")?;
        return bot_sim::battle_armor::riding::choose(frame, role(policy)?).map_err(String::from);
    }
    if header.is_empty() && (raw.starts_with(b"BA1\t") || raw.starts_with(b"BA2\t")) {
        CHOSEN.lock().unwrap().take();
        let request = std::str::from_utf8(raw).map_err(|_| "squad encoding")?;
        let policy = request.split('\t').nth(1).ok_or("missing squad policy")?;
        return bot_sim::battle_armor::orders::choose(request, role(policy)?).map_err(String::from);
    }
    if header.is_empty() && raw.starts_with(b"IVHOME\t") && bot_sim::area6::enabled() {
        let data=std::str::from_utf8(raw).map_err(|_|"TAG encoding")?;
        let ids=data.strip_prefix("IVHOME\t").and_then(|x|x.strip_suffix('\n')).ok_or("TAG frame")?;
        let choices=ids.split(',').map(|choice| {
            let mut fields=choice.split(':');
            let id=number::<u32>(fields.next().ok_or("missing TAG id")?)?;
            let bv=number::<u32>(fields.next().ok_or("missing TAG value")?)?;
            let armor=number::<u32>(fields.next().ok_or("missing TAG armor")?)?;
            if fields.next().is_some() {return Err("invalid TAG choice".into());}
            Ok((bot_sim::artillery_plan::lock_value(bv,armor), std::cmp::Reverse(id)))
        }).collect::<R<Vec<_>>>()?;
        return Ok(choices.iter().enumerate().max_by_key(|(_,key)|**key).ok_or("no TAG choices")?.0.to_string());
    }
    if header.is_empty() && raw == b"UNITS?\n" {
        return Ok("UNITS\t1\tTARGETS".into());
    }
    if header.is_empty() && raw.starts_with(b"DESIGN\t") {
        return design_request(std::str::from_utf8(raw).map_err(|_| "design encoding")?);
    }
    if header.is_empty() && raw == b"WIRE6?\n" {
        use bot_sim::equipment_switches::{EquipmentSwitches, TAG_STEP};
        // TAG: the program takes the TAG step of every game. TAGIV: only of a game with an Arrow IV launcher.
        return Ok(if EquipmentSwitches::of_program().on(TAG_STEP) { "WIRE6\t2\tTAG" }
            else if bot_sim::area6::enabled() { "WIRE6\t2\tTAGIV" } else { "WIRE6\t2" }.into());
    }
    if header.is_empty() && (raw.starts_with(b"VIEW2\t") || raw.starts_with(b"PAIR2\t")) {
        CHOSEN.lock().unwrap().take();
        return local_request(raw);
    }
    let asked = same_turn(raw);
    // Only the very next request may use the answer.
    let chosen = CHOSEN.lock().unwrap().take().filter(|c| raw.starts_with(b"BOT2\tMOVE\t") && asked.as_ref() == Some(&c.asked));
    if header.is_empty() && raw.starts_with(b"FIELD1\t") {
        return field_orders::answer(std::str::from_utf8(raw).map_err(|_| "field encoding")?);
    }
    if header.is_empty() && raw == b"GROUND?\n" {
        return Ok("GROUND\t2".into());
    }
    if header.is_empty() && raw.starts_with(b"GROUND\t") {
        let request = std::str::from_utf8(raw).map_err(|_| "ground encoding")?;
        let policy = request.split('\t').nth(2).ok_or("ground policy")?;
        let acting_role=role(policy)?;
        if request.starts_with("GROUND\t2\t") {
            return ground_search::answer(request,acting_role);
        }
        return bot_sim::vehicles::plan::answer(request, policy).map_err(String::from);
    }
    if header.is_empty() && raw.starts_with(b"MIXED\t2\t") {
        return mixed_volley(std::str::from_utf8(raw).map_err(|_| "volley encoding")?);
    }
    if header.is_empty() && raw.starts_with(b"TARGETS\t") {
        return target_policy::attack(std::str::from_utf8(raw).map_err(|_| "target encoding")?);
    }
    if header.is_empty() && raw.starts_with(b"MIXED\t") {
        return mixed_attack(std::str::from_utf8(raw).map_err(|_| "attack encoding")?);
    }
    let mut rd = Cursor::new(raw);
    let result = answer(&mut rd, (!header.is_empty()).then_some(header), asked, chosen)?;
    if rd.position()!=raw.len() as u64 {return Err("trailing request bytes".into());}
    Ok(result)
}

// The serving thread owns the pipe. A completed reply includes its ACT cache entry,
// so an interrupted search can never change the path under a delivered activation.
enum Frame {
    Move(Snap, Option<(Vec<u8>, Turn)>),
    Fire(Snap, Vec<usize>, Vec<Mech>, phase_history::Prefix),
}
enum Event {
    Ready(std::time::Instant, String, Option<Chosen>),
    Done(R<String>),
}
thread_local! {
    static WATCH: std::cell::RefCell<Option<std::sync::mpsc::Sender<Event>>> = const { std::cell::RefCell::new(None) };
    static FRAME: std::cell::RefCell<Option<Frame>> = const { std::cell::RefCell::new(None) };
}
fn watch_move(s: &Snap, state: &PublicState, loser: u8, seed: u64, asked: Option<&Vec<u8>>) {
    if queen_plan::budget().is_none() || !s.contacts.is_empty() { return; }
    let act = asked.map(|a| (a.clone(), (state.order.clone(), state.focus, loser, seed)));
    FRAME.with(|f| *f.borrow_mut() = Some(Frame::Move(s.clone(), act)));
}
fn ready(line: String, cache: Option<Chosen>) {
    WATCH.with(|w| {
        if let Some(tx) = w.borrow().as_ref() {
            let d = queen_plan::budget().unwrap();
            let stop = ponder::START.with(|s| s.get()).unwrap() + d - ponder::reserve(d) / 2;
            let _ = tx.send(Event::Ready(stop, line, cache));
        }
    });
}
pub(super) fn offer_move(unit: usize, movement: MoveCandidate) {
    FRAME.with(|f| {
        if let Some(Frame::Move(s, act)) = f.borrow().as_ref() {
            if let Some((asked, turn)) = act {
                if turn.0.contains(&unit) && s.units[unit].team == s.units[s.actor].team {
                    ready(format!("ACT\t{}", s.ids[unit]), Some(Chosen { asked: asked.clone(), turn: turn.clone(), unit, movement }));
                }
            } else if let Ok(line) = move_line(s, unit, movement, false) {
                ready(line, None);
            }
        }
    });
}
pub(super) fn offer_fire(plan: &[WeaponDeclaration], shot: WeaponDeclaration) {
    FRAME.with(|f| {
        if let Some(Frame::Fire(s, pool, mechs, prefix)) = f.borrow().as_ref() {
            if let Ok(line) = commit_line(s, pool, mechs.clone(), prefix, plan, shot) {
                if env::var("BOT_MOVE_LOG").is_ok_and(|v| v == "1") { eprintln!("THINK-WIRE\t{line}"); }
                ready(line, None);
            }
        }
    });
}

fn serve() -> io::Result<()> {
    use std::io::{Read, Write};
    let mut rd = io::stdin().lock();
    let mut tx = io::stdout().lock();
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "malformed request length");
    // List the unit files now, not at the first request. An error is reported by the request that needs the list.
    if let Some(root) = env::args_os().nth(1).map(PathBuf::from) {
        std::thread::spawn(move || drop(unit_files(&root)));
    }
    loop {
        let mut len = Vec::with_capacity(9);
        if Read::by_ref(&mut rd).take(9).read_until(b'\n', &mut len)? == 0 {return Ok(());}
        if len.pop()!=Some(b'\n') || len.first()==Some(&b'0') || !len.iter().all(u8::is_ascii_digit) {return Err(bad());}
        let size = std::str::from_utf8(&len).ok().and_then(|s|s.parse::<usize>().ok())
            .filter(|n| (1..=8388608).contains(n)).ok_or_else(bad)?;
        let start = std::time::Instant::now();
        let mut buf = vec![0;size];
        rd.read_exact(&mut buf)?;
        let builder = std::thread::Builder::new().stack_size(8*1024*1024);
        let mut draining = None;
        let result = if env::var_os("BOT_THINK_SECONDS").is_none() {
            builder.spawn(move || {
                if bot_sim::stability() { ponder::START.with(|v| v.set(Some(start))); }
                worker_answer(buf)
            })?.join().map_err(|_|bad())?
        } else {
            let (send, recv) = std::sync::mpsc::channel();
            let job = builder.spawn(move || {
                ponder::START.with(|v| v.set(Some(start)));
                WATCH.with(|w| *w.borrow_mut() = Some(send.clone()));
                let _ = send.send(Event::Done(worker_answer(buf)));
            })?;
            let mut event = recv.recv().map_err(|_| bad())?;
            loop {
                match event {
                    Event::Done(result) => { job.join().map_err(|_| bad())?; break result; }
                    Event::Ready(stop, line, cache) => {
                        if let Ok(next) = recv.recv_timeout(stop.saturating_duration_since(std::time::Instant::now())) {
                            event = next;
                        } else {
                            draining = Some((job, cache));
                            break Ok(line);
                        }
                    }
                }
            }
        };
        let reply = match result {
            Ok(line) => line,
            Err(e) => format!("UNSUPPORTED\t{}",e.replace(['\t','\n','\r']," ")),
        };
        if reply.is_empty() || reply.len()>=8192 || reply.contains(['\n','\r']) {return Err(bad());}
        writeln!(tx, "{}",reply.len()+1)?;
        writeln!(tx, "{}",reply)?;
        tx.flush()?;
        if let Some((job, cache)) = draining {
            job.join().map_err(|_| bad())?;
            *CHOSEN.lock().unwrap() = cache;
        }
    }
}

pub fn run() {
    if env::args().nth(2).as_deref()==Some("--serve") {
        if env::args().len()!=3 || serve().is_err() { std::process::exit(2); }
        return;
    }
    if env::args().nth(2).as_deref() == Some("--equipment") {
        // Lists every MTF under the root with items the import refuses.
        let root = PathBuf::from(env::args_os().nth(1).unwrap_or_default());
        let Ok(idx) = index(&root) else { return println!("UNSUPPORTED\tcannot read the unit files") };
        let mut files: Vec<&String> = idx.values().flatten().collect();
        files.sort();
        for rel in files {
            let result = fs::read_to_string(root.join(rel)).map_err(|e| e.to_string()).and_then(|text| {
                let m = mtf::parse_mtf_str(&text, 0, 0).map_err(|e| e.to_string())?;
                Ok(DesignFile { text, ..Default::default() }.admission(&m))
            });
            match result {
                Ok(admission) => {
                    println!("{}\t{}\t-", rel, admission.err().unwrap_or_else(|| "-".into()));
                }
                Err(e) => println!("{}\t-\t{}", rel, format!("{e}").replace(['\t', '\n'], " ")),
            }
        }
        return;
    }
    if env::args().nth(2).as_deref() == Some("--index") {
        // Warm the unit index before a game: the first scan reads every MTF once.
        let root = PathBuf::from(env::args_os().nth(1).unwrap_or_default());
        match index(&root) {
            Ok(i) => println!("INDEX\t{}", i.len()),
            Err(e) => println!("UNSUPPORTED\t{e}"),
        }
        return;
    }
    match std::panic::catch_unwind(decide) {
        Ok(Ok(line)) => println!("{line}"),
        Ok(Err(e)) => println!("UNSUPPORTED\t{}", e.replace(['\t', '\n', '\r'], " ")),
        Err(_) => println!("UNSUPPORTED\tthe bot program failed to decide"),
    }
}

/// Import self-check: CHECK rows carry MegaMek's MP, piloting and cooling. Differences go to the file named by
/// BOT_IMPORT_LOG and never change a decision.
fn import_check(ids: &[i32], units: &[Mech], views: &[Option<Mech>], meta: &[Vec<String>], round: i32) {
    let Some(path) = env::var_os("BOT_IMPORT_LOG") else { return };
    let mut out = String::new();
    for r in meta.iter().filter(|r| r[0] == "CHECK" && r.len() == 7) {
        let java: Vec<i32> = r[2..].iter().map(|s| s.parse().unwrap_or(i32::MIN)).collect();
        let Ok(id) = r[1].parse::<i32>() else { continue };
        let Some(k) = ids.iter().position(|&v| v == id) else { continue };
        // MegaMek's view, without the damage it applies at the end of the phase.
        let m = views[k].as_ref().unwrap_or(&units[k]);
        if !m.alive {
            continue;
        }
        // Not compared: MP and piloting of an immobile unit, and the jumping MP of a prone one (Core p.44), which the
        // simulator defines differently.
        let java_or = |k: usize| java.get(k).copied().unwrap_or(i32::MIN);
        let immobile = m.is_immobile();
        // Include cockpit modifiers in the comparison of the new sheets, just as the planner does.
        // The view has the damage alone: wind and shelter from it are the unit's.
        let damage = if bot_sim::mek_c::enabled() { m.psr_forecast_mod() - m.weather_psr() } else { m.psr_damage_mod() };
        let psr = if immobile { java_or(3) } else { i32::from(m.piloting) + damage + units[k].weather_psr() };
        let native = [
            if immobile { java_or(0) } else { i32::from(m.effective_walk_mp()) },
            if immobile { java_or(1) } else { i32::from(m.effective_run_mp()) },
            if immobile || m.prone { java_or(2) } else { i32::from(m.effective_jump_mp()) },
            psr,
            i32::from(m.sink_cooling()),
        ];
        if native[..] != java[..] {
            out.push_str(&format!("{round}\t{id}\tnative={native:?}\tjava={java:?}\n"));
        }
    }
    for r in meta.iter().filter(|r| r[0] == "BOOST" && r.len() == 4) {
        let Some(k) = r[1].parse::<i32>().ok().and_then(|id| ids.iter().position(|&v| v == id)) else { continue };
        for (b, text) in units[k].boosters.iter().zip(&r[2..]).filter(|x| x.1 != "-") {
            if text.split(':').nth(2) != Some(b.target().to_string().as_str()) {
                out.push_str(&format!("{round}\t{}\tbooster target {} for {text}\n", r[1], b.target()));
            }
        }
    }
    for r in meta.iter().filter(|r| r[0] == "SHOULDER" && r.len() == 4) {
        let Ok(id) = r[1].parse::<i32>() else { continue };
        let Some(k) = ids.iter().position(|&v| v == id) else { continue };
        let m = &units[k];
        if !m.alive {
            continue;
        }
        // A destroyed arm is not compared: MegaMek marks its slots missing.
        let gone = |a: usize| m.internal[[LOC_LA, LOC_RA][a]] == 0;
        let native: Vec<u8> = (0..2).map(|a| if gone(a) { 9 } else { u8::from(m.shoulder_works(a)) }).collect();
        let java: Vec<u8> = (0..2).map(|a| if gone(a) { 9 } else { r[2 + a].parse().unwrap_or(8) }).collect();
        if native != java {
            out.push_str(&format!("{round}\t{id}\tshoulder native={native:?}\tjava={java:?}\n"));
        }
    }
    if !out.is_empty() {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = f.write_all(out.as_bytes());
        }
    }
}

fn declare_role_bins(m: &[Mech], d: &mut WeaponDeclaration, role: u8) {
    let named = d.bin;
    bot_sim::equipment_rules::declare_bins(m, d, super::bin_policy(role));
    bot_sim::fire6::keep_munitions(&m[d.attacker_idx], d, &named);
}
fn named_bin(d: &WeaponDeclaration, w: usize) -> Option<u8> {
    (d.bin[w] != bot_sim::combat::BIN_AUTO).then_some(d.bin[w])
}
fn assign_spotters(b: &Board, m: &[Mech], decls: Vec<WeaponDeclaration>) -> (Vec<WeaponDeclaration>, bool) {
    if bot_sim::game_rules::on(bot_sim::game_rules::SPOTTER_CHOICE) {
        (bot_sim::spotter_plan::assign_sides(b, m, &decls), true)
    } else {
        (decls, false)
    }
}
fn named_spotter(d: &WeaponDeclaration) -> Option<usize> {
    bot_sim::spotter_plan::named(d)
}
/// The targets of the indirect volleys in `d`.
fn indirect_targets(b: &Board, m: &[Mech], d: &WeaponDeclaration) -> Vec<usize> {
    bot_sim::spotter_plan::indirect_volleys(b, m, d).into_iter().map(|x| x.0).collect()
}
// Declarations alternate unit by unit in the turn order of movement, each public at once.
fn turns_alternate() -> bool {
    bot_sim::alternating_turns::on()
}
fn declared_view(b: &Board, m: &[Mech], d: &[WeaponDeclaration], team: u8) -> (Vec<Mech>, Vec<(usize, u8, bool)>) {
    bot_sim::alternating_turns::view(b, m, d, team)
}
fn restore_declared(made: &[WeaponDeclaration]) {
    bot_sim::alternating_turns::clear();
    for d in made {
        bot_sim::alternating_turns::declare(*d);
    }
}
fn next_shooter(b: &Board, m: &[Mech], plan: &[WeaponDeclaration], pool: &[usize]) -> usize {
    bot_sim::alternating_turns::pick_next(b, m, plan, pool)
}
fn next_attacker(c: &[PhysicalDeclaration]) -> usize {
    bot_sim::alternating_turns::pick_physical(c)
}
fn set_named_spotter(d: &mut WeaponDeclaration, k: Option<usize>) {
    bot_sim::spotter_plan::set_named(d, k)
}
/// Burning hexes and the mission's smoke (Core pp.102, 123-124).
fn put_hex_fire(h: &mut Hex, fire: u8, smoke: u8) {
    if !bot_sim::game_rules::on(bot_sim::game_rules::FIRE_AND_SMOKE) {
        return;
    }
    h.fire = fire.min(2);
    h.smoke = smoke.min(2);
    bot_sim::fire_smoke::set_haze(h);
}
fn hex_fire_of(h: &Hex) -> (u8, u8) {
    (h.fire, h.smoke)
}
fn shooting_turns(m: &[Mech], l: u8, w: u8) -> Vec<u8> {
    bot_sim::alternating_turns::fire_turns(m, l, w)
}
fn shooters_left(m: &[Mech], t: u8, d: &[WeaponDeclaration]) -> Vec<usize> {
    bot_sim::alternating_turns::fire_pool(m, t, d)
}
fn attacking_turns(b: &Board, m: &[Mech], l: u8, w: u8) -> Vec<u8> {
    bot_sim::alternating_turns::physical_turns(b, m, l, w)
}
fn attackers_left(b: &Board, m: &[Mech], t: u8, a: &[PhysicalDeclaration]) -> Vec<usize> {
    bot_sim::alternating_turns::physical_pool(b, m, t, a)
}
/// Hexes dealt 4 heat catch fire at the end of the Ranged Attack Phase.
fn finish_ranged_phase(b: &mut Board) {
    if !bot_sim::game_rules::all_off() {
        let lit = bot_sim::fire_smoke::end_ranged_phase(b);
        if !lit.is_empty() || b.has_bld() {
            bot_sim::los::set_model_board(Some(b));
        }
    }
}
fn finish_turn(b: &mut Board) {
    if !bot_sim::game_rules::all_off() {
        bot_sim::fire_smoke::end_turn(b);
    }
}

struct PhysicalFrame {
    phase: PublicPhase,
    ids: Vec<u32>,
    roster: Vec<Mech>,
    pool: Vec<usize>,
    actions: Vec<PhysicalDeclaration>,
    postures: Vec<usize>,
}

/// "WeaponLeft", or "WeaponLeftPunch" and "WeaponLeftKick" with a called table; the same on the right.
fn weapon_table(kind: &str) -> (&str, bot_sim::combat::PhysTable) {
    use bot_sim::combat::PhysTable::{Full, Kick, Punch};
    let called = [("Punch", Punch), ("Kick", Kick)].into_iter().find_map(|(n, t)| Some((kind.strip_suffix(n)?, t)));
    called.filter(|c| matches!(c.0, "WeaponLeft" | "WeaponRight")).unwrap_or((kind, Full))
}

fn read_physical_frame(s: &Snap) -> R<PhysicalFrame> {
    let [_, session, round, observer, loser] = unique_meta(s, "PHASE")? else {
        return Err("PHASE fields".into());
    };
    let [_, used0, used1] = unique_meta(s, "USED")? else {
        return Err("USED fields".into());
    };
    let phase = PublicPhase {
        session: number(session)?,
        round: number(round)?,
        observer: number(observer)?,
        loser: number(loser)?,
        used: [number(used0)?, number(used1)?],
        dealt: dealt(s)?,
    };
    if s.kind != "PHYS" || phase.session == 0 || phase.round != s.round as u32
        || phase.observer > 1 || phase.loser > 1 {
        return Err("invalid physical phase".into());
    }
    unique_meta(s, "POOL")?;
    let pool = turn_pool(s)?.ok_or("missing physical pool")?;
    if !pool.contains(&s.actor) {
        return Err("physical hint outside pool".into());
    }
    let mut roster = s.units.clone();
    for unit in &mut roster {
        unit.team ^= phase.observer;
        unit.moved_this_turn = true;
    }
    let actor = |id: &str| actor_index(&s.ids, id);
    let mut seen = HashSet::new();
    let mut held = HashSet::new();
    let mut actions = Vec::new();
    let mut postures = Vec::new();
    for row in &s.meta {
        match row.first().map(String::as_str) {
            Some("PHYSICAL") => {
                let [_, id, twist, spent, left, right, spotting, reversed, left_leg, right_leg] = row.as_slice() else {
                    return Err("PHYSICAL fields".into());
                };
                let i = actor(id)?;
                let unit = &mut roster[i];
                let twist = number(twist)?;
                if !unit.alive || !seen.insert(i) || unit.twist_limit(twist)!=twist {
                    return Err("invalid or duplicate phase-start unit".into());
                }
                unit.torso_twist = twist;
                unit.twisted_in_weapon_phase = flag(spent)?;
                unit.arm_fired_this_turn = [flag(left)?, flag(right)?];
                unit.spotting = flag(spotting)?;
                unit.arms_reversed = flag(reversed)?;
                unit.leg_fired_this_turn = [flag(left_leg)?, flag(right_leg)?];
            }
            Some("HELD") => {
                let [_, id, kind] = row.as_slice() else {return Err("HELD fields".into());};
                let i = actor(id)?;
                let club = match kind.as_str() {
                    "TREE" => bot_sim::mech::MeleeWeapon::TreeClub,
                    "CLUB" => bot_sim::mech::MeleeWeapon::Club,
                    _ => return Err("unsupported held physical item".into()),
                };
                if !held.insert(i) || !roster[i].alive || roster[i].melee_weapon[bot_sim::mech::HELD] != club {
                    return Err("invalid club provenance".into());
                }
            }
            Some("PDECL") => {
                let [_, id, target, kind, twist, marked] = row.as_slice() else {
                    return Err("PDECL fields".into());
                };
                let i = actor(id)?;
                let t = actor(target)?;
                let (kind, table) = weapon_table(kind);
                let kind = match kind {
                    "None" => PhysicalKind::None,
                    "Push" => PhysicalKind::Push,
                    "KickLeft" | "KickRight" => PhysicalKind::Kick,
                    "PunchLeft" => PhysicalKind::PunchLeft,
                    "PunchRight" => PhysicalKind::PunchRight,
                    "PunchBoth" => PhysicalKind::PunchBoth,
                    "FoundClub" if held.contains(&i) => PhysicalKind::Club,
                    "WeaponLeft" => PhysicalKind::MeleeLeft,
                    "WeaponRight" => PhysicalKind::MeleeRight,
                    "MuleLeft" | "MuleRight" if !s.six.is_empty() => PhysicalKind::MuleKick,
                    _ => return Err("unsupported accepted physical kind".into()),
                };
                if flag(marked)? {
                    postures.push(i);
                }
                actions.push(PhysicalDeclaration {
                    attacker_idx: i, target_idx: t, kind, physical_twist: number(twist)?, table, x6: wire6_struck(s, actions.len(), &roster[i])?,
                });
            }
            Some("PHASE" | "USED" | "POOL" | "CHECK" | "SHOULDER" | "RUBBLE" | "PENDING" | "CDORDER" | "LIMBS" | "ROUNDS" | "BOOST" | "ACHIT" | "SWAMP" | "SAND" | "MUD" | "LOW" | "PIT" | "IMPASSABLE" | "ACID" | "MAGMA" | "STUCK" | "WARM" | "LOWVIS" | "WEATHER" | "OPTIONS" | "GRAVITY" | "RAPIDS" | "SNOW" | "SEAT" | "ALLY" | "TURNS") => {}
            _ => return Err("unexpected physical metadata".into()),
        }
    }
    if roster.iter().enumerate().any(|(i, m)| m.alive && !seen.contains(&i)) {
        return Err("missing phase-start unit".into());
    }
    use bot_sim::mech::MeleeWeapon::{Club, TreeClub};
    if roster.iter().enumerate().any(|(i,m)|m.melee_weapon.iter().any(|w|matches!(w,Club|TreeClub))
        && !held.contains(&i)) {return Err("missing club provenance".into());}
    let ids = s.ids.iter().map(|&id| u32::try_from(id)).collect::<Result<Vec<_>, _>>()
        .map_err(|_| "invalid external physical ID")?;
    Ok(PhysicalFrame { phase, ids, roster, pool, actions, postures })
}

fn physical_request(s: &Snap, rd: &mut dyn io::BufRead, phase: Option<&str>) -> R<String> {
    let now = parse(rd)?;
    if phase.is_none() {
        return Err("PHYS needs --phase".into());
    }
    let header = phase.ok_or("PHYS needs the phase")?;
    physical_answer(s, &now, &header)
}

fn physical_answer(s: &Snap, now: &Snap, header: &str) -> R<String> {
    let trusted = read_physical_frame(&now)?;
    let p = trusted.phase;
    if header != format!("{},{},{},{},{},{}", p.session, p.round, p.observer, p.loser, p.used[0], p.used[1])
        || s.actor != now.actor || s.policy != now.policy || s.meta != now.meta || s.limit != now.limit || s.victory_rows != now.victory_rows {
        return Err("changed physical client view".into());
    }
    let frame = read_physical_frame(s)?;
    let binding = phase_history::bind_physical(&now.b, &trusted.roster, trusted.phase, &trusted.ids,
                                     &trusted.actions, &trusted.postures)?;
    let prefix = phase_history::import_physical_bound(&s.b, &frame.roster, &binding, frame.phase, &frame.ids,
                                           &frame.actions, &frame.postures)?;
    if frame.pool != bot_sim::alternating_turns::in_seat(prefix.pool(&s.b, &frame.roster))
        || frame.pool.iter().any(|&i| !prefix.is_up(&s.b, &frame.roster, i)) {
        return Err("changed or inactive physical pool".into());
    }
    let (choice, marked) = super::bot_turn::physical(
        &PublicState { board: absolute_board(s, p.observer), mechs: frame.roster.clone(), order: vec![], focus: [None; 2] },
        &prefix, role(&s.policy)?,
    )?;
    if !frame.pool.contains(&choice.attacker_idx) {
        return Err("selected actor outside physical pool".into());
    }
    if let Some(line) = phase_history::with_physical_prefix(&prefix, || wire6_strike(s, &frame.roster, choice, marked)) {
        return line;
    }
    if choice.kind == PhysicalKind::Club {
        let a=&frame.roster[choice.attacker_idx];
        let b=&frame.roster[choice.target_idx];
        let tn=phase_history::with_physical_prefix(&prefix,||phase_history::found_club_tn(&s.b,a,b,choice.physical_twist))
            .ok_or("unsupported selected club")?;
        return Ok(format!("PHYS\t{}\t{}\tFoundClub\t{}\t{}\t{}\t{}",s.ids[choice.attacker_idx],
                          s.ids[choice.target_idx],choice.physical_twist,u8::from(marked),tn,a.melee_damage(bot_sim::mech::HELD)));
    }
    let kick = if choice.kind == PhysicalKind::Kick {
        Some(phase_history::with_physical_prefix(&prefix, || kick_leg(&s.b, &frame.roster, choice))?)
    } else {
        None
    };
    physical_line(s, choice, marked, kick)
}

/// The release hosts accept the same non-displacement orders as the wire.
fn check_selected_physical(auth: &PublicState, prefix: &phase_history::PhysicalPrefix, d: PhysicalDeclaration, marked: bool) -> R<()> {
    phase_history::with_physical_prefix(prefix, || check_strike(&auth.board, &auth.mechs, d, marked))
}

/// The refusals of physical_answer, which writes the reply to MegaMek. An attack on a structure names no other unit; it is judged as there.
fn check_strike(board: &Board, roster: &[Mech], d: PhysicalDeclaration, marked: bool) -> R<()> {
    if d.x6().toward != 0 {
        let a = roster.get(d.attacker_idx).ok_or("missing attacker")?;
        return wire6_blow(board, a, d, marked).map(|_| ());
    }
    match d.kind {
        PhysicalKind::Kick | PhysicalKind::MuleKick if marked && !roster.get(d.attacker_idx).is_some_and(|a| a.is_tripod()) =>
            Err("a kick cannot change the torso twist".into()),
        PhysicalKind::Kick | PhysicalKind::MuleKick => kick_leg(board, roster, d).map(|_| ()),
        PhysicalKind::None | PhysicalKind::Push | PhysicalKind::PunchLeft | PhysicalKind::PunchRight
            | PhysicalKind::PunchBoth | PhysicalKind::MeleeLeft | PhysicalKind::MeleeRight | PhysicalKind::Club => Ok(()),
        _ => Err("this physical attack is not supported".into()),
    }
}

/// The leg of a kick, with target number and damage where both legs kick alike. A leg whose weapon fired cannot kick
/// (Core p.81).
fn kick_leg(board: &Board, roster: &[Mech], choice: PhysicalDeclaration) -> R<(&'static str, Option<(i32,u8)>)> {
    let a = roster.get(choice.attacker_idx).ok_or("missing kicker")?;
    let t = roster.get(choice.target_idx).ok_or("missing kick target")?;
    // Core p.236. The kick follows the chosen torso facing, including a
    // physical-phase twist. Validate the preview without changing the frame.
    let mut preview;
    let turning = a.is_tripod() && a.torso_twist != choice.physical_twist;
    let a = if turning {
        if a.twisted_in_weapon_phase || a.arms_reversed || a.twist_limit(choice.physical_twist) != choice.physical_twist {
            return Err("tripod cannot change its physical posture".into());
        }
        preview = *a;
        preview.torso_twist = choice.physical_twist;
        &preview
    } else { a };
    let tn = |leg| bot_sim::combat::kick_to_hit_with_leg(board, a, t, leg);
    // Core pp.81,196. Main already has both names. Either certifies
    // *both* the target number and the damage of each leg.
    match choice.x6().leg {
        1 => return tn(0).map(|_| ("KickLeft", None)).ok_or_else(|| "left leg cannot kick".into()),
        2 => return tn(1).map(|_| ("KickRight", None)).ok_or_else(|| "right leg cannot kick".into()),
        _ => {}
    }
    match (tn(0), tn(1)) {
        (Some(left), Some(right)) if left == right => {
            let damage = |leg| bot_sim::melee6::kick_damage(a, leg);
            match damage(0).cmp(&damage(1)) {
                std::cmp::Ordering::Greater => Ok(("KickLeft", None)),
                std::cmp::Ordering::Less => Ok(("KickRight", None)),
                // KickEither is certified against the original facing. For a
                // twist, send an explicit leg so the client previews the turn.
                std::cmp::Ordering::Equal if turning => Ok(("KickLeft", None)),
                std::cmp::Ordering::Equal => Ok(("KickEither", Some((left, a.kick_damage())))),
            }
        }
        (Some(left), right) if right.is_none_or(|r| left < r) => Ok(("KickLeft", None)),
        (_, Some(_)) => Ok(("KickRight", None)),
        _ => Err("no leg can kick".into()),
    }
}

#[cfg(test)]
#[test]
fn tripod_kick_is_checked_in_the_declared_facing() {
    let mut roster = [Mech::from_template(0,0,0),Mech::from_template(1,1,0)];
    let board = Board::new_flat(16,17);
    roster[0].pos=Coord::new(6,8);
    roster[0].facing=3;
    roster[1].pos=Coord::new(7,7);
    roster[0].x6_mut().entity_kind=bot_sim::big_meks::TRIPOD;
    roster[0].x6_mut().big_version=1;
    roster[0].x6_mut().center_leg=[56,28,56,0,0,0,63];
    let mut d=PhysicalDeclaration { attacker_idx:0,target_idx:1,kind:PhysicalKind::Kick,
        physical_twist:0,table:bot_sim::combat::PhysTable::Full,x6:Default::default() };
    assert!(kick_leg(&board,&roster,d).is_err());
    d.physical_twist=-2;
    assert_eq!(kick_leg(&board,&roster,d).unwrap(),("KickLeft",None));
    assert_eq!(roster[0].torso_twist,0);
    roster[0].leg_fired_this_turn[0]=true;
    assert_eq!(kick_leg(&board,&roster,d).unwrap(),("KickRight",None));
    roster[0].twisted_in_weapon_phase=true;
    assert!(kick_leg(&board,&roster,d).is_err());
}

#[cfg(test)]
#[test]
fn a_kick_that_needs_more_than_12_has_no_leg() {
    let file = PathBuf::from(env::var_os("BOT_TEST_MEKS").expect("BOT_TEST_MEKS")).join("3039u/Quickdraw QKD-4G.mtf");
    let mut roster = vec![mtf::parse_mtf_file(&file, 0, 0).unwrap(), mtf::parse_mtf_file(&file, 1, 1).unwrap()];
    (roster[0].pos, roster[1].pos, roster[0].facing) = (Coord::new(5, 5), Coord::new(5, 4), 0);
    let board = Board::new_flat(16, 17);
    let kick = PhysicalDeclaration { attacker_idx: 0, target_idx: 1, kind: PhysicalKind::Kick, physical_twist: 0, table: bot_sim::combat::PhysTable::Full, x6: Default::default() };
    let leg = |roster: &[Mech]| kick_leg(&board, roster, kick);
    // Piloting less 1, plus 2 for each damaged actuator of either leg (Core p.81).
    (roster[0].piloting, roster[0].leg_upper_lower_hits) = (7, [1, 2]);
    assert_eq!(leg(&roster).unwrap().1.unwrap().0, 12);
    roster[0].piloting = 8;
    assert_eq!(leg(&roster), Err("no leg can kick".into()));
    roster[0].leg_fired_this_turn = [true, false];
    assert_eq!(leg(&roster), Err("no leg can kick".into()));
    roster[0].piloting = 7;
    assert_eq!(leg(&roster).unwrap().0, "KickRight");
}

fn physical_line(
    s: &Snap, choice: PhysicalDeclaration, marked: bool, kick: Option<(&str, Option<(i32,u8)>)>
) -> R<String> {
    let actor = s.ids[choice.attacker_idx];
    let target = s.ids.get(choice.target_idx).ok_or("missing physical target")?;
    let kind = match choice.kind {
        PhysicalKind::None if marked && choice.attacker_idx == choice.target_idx => "None",
        PhysicalKind::None if !marked && choice.attacker_idx == choice.target_idx => {
            return Ok(format!("PASS\t{actor}"));
        }
        PhysicalKind::Push => "Push",
        PhysicalKind::PunchLeft => "PunchLeft",
        PhysicalKind::PunchRight => "PunchRight",
        PhysicalKind::PunchBoth => "PunchBoth",
        PhysicalKind::MeleeLeft | PhysicalKind::MeleeRight => {
            let arm = if choice.kind == PhysicalKind::MeleeLeft { "WeaponLeft" } else { "WeaponRight" };
            let table = if choice.table == bot_sim::combat::PhysTable::Full { String::new() } else { format!("{:?}", choice.table) };
            return Ok(format!("PHYS\t{actor}\t{target}\t{arm}{table}\t{}\t{}", choice.physical_twist, u8::from(marked)));
        }
        PhysicalKind::Kick => {
            let (leg, proof) = kick.ok_or("no kick is possible")?;
            if marked {
                if !s.units[choice.attacker_idx].is_tripod() || proof.is_some() {
                    return Err("a kick cannot change the torso twist".into());
                }
                return Ok(format!("PHYS\t{actor}\t{target}\t{leg}\t{}\t1", choice.physical_twist));
            }
            let proof = proof.map_or(String::new(), |(tn, damage)| format!("\t{tn}\t{damage}"));
            return Ok(format!("PHYS\t{actor}\t{target}\t{leg}\t{}\t0{proof}", choice.physical_twist));
        }
        _ => return Err("unsupported selected physical kind".into()),
    };
    Ok(format!("PHYS\t{actor}\t{target}\t{kind}\t{}\t{}", choice.physical_twist, u8::from(marked)))
}

// The active movement attacks in order. The sequence is relative to this queue, not a movement-slot number. In the
// Physical Attack Phase an attacker may be down: its attack misses (Core pp.78-79).
fn read_charge_orders(board: &Board, ids: &[i32], meta: &[Vec<String>], units: &mut [Mech], physical: bool) -> R<()> {
    if meta.iter().any(|r| r[0] == "CHARGE") {
        return Err("unbound pending movement attack".into());
    }
    for (n, row) in meta.iter().filter(|r| r[0] == "CDORDER").enumerate() {
        let [_, ordinal, id, target, dfa, mp, x, y] = row.as_slice() else {
            return Err("CDORDER fields".into());
        };
        let i = actor_index(ids, id)?;
        let t = actor_index(ids, target)?;
        let target_pos = Coord::new(number(x)?, number(y)?);
        let seq = u8::try_from(n + 1).map_err(|_| "CDORDER sequence overflow")?;
        let dfa = flag(dfa)?;
        // A target that was moved is still on the board: the attack keeps its hex and misses there.
        let displaced = bot_sim::attack_rules::on(bot_sim::attack_rules::CANCEL_IF_MOVED)
            && (units[i].pos.neighbor(units[i].facing) == target_pos || physical && units[i].prone && units[i].pos.distance(target_pos) == 1);
        if number::<u8>(ordinal)? != seq || !units[i].alive || !units[t].alive
            || units[i].charge.is_some() || (units[t].pos != target_pos && !displaced) {
            return Err("invalid accepted displacement".into());
        }
        if units[i].team == units[t].team && (units[i].team == 0 || !meta.iter().any(|r| r[0] == "SEAT")) {
            return Err("a charge at its own side".into());
        }
        let down = units[i].prone || units[i].shutdown || units[i].pilot_unconscious;
        if down && !physical {
            return Err("invalid accepted displacement".into());
        }
        if dfa {
            // Until the attack resolves, it stays in the air (Core p.79). MegaMek marks its coming fall.
            units[i].prone = false;
        }
        bot_sim::charge_dfa::live_charge_order(units, i, t, dfa, number(mp)?);
        let order = units[i].charge.as_mut().ok_or("missing displacement order")?;
        order.seq = seq;
        order.target_pos = target_pos;
        order.forced_miss = down;
    }
    if units.iter().any(|m| m.charge.is_some()) {
        phase_history::check_cd_state(board, units)?;
    }
    Ok(())
}

include!("wire6.rs");
mod target_policy { include!("target_policy.rs"); }
include!("mixed_units.rs");
mod escort { include!("escort.rs"); }
#[cfg(test)]
mod core_opportunities { include!("core_opportunities.rs"); }

#[cfg(feature = "play")]
pub mod play {
    include!("../play/src/host.rs");
}
}
fn main() {
    if kit_capabilities::start() { return; }
    if std::env::args().len() == 2 && std::env::args().nth(1).as_deref() == Some("--identity") {
        println!("Queen v0.3");
        return;
    }
    if std::env::var_os("BOT_THREADS").is_some_and(|v| !(1..=MAX_THREADS).any(|n| v == *n.to_string())) {
        println!("UNSUPPORTED\tBOT_THREADS must be 1 to {MAX_THREADS}");
        return;
    }
    if std::env::var_os("BOT_THREADS").is_none() { std::env::set_var("BOT_THREADS", "1"); }
    // A test build carries its switches: their values when it was built count unless they are set when it runs. A release has none.
    for (name, built) in [("BOT_COUNCIL_PLAN", option_env!("BOT_COUNCIL_PLAN")), ("BOT_POSITION_SCORE", option_env!("BOT_POSITION_SCORE")),
        ("BOT_CONTACT", option_env!("BOT_CONTACT")), ("BOT_QUEEN_PLAN", option_env!("BOT_QUEEN_PLAN"))] {
        if let (None, Some(v)) = (std::env::var_os(name), built) { std::env::set_var(name, v); }
    }
    std::env::set_var("BOT_COUNCIL_FIRE_ROUNDS", "1");
    std::env::set_var("BOT_COUNCIL_FIRE_LEAF", "1");
    std::env::set_var("BOT_COUNCIL_MODEL", "1");
    std::env::set_var("BOT_COUNCIL_FIRE_SEEDS", "8");
    std::env::set_var("BOT_COUNCIL_CHEAP_OTHERS", "1");
    std::env::set_var("BOT_FIRE_MARGIN", "0.05");
    std::env::set_var("BOT_SEARCH_BUDGET", "48");
    std::env::set_var("BOT_SEARCH_ROUNDS", "1");
    std::env::set_var("BOT_SEARCH_FRESH", "1");
    std::env::set_var("BOT_SEARCH_CANDIDATES", "12");
    std::env::set_var("BOT_SEARCH_MARGIN", "0");
    std::env::set_var("BOT_SEARCH_ENEMY_MODEL", "11");
    std::env::set_var("BOT_SEARCH_OWN_MODEL", "11");
    bot_sim::move_rules::set_all_off(false);
    bot_sim::attack_rules::set_all_off(false);
    bot_sim::game_rules::set_all_off(false);
    bot_sim::game_rules::set_options(None);
    #[cfg(feature = "play")]
    return bridge::play::run();
    #[cfg(not(feature = "play"))]
    bridge::run();
}
