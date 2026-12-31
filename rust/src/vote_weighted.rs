use super::*;
mod fast{
    include!("queen_cached_weights.rs");
}
pub(crate) use fast::{swap_memo,worker_memos};

/// Use the weighted planner's exact query for the one-ply judge too.
/// Pose, movement and posture can change, the equipment of each unit cannot.
pub(super) fn quick_salvos(s: &PublicState)
    -> impl Fn(&Mech, &Mech, bot_sim::los::LosResult, Option<i32>, bot_sim::ecm6::EcmFlags) -> f32 + '_
{
    let mut cfg = fast::PlannerConfig::default();
    cfg.memo.get_mut().enable(&s.mechs);
    move |a,t,los,spot,ecm| fast::memoized(&cfg, &s.board, a, t, 13, los, spot, ecm).0
}

struct Forecast{
    id:usize,
    units:Vec<Mech>,
    score:Option<f64>,
}
struct Decision<'s>{
    s:&'s PublicState,
    legal:Vec<MoveCandidate>,
    cfg:fast::PlannerConfig,
    focus:Option<usize>,
    forecasts:Vec<Forecast>,
    scratch:fast::PlannerScratch,
    /// The best run without a booster, if the menu has boosted moves.
    plain:Option<usize>,
    seed:u64,
    evaluations:usize,
    reuses:usize,
}
// The voter still needs a proposal and a projected board for its sampled
// judge when the rollout term is disabled. Keep the two-ply winner alone.
fn vote_config(spec: &str) -> fast::PlannerConfig {
    let mut cfg = fast::PlannerConfig::parse(&format!("roll=3,{spec}")).unwrap();
    if cfg.roll_k == 0 || search_plan::plan().noroll {
        cfg.roll_k = 1;
        cfg.w[fast::W_ROLL] = 0.;
    }
    cfg
}

#[test]
fn disabling_rollouts_still_gives_the_ballot_an_offer() {
    let cfg = vote_config("roll=0");
    assert_eq!((cfg.roll_k, cfg.w[fast::W_ROLL]), (1, 0.));
    let usual = vote_config("");
    assert_eq!((usual.roll_k, usual.w[fast::W_ROLL]), (3, 1.));
    search_plan::set(search_plan::parse("noroll=1"));
    let alias = vote_config("");
    assert_eq!((alias.roll_k, alias.w[fast::W_ROLL]), (1, 0.));
}

