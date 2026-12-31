// VIEW2 carries a normal, compact, actor-bound BOT2 request. Projection can
// discard free slots but may never create a turn on the real board.
fn local_request(raw: &[u8]) -> R<String> {
    let (head, frame) = std::str::from_utf8(raw).map_err(|_| "view encoding")?
        .split_once('\n').ok_or("missing view")?;
    let audit = head.starts_with("PAIR2\t");
    let _scope = if audit { None } else { Some(local_search::enter(head)?) };
    let mut input = frame.as_bytes();
    let mut s = parse(&mut input)?;
    if !audit && input.is_empty() && s.kind=="STEP" {return wire6_request(&s);}
    if !audit && s.kind=="FIRE" && s.meta.iter().any(|r|r[0]=="SIMFIRE") {
        bot_sim::alternating_turns::blind::enable();
        bot_sim::los::set_model_board(Some(&s.b));
        let phase=format!("1,{},0,0,0,0",s.round);
        let order=fire_alt(&s,turn_pool(&s)?.ok_or("missing view shooter")?,&mut input,Some(&phase))?;
        if !input.is_empty() {return Err("trailing volley data".into());}
        return Ok(order);
    }
    if !input.is_empty() || s.kind != "MOVE" || s.units[s.actor].mid_move()
        || unique_meta(&s, "SEAT")?.get(1..).is_none_or(|v| v.len()!=1 || v[0]!=s.ids[s.actor].to_string()) {
        return Err("invalid window actor".into());
    }
    // The live sequence is filtered by side, preserving relative order.
    // Anonymous slots for omitted or immobilised units are discarded.
    let mut remaining=[0usize;2];
    for (i,m) in s.units.iter().enumerate() {
        if i!=s.actor && m.alive && !m.is_immobile() && !m.moved_this_turn {
            remaining[m.team as usize]+=1;
        }
    }
    let mut slots=vec![String::from("SLOTS")];
    for row in s.meta.iter().filter(|r| r[0]=="SLOTS") {
        for side in &row[1..] {
            let n=remaining.get_mut(number::<usize>(side)?).ok_or("view side")?;
            if *n>0 {slots.push(side.clone()); *n-=1;}
        }
    }
    if remaining != [0,0] {return Err("missing projected slots".into());}
    s.meta.retain(|r|r[0]!="SLOTS");
    if slots.len()>1 {s.meta.push(slots);}
    if s.meta.iter().any(|r|r[0]=="SIMFIRE") {bot_sim::alternating_turns::blind::enable();}
    bot_sim::los::set_model_board(Some(&s.b));
    contact::set_quiet(s.quiet);
    // A cropped roster cannot decide elimination, BV or kill thresholds for
    // the whole game. Never install a local victory or deadline calculation.
    victory::set(None);
    round_limit::set(None);
    if !audit {return movement(&s,None);}
    let (state,loser)=movement_state(&s)?;
    let seed=required_seed(&s)?;
    let policy=role(&s.policy)?;
    let fields:Vec<_>=head.split('\t').collect();
    let ["PAIR2",x,y,face,mp,mode,boost,attack,victim,prone,route]=fields[..] else {return Err("pair fields".into())};
    let dest=Coord::new(number(x)?,number(y)?);
    let (face,mp,mode,boost,prone)=(number::<u8>(face)?,number::<u8>(mp)?,number::<u8>(mode)?,number::<u8>(boost)?,flag(prone)?);
    let kind=number::<u8>(attack)?;
    let target=if kind==0 {None} else {Some((kind,actor_index(&s.ids,victim)?))};
    let other=state.legal().into_iter().find(|m|m.dest==dest && m.facing==face && m.mp_spent==mp
        && m.mode as u8==mode && m.boost==boost && m.run_path.attack()==target && m.end_prone==prone
        && move_line(&s,s.actor,*m,false).is_ok_and(|reply| reply.split('\t').nth(7)
            .is_some_and(|list|list.split('|').any(|body|body==route))))
        .ok_or("translated order absent from full menu")?;
    let start=std::time::Instant::now();
    let chosen=super::bot_turn::try_move(&state,loser,seed,policy)?;
    let ms=start.elapsed().as_millis();
    if chosen.0!=s.actor {return Err("changed comparison actor".into());}
    let _plan=(policy==12).then(||queen_plan::plan().enter());
    let scores=council_move::compare_moves(&state,loser,seed,&[chosen,(s.actor,other)])?;
    Ok(format!("PAIR2\t{}\t{}\t{}\t{}\t{}", chosen.1==other,
        scores[0],scores[1],scores[0]-scores[1],ms))
}
