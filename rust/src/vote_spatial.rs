// The weighted vote with the evaluator and proposer of spatial_*.rs as its spatial voice.
// `spatial_choose`: these alone.
use super::*;
mod fast{
    include!("queen_cached_weights.rs");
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
    seed:u64,
    evaluations:usize,
    reuses:usize,
}
impl<'s> Decision<'s>{
    fn new(s:&'s PublicState,seed:u64,cache:bool)->Self{
        let mut cfg=fast::PlannerConfig::parse(&format!("roll=3,{}",base_cfg())).unwrap();
        if cache{cfg.memo.get_mut().enable(&s.mechs);}
        Self{s,legal:s.legal(),cfg,focus:s.target(s.team()),forecasts:Vec::with_capacity(6),
           scratch:fast::PlannerScratch::default(),seed,evaluations:0,reuses:0}
    }
    fn control(&mut self,id:Option<usize>)->MoveCandidate{
        let q=&mut self.scratch;
        q.self_cands.clone_from(&self.legal);
        q.requested.clear();q.requested.extend(id);
        q.values.clear();q.ids.clear();q.rank_only=id.is_none();
        q.remaining.clear();q.remaining.extend_from_slice(&self.s.order[1..]);
        fast::choose_planned_move(&self.cfg,&self.s.board,&self.s.mechs,self.s.actor(),self.focus,q)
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
        let q=spatial_eval::evaluate_after_moves(&mut projection,self.s.team(),self.seed,32);
        assert!(q.is_finite());
        f.score=Some(q);self.evaluations+=1;q
    }
}

pub struct Result{
    pub path:(MoveCandidate,bool,bool),
    pub ballot:Option<policy::Ballot>,
    pub counts:[usize;4],
}
pub fn choose(s:&PublicState,seed:u64,cache:bool)->Result{
    let mut plan=Decision::new(s,seed,cache);
    if plan.legal.len()<=1{
        return Result{path:(plan.control(None),false,false),ballot:None,counts:[0;4]};
    }
    plan.control(None);
    let mut scores=vec![];
    let mut best=f32::NEG_INFINITY;
    let mut held=0;
    for id in plan.scratch.ids.clone(){
        let v=plan.queen_score(id);
        assert!(v.is_finite());
        scores.push((id,v));
        if v>best{held=id;best=v;}
    }
    assert!(!scores.is_empty());
    let first=pretender::choose(s);
    let mut spatial=spatial_proposer::propose(s);
    assert_eq!(plan.legal,spatial.legal);
    if plan.legal.iter().all(|m|m.dest==plan.legal[0].dest){spatial.finalists.truncate(2);}
    let proposer=spatial.finalists.iter().map(|&i|(i,plan.mark(i)))
       .reduce(|a,b|if b.1>a.1||(a.1==b.1&&b.0<a.0){b}else{a}).unwrap().0;
    let picks=[first,plan.legal[held],plan.legal[proposer]]
       .map(|mv|plan.legal.iter().position(|&m|m==mv).unwrap());
    let mut ids=picks.to_vec();ids.sort_unstable();ids.dedup();
    let p=ids.iter().map(|&id|bot_sim::bot::score_move_candidate(&s.board,&s.mechs,s.actor(),&plan.legal[id]) as f64).collect();
    let q=ids.iter().map(|&id|scores.iter().find(|x|x.0==id).map_or_else(||plan.queen_score(id),|v|v.1)as f64).collect();
    let r:Vec<f64>=ids.iter().map(|&id|plan.mark(id)).collect();
    // BOT_VOTE_JUDGES: 0 = three equal judges, 1 = proposer mark r counted twice, 2 = Pretender's score p dropped and r
    // counted twice.
    static MODE:std::sync::OnceLock<u8>=std::sync::OnceLock::new();
    let rows=match *MODE.get_or_init(||std::env::var("BOT_VOTE_JUDGES").ok().and_then(|v|v.parse().ok()).unwrap_or(DEFAULT_VOTE_JUDGES)){
        1=>vec![p,q,r.clone(),r],2=>vec![q,r.clone(),r],_=>vec![p,q,r]};
    let winner=policy::decide(&ids,&rows);
    let m=plan.cfg.memo.borrow();
    Result{path:(plan.legal[winner],true,plan.legal[winner]!=plan.legal[held]),
            ballot:Some(policy::Ballot{stage:policy::classification(s),picks,ids,scores:rows,winner}),
            counts:[plan.evaluations,plan.reuses,m.hit,m.miss]}
}

/// The proposer's finalists, each forecast and scored by the evaluator; ties to the lower id.
pub fn spatial_choose(s:&PublicState,seed:u64)->MoveCandidate{
    let mut plan=Decision::new(s,seed,true);
    let mut m=spatial_proposer::propose(s);
    assert_eq!(plan.legal,m.legal);
    if m.legal.len()<=1{return m.legal[0]}
    if m.legal.iter().all(|x|x.dest==m.legal[0].dest){m.finalists.truncate(2)}
    let id=m.finalists.iter().map(|&i|(i,plan.mark(i)))
       .reduce(|a,b|if b.1>a.1||(a.1==b.1&&b.0<a.0){b}else{a}).unwrap().0;
    plan.legal[id]
}