impl<'s> Decision<'s>{
    fn new(s:&'s PublicState,seed:u64,cache:bool)->Self{
        Self::with_menu(s, seed, cache, s.legal())
    }
    fn with_menu(s:&'s PublicState,seed:u64,cache:bool,legal:Vec<MoveCandidate>)->Self{
        let mut cfg=vote_config(&base_cfg());
        if cache{cfg.memo.get_mut().enable(&s.mechs);}
        Self{s,legal,cfg,focus:s.target(s.team()),forecasts:Vec::with_capacity(6),
           scratch:fast::PlannerScratch::default(),plain:None,seed,evaluations:0,reuses:0}
    }
    fn control(&mut self,id:Option<usize>)->MoveCandidate{
        let q=&mut self.scratch;
        // The planner reads the candidates and writes scores into separate
        // vectors. Use this decision's list even for repeated single-ID calls.
        std::mem::swap(&mut q.self_cands, &mut self.legal);
        q.requested.clear();q.requested.extend(id);
        q.values.clear();q.ids.clear();q.rank_only=id.is_none();
        q.remaining.clear();q.remaining.extend_from_slice(&self.s.order[1..]);
        let m=fast::choose_planned_move(&self.cfg,&self.s.board,&self.s.mechs,self.s.actor(),self.focus,q);
        std::mem::swap(&mut q.self_cands, &mut self.legal);
        if id.is_none(){self.plain=self.scratch.plain;}
        m
    }
    fn queen_score(&mut self,id:usize)->f32{
        let m=self.control(Some(id));
        assert_eq!(m,self.legal[id]);
        assert_eq!(self.scratch.values.len(),1);
        assert_eq!(self.scratch.values[0].0,id);
        if !self.forecasts.iter().any(|item|item.id==id){
            self.forecasts.push(Forecast{id,units:self.scratch.roll_mechs.clone(),score:None});
        }
        self.scratch.values[0].1
    }
    fn mark(&mut self,id:usize)->f64{
        if !self.forecasts.iter().any(|v|v.id==id){
            fast::project(self.s,&self.legal[id],&mut self.scratch,&self.cfg);
            self.forecasts.push(Forecast{id,units:self.scratch.roll_mechs.clone(),score:None});
        }else{self.reuses+=1;}
        let f=self.forecasts.iter_mut().find(|v|v.id==id).unwrap();
        if let Some(q)=f.score{return q}
        let mut projection=PublicState{board:self.s.board.clone(),order:vec![],focus:self.s.focus,mechs:f.units.clone()};
        let q=super::council_move::forecast_score(&mut projection,self.s.team(),self.seed,32);
        assert!(q.is_finite());
        f.score=Some(q);self.evaluations+=1;q
    }
    // A projection can itself contain a full reply from each remaining
    // unit. Do not start the next one after the clock has expired.
    fn checked_marks(&mut self, ids: &[usize]) -> std::result::Result<Vec<f64>, &'static str> {
        let mut marks = Vec::with_capacity(ids.len());
        for &id in ids {
            ponder::check()?;
            marks.push(self.mark(id));
        }
        ponder::check()?;
        Ok(marks)
    }
    /// Queen's scores, weighed.
    fn held(&self,scores:&[(usize,f32)])->Vec<(usize,f64)>{
        let ids:Vec<usize>=scores.iter().map(|x|x.0).collect();
        let row=self.weigh(&ids,scores.iter().map(|x|f64::from(x.1)).collect(),self.queen_point());
        ids.into_iter().zip(row).collect()
    }
    /// A judge's row with its boosted moves weighed against failure (Core p.204), `point` being its unit of damage.
    fn weigh(&self,ids:&[usize],row:Vec<f64>,point:f64)->Vec<f64>{
        let mut v:Vec<(f64,usize)>=row.into_iter().zip(ids.iter().copied()).collect();
        bot_sim::boosters::weigh(&self.s.mechs[self.s.actor()],&self.legal,&mut v,None,point,|x|x);
        v.into_iter().map(|x|x.0).collect()
    }
    /// The moves to judge, with the best unboosted run if one of them is boosted.
    fn with_plain(&self,ids:&mut Vec<usize>){
        if ids.iter().any(|&i|self.legal[i].boost!=0){if let Some(p)=self.plain.filter(|p|!ids.contains(p)){ids.push(p);ids.sort_unstable();}}
    }
    /// A point of damage on the scale of the position's evaluation, a share of what both sides have left.
    fn share(&self)->f64{
        1./self.s.mechs.iter().filter(|m|m.alive).map(|m|f64::from(bot_sim::displace::remaining_points(m))).sum::<f64>().max(1.)
    }
    fn queen_point(&self)->f64{f64::from(self.cfg.w[fast::W_IN]*self.cfg.w[fast::W_MASC])}
}

