use super::*;
mod fast{
    include!("queen_cached.rs");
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
impl<'s> Decision<'s>{
    fn new(s:&'s PublicState,seed:u64,cache:bool)->Self{
        let mut cfg=fast::PlannerConfig::parse("roll=3").unwrap();
        if cache{cfg.memo.get_mut().enable(&s.mechs);}
        Self{s,legal:s.legal(),cfg,focus:s.target(s.team()),forecasts:Vec::with_capacity(6),
           scratch:fast::PlannerScratch::default(),plain:None,seed,evaluations:0,reuses:0}
    }
    fn control(&mut self,id:Option<usize>)->MoveCandidate{
        let q=&mut self.scratch;
        q.self_cands.clone_from(&self.legal);
        q.requested.clear();q.requested.extend(id);
        q.values.clear();q.ids.clear();q.rank_only=id.is_none();
        q.remaining.clear();q.remaining.extend_from_slice(&self.s.order[1..]);
        let m=fast::choose_planned_move(&self.cfg,&self.s.board,&self.s.mechs,self.s.actor(),self.focus,q);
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
        let q=position_eval::evaluate_after_moves(&mut projection,self.s.team(),self.seed,32);
        assert!(q.is_finite());
        f.score=Some(q);self.evaluations+=1;q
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
pub fn choose(s:&PublicState,seed:u64,cache:bool)->Result{
    let mut plan=Decision::new(s,seed,cache);
    if plan.legal.len()<=1{
        return Result{path:(plan.control(None),false,false),ballot:None,counts:[0;4]};
    }
    plan.control(None);
    let mut scores=vec![];
    let mut best=f64::NEG_INFINITY;
    let mut held=0;
    for id in plan.scratch.ids.clone(){
        let v=plan.queen_score(id);
        assert!(v.is_finite());
        scores.push((id,v));
    }
    let shown=plan.held(&scores);
    for &(id,v) in &shown{if v>best{held=id;best=v;}}
    assert!(!scores.is_empty());
    let first=pretender::choose(s);
    let mut spatial=proposer::propose(s);
    assert_eq!(plan.legal,spatial.legal);
    if plan.legal.iter().all(|m|m.dest==plan.legal[0].dest){spatial.finalists.truncate(2);}
    plan.with_plain(&mut spatial.finalists);
    let marks=spatial.finalists.iter().map(|&i|plan.mark(i)).collect();
    let proposer=spatial.finalists.iter().copied().zip(plan.weigh(&spatial.finalists,marks,plan.share()))
       .reduce(|a,b|if b.1>a.1||(a.1==b.1&&b.0<a.0){b}else{a}).unwrap().0;
    let picks=[first,plan.legal[held],plan.legal[proposer]]
       .map(|mv|plan.legal.iter().position(|&m|m==mv).unwrap());
    let mut ids=picks.to_vec();ids.sort_unstable();ids.dedup();plan.with_plain(&mut ids);
    let p=ids.iter().map(|&id|bot_sim::bot::score_move_candidate(&s.board,&s.mechs,s.actor(),&plan.legal[id]) as f64).collect();
    let q=ids.iter().map(|&id|scores.iter().find(|x|x.0==id).map_or_else(||plan.queen_score(id),|v|v.1)as f64).collect();
    let r=ids.iter().map(|&id|plan.mark(id)).collect();
    let rows=vec![plan.weigh(&ids,p,1.05),plan.weigh(&ids,q,plan.queen_point()),plan.weigh(&ids,r,plan.share())];
    let winner=policy::decide(&ids,&rows);
    let m=plan.cfg.memo.borrow();
    Result{path:(plan.legal[winner],true,plan.legal[winner]!=plan.legal[held]),
            ballot:Some(policy::Ballot{stage:policy::classification(s),picks,ids,scores:rows,winner}),
            counts:[plan.evaluations,plan.reuses,m.hit,m.miss]}
}
