// The planner's two-ply ranking of its best k moves, best first. `base_cfg()` is the module's extra planner
// configuration ("" for the plain vote).
pub fn ranked(s:&PublicState,seed:u64,k:usize)->Vec<usize>{
    rank_decision(Decision::new(s,seed,false),k)
}
fn rank_decision(mut d:Decision<'_>,k:usize)->Vec<usize>{
    if d.legal.len()<=1{return vec![]}
    let mut cfg=fast::PlannerConfig::parse(&format!("{},roll={},top_k={}",base_cfg(),k.clamp(1,64),k.clamp(12,64))).unwrap();
    cfg.memo.get_mut().enable(&d.s.mechs);
    d.cfg=cfg;d.control(None);
    d.scratch.ids.clone()
}
/// One-ply evaluate_move order of all legal moves, best first, and the ballot rows (p, q, r) for `ids`.
pub fn info(s:&PublicState,seed:u64,ids:&[usize])->(Vec<(f32,usize)>,Vec<[f64;3]>){
    let mut d=Decision::new(s,seed,true);
    if d.legal.len()<=1{return (vec![],vec![])}
    d.control(None);
    let one=d.scratch.scored.clone();
    let rows=ids.iter().map(|&id|[bot_sim::bot::score_move_candidate(&s.board,&s.mechs,s.actor(),&d.legal[id]) as f64,
        f64::from(d.queen_score(id)),d.mark(id)]).collect();
    (one,rows)
}
/// The fast vote: the ballot without the proposer's offer. Two proposals, judged by p, q and r; if they agree the
/// judges are skipped.
pub fn fast_choose(s:&PublicState,seed:u64)->MoveCandidate{
    let mut plan=Decision::new(s,seed,true);
    if plan.legal.len()<=1{return plan.control(None)}
    plan.control(None);
    let mut scores=vec![];let (mut best,mut held)=(f64::NEG_INFINITY,0);
    for id in plan.scratch.ids.clone(){let v=plan.queen_score(id);scores.push((id,v));}
    for (id,v) in plan.held(&scores){if v>best{held=id;best=v;}}
    let first=pretender::choose(s);
    let fi=plan.legal.iter().position(|&m|m==first).unwrap();
    if fi==held{return plan.legal[held]}
    let mut ids=vec![fi,held];ids.sort_unstable();plan.with_plain(&mut ids);
    let p=ids.iter().map(|&id|bot_sim::bot::score_move_candidate(&s.board,&s.mechs,s.actor(),&plan.legal[id]) as f64).collect();
    let q=ids.iter().map(|&id|scores.iter().find(|x|x.0==id).map_or_else(||f64::from(plan.queen_score(id)),|v|f64::from(v.1))).collect();
    let r=ids.iter().map(|&id|plan.mark(id)).collect();
    let rows=vec![plan.weigh(&ids,p,1.05),plan.weigh(&ids,q,plan.queen_point()),plan.weigh(&ids,r,plan.share())];
    plan.legal[policy::decide(&ids,&rows)]
}