pub struct Result{
    pub path:(MoveCandidate,bool,bool),
    pub ballot:Option<policy::Ballot>,
    pub counts:[usize;4],
}
/// `FastPre` holds everything before the sampled evaluation, which is the only use of `seed`.
pub enum FastPre{Move(MoveCandidate),Mixture(council_move::exposure::Distribution),Judge{share:f64,ids:Vec<usize>,cands:Vec<MoveCandidate>,p:Vec<f64>,q:Vec<f64>,units:Vec<Vec<Mech>>}}
fn fast_pre(s:&PublicState,seed:u64,cache:&FastCache,legal:Vec<MoveCandidate>,sample:bool)->FastPre{
    let mut plan=Decision::with_menu(s,seed,true,legal);
    let fq=super::council_model();if fq==2{plan.cfg.roll_k=1;}   // the fast vote's variant in playouts (0 = exact)
    if plan.legal.len()<=1{return FastPre::Move(plan.control(None))}
    if fq == 1 {
        plan.scratch.pairs = cache.lock().unwrap().pairs.pop().unwrap_or_default();
        plan.scratch.pairs.prepare(&s.board, &s.mechs, &plan.cfg);
        let saved = sample.then(|| fast::RANK_LOG.with(|slot| slot.replace(Some(Default::default()))));
        let chosen = plan.control(None);
        cache.lock().unwrap().pairs.push(std::mem::take(&mut plan.scratch.pairs));
        if let Some(previous) = saved {
            let (first, second, _) = fast::RANK_LOG.with(|slot| slot.replace(previous).unwrap());
            if let Some(d) = council_move::exposure::distribution(
                &s.mechs[s.actor()], &plan.legal, &first, &second, chosen
            ) { return FastPre::Mixture(d); }
        }
        return FastPre::Move(chosen);
    }
    plan.control(None);
    let mut scores=vec![];let (mut best,mut held)=(f64::NEG_INFINITY,0);
    for id in plan.scratch.ids.clone(){let v=plan.queen_score(id);scores.push((id,v));}
    for (id,v) in plan.held(&scores){if v>best{held=id;best=v;}}
    let first=super::pretender::choose_from(s,&plan.legal);
    let fi=plan.legal.iter().position(|&m|m==first).unwrap();
    if fi==held{return FastPre::Move(plan.legal[held])}
    let mut ids=vec![fi,held];ids.sort_unstable();plan.with_plain(&mut ids);
    let p=ids.iter().map(|&id|bot_sim::bot::score_move_candidate(&s.board,&s.mechs,s.actor(),&plan.legal[id]) as f64).collect();
    let q=ids.iter().map(|&id|scores.iter().find(|x|x.0==id).map_or_else(||f64::from(plan.queen_score(id)),|v|f64::from(v.1))).collect();
    let (p,q)=(plan.weigh(&ids,p,1.05),plan.weigh(&ids,q,plan.queen_point()));
    let units=ids.iter().map(|&id|{
        if !plan.forecasts.iter().any(|v|v.id==id){
            fast::project(plan.s,&plan.legal[id],&mut plan.scratch,&plan.cfg);
            plan.forecasts.push(Forecast{id,units:plan.scratch.roll_mechs.clone(),score:None});
        }
        plan.forecasts.iter().find(|v|v.id==id).unwrap().units.clone()
    }).collect();
    FastPre::Judge{share:plan.share(),cands:ids.iter().map(|&i|plan.legal[i]).collect(),ids,p,q,units}
}
/// The deciding thread's playout cache, shared with its workers.
pub type FastCache=std::sync::Arc<std::sync::Mutex<FastStore>>;
/// The cache's key is the print of a position's units and the rest of `council_move::cache_key`. Printing eight units for
/// every simulated move took a twelfth of a decision, so each state of a unit is printed once and numbered: two states
/// get the same number exactly when they print alike, and a position's key is its units' numbers and the rest.
#[derive(Default)]
pub struct FastStore{
    pairs: Vec<fast::PairTable>,
    kept:std::collections::HashMap<(Vec<u32>,String),std::sync::Arc<FastPre>>,
    /// Length of the printed keys of `kept`, as if they had been written out.
    bytes:usize,
    numbers:std::collections::HashMap<String,u32>,
    lengths:Vec<usize>,
    /// States already numbered, found without printing them.
    seen:std::collections::HashMap<u64,Vec<(Mech,u32)>>,
}
impl FastStore{
    fn clear(&mut self){self.pairs.clear();self.kept.clear();self.bytes=0;self.numbers.clear();self.lengths.clear();self.seen.clear();}
    /// The units' numbers and the length of their print as a list.
    fn number(&mut self,units:&[Mech])->(Vec<u32>,usize){
        let mut ids=Vec::with_capacity(units.len());
        let mut length=2+2*units.len().saturating_sub(1);
        for m in units{
            let glance=u64::from(m.id)|(m.pos.x as u16 as u64)<<8|(m.pos.y as u16 as u64)<<24|u64::from(m.facing)<<40|u64::from(m.prone)<<43
                |u64::from(m.alive)<<44|u64::from(m.moved_this_turn)<<45|(m.heat as u16 as u64)<<46
                ^(u64::from(m.hexes_moved)|u64::from(m.total_armor() as u32)<<8|u64::from(m.pilot_hits)<<24).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            let row=self.seen.entry(glance).or_default();
            let id=match row.iter().find(|x|x.0==*m){
                Some(x)=>x.1,
                None=>{
                    let text=format!("{m:?}");
                    let id=match self.numbers.get(&text){
                        Some(&id)=>id,
                        None=>{let id=self.lengths.len() as u32;self.lengths.push(text.len());self.numbers.insert(text,id);id}
                    };
                    row.push((*m,id));id
                }
            };
            ids.push(id);length+=self.lengths[id as usize];
        }
        (ids,length)
    }
}
thread_local!{static FAST_CACHE:std::cell::RefCell<FastCache>=std::cell::RefCell::new(Default::default());}
pub fn fast_cache_handle()->FastCache{FAST_CACHE.with(|c|c.borrow().clone())}
pub fn fast_cache_adopt(h:FastCache){FAST_CACHE.with(|c|*c.borrow_mut()=h)}
/// Key bytes kept per search decision; beyond this, new states are computed but not stored.
const FAST_CACHE_BYTES:usize=48<<20;
pub fn fast_cache_clear(){FAST_CACHE.with(|c|{let c=c.borrow();c.lock().unwrap().clear();})}
/// Same move as `fast_choose(s,seed)` for every state and seed.
pub fn fast_choose_cached(s:&PublicState,seed:u64)->MoveCandidate{
    with_legal(s, seed, false, || s.legal())
}
pub(super) fn with_legal(s:&PublicState,seed:u64,sample:bool,legal: impl FnOnce() -> Vec<MoveCandidate>)->MoveCandidate{
    let (units,mut rest)=super::council_move::cache_key(s).expect("invalid projected movement state");
    if sample { rest.push_str("|mixture"); }
    let cache=fast_cache_handle();
    let (key,length,hit)={
        let mut c=cache.lock().unwrap();
        let (ids,length)=c.number(&units);
        let (key,length)=((ids,rest),length);
        let length=length+key.1.len();
        let hit=c.kept.get(&key).cloned();
        (key,length,hit)
    };
    let pre=match hit{Some(x)=>x,None=>{
        let x=std::sync::Arc::new(fast_pre(s,seed,&cache,legal(),sample));
        let length=length+match &*x { FastPre::Mixture(d)=>d.bytes(), _=>0 };
        {let mut c=cache.lock().unwrap();if !c.kept.contains_key(&key)&&c.bytes+length<=FAST_CACHE_BYTES{c.bytes+=length;c.kept.insert(key,x.clone());}}
        x}};
    match &*pre{
        FastPre::Move(m)=>*m,
        FastPre::Mixture(d)=>d.draw(seed),
        FastPre::Judge{share,ids,cands,p,q,units}=>{
            let r:Vec<f64>=units.iter().map(|u|{
                let mut projection=PublicState{board:s.board.clone(),order:vec![],focus:s.focus,mechs:u.clone()};
                let v=super::council_move::forecast_score(&mut projection,s.team(),seed,32);
                assert!(v.is_finite());v
            }).collect();
            let mut r:Vec<(f64,usize)>=r.into_iter().zip(0..).collect();
            bot_sim::boosters::weigh(&s.mechs[s.actor()],cands,&mut r,None,*share,|x|x);
            let w=policy::decide(ids,&vec![p.clone(),q.clone(),r.into_iter().map(|x|x.0).collect()]);
            cands[ids.iter().position(|&i|i==w).unwrap()]
        }
    }
}
pub fn choose(s:&PublicState,seed:u64,cache:bool)->Result{
    choose_menu(s,seed,cache,s.legal())
}
pub(super) fn ranked_menu(s:&PublicState,seed:u64,k:usize,legal:&[MoveCandidate])->Vec<usize>{
    #[cfg(feature="check_hits")]
    assert_eq!(legal, &s.legal()[..]);
    rank_decision(Decision::with_menu(s,seed,false,legal.to_vec()),k)
}
pub(super) fn choose_menu(s:&PublicState,seed:u64,cache:bool,legal:Vec<MoveCandidate>)->Result{
    // Untimed simulation callers require a move. A timed caller discards the
    // cancelled simulation, including its placeholder, before publishing.
    let first = legal.first().copied();
    checked_menu(s,seed,cache,legal).unwrap_or_else(|_| Result {
        path:(first.expect("empty movement menu"),false,false),ballot:None,counts:[0;4]
    })
}

pub(super) fn checked_menu(s:&PublicState,seed:u64,cache:bool,legal:Vec<MoveCandidate>)
    -> std::result::Result<Result, &'static str>
{
    #[cfg(feature="check_hits")]
    assert_eq!(legal,s.legal());
    let mut plan=Decision::with_menu(s,seed,cache,legal);
    if plan.legal.len()<=1{
        return Ok(Result{path:(plan.control(None),false,false),ballot:None,counts:[0;4]});
    }
    let lap=audit::lap();
    plan.control(None);
    // A cancelled rank-only pass can return before it fills scratch.ids.
    ponder::check()?;
    let mut scores=vec![];
    let mut best=f64::NEG_INFINITY;
    let mut held=0;
    for id in plan.scratch.ids.clone(){
        ponder::check()?;
        let v=plan.queen_score(id);
        assert!(v.is_finite());
        scores.push((id,v));
    }
    let shown=plan.held(&scores);
    for &(id,v) in &shown{if v>best{held=id;best=v;}}
    assert!(!scores.is_empty());
    audit::add(1,lap);
    let first=audit::timed(0,||pretender::choose_from(s,&plan.legal));
    let lap=audit::lap();
    let mut spatial=proposer::propose_menu(s,std::mem::take(&mut plan.legal));
    plan.legal=spatial.legal;
    if plan.legal.iter().all(|m|m.dest==plan.legal[0].dest){spatial.finalists.truncate(2);}
    plan.with_plain(&mut spatial.finalists);
    let marks=plan.checked_marks(&spatial.finalists)?;
    let proposer=spatial.finalists.iter().copied().zip(plan.weigh(&spatial.finalists,marks,plan.share()))
       .reduce(|a,b|if b.1>a.1||(a.1==b.1&&b.0<a.0){b}else{a}).unwrap().0;
    audit::add(2,lap);
    let lap=audit::lap();
    if audit::on(){for &i in &spatial.finalists{audit::offer(s.actor(),&plan.legal[i],audit::FINAL,0);}}
    let picks=[first,plan.legal[held],plan.legal[proposer]]
       .map(|mv|plan.legal.iter().position(|&m|m==mv).unwrap());
    let mut ids=picks.to_vec();ids.sort_unstable();ids.dedup();plan.with_plain(&mut ids);
    let p=ids.iter().map(|&id|bot_sim::bot::score_move_candidate(&s.board,&s.mechs,s.actor(),&plan.legal[id]) as f64).collect();
    let q=ids.iter().map(|&id|scores.iter().find(|x|x.0==id).map_or_else(||plan.queen_score(id),|v|v.1)as f64).collect();
    let r=plan.checked_marks(&ids)?;
    let (p,q,r)=(plan.weigh(&ids,p,1.05),plan.weigh(&ids,q,plan.queen_point()),plan.weigh(&ids,r,plan.share()));
    // BOT_VOTE_JUDGES: 0 = three equal judges, 1 = proposer mark r counted twice, 2 = Pretender's score p dropped and r
    // counted twice.
    static MODE:std::sync::OnceLock<u8>=std::sync::OnceLock::new();
    let rows=match *MODE.get_or_init(||std::env::var("BOT_VOTE_JUDGES").ok().and_then(|v|v.parse().ok()).unwrap_or(DEFAULT_VOTE_JUDGES)){
        1=>vec![p,q,r.clone(),r],2=>vec![q,r.clone(),r],_=>vec![p,q,r]};
    let winner=policy::decide(&ids,&rows);
    audit::add(3,lap);
    let m=plan.cfg.memo.borrow();
    Ok(Result{path:(plan.legal[winner],true,plan.legal[winner]!=plan.legal[held]),
            ballot:Some(policy::Ballot{stage:policy::classification(s),picks,ids,scores:rows,winner}),
            counts:[plan.evaluations,plan.reuses,m.hit,m.miss]})
}

/// Like ranked(), but keep the one-ply tail to fill a requested minimum.
pub fn floor_order(s: &PublicState, seed: u64, floor: usize) -> Vec<usize> {
    let mut d = Decision::new(s, seed, true);
    if d.legal.len() <= 1 { return (0..d.legal.len()).collect(); }
    d.cfg.roll_k = floor.min(64);
    d.cfg.top_k = floor.clamp(12, 64);
    d.control(None);
    let mut order = std::mem::take(&mut d.scratch.ids);
    order.extend(std::mem::take(&mut d.scratch.scored).into_iter().map(|x| x.1));
    order
}
