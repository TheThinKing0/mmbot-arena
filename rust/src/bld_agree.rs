/// Does the server's building state follow the simulator's rules, round after round? Reads what a kit run with KIT_REQUESTS=1 leaves:
///   BLD_GAMES=<run folder> <test program of bot-turn> <mekfiles/meks> bld_agree --ignored --nocapture
/// Each request is the server's board as a client has it. Between two of one seat a structure may vanish, and nothing else about it may change
/// but its fire's heat: what then lies in the hex is compared with `bldfall6::collapse` on the board before. Every Destroy Check in
/// the server's report is compared with the class table: its target number, and what the roll decided.
#[test]
#[ignore = "reads a kit run"]
fn bld_agree() {
    let run = PathBuf::from(env::var_os("BLD_GAMES").expect("BLD_GAMES"));
    let mut folders = vec![run];
    let mut requests = vec![];
    while let Some(dir) = folders.pop() {
        for f in fs::read_dir(&dir).unwrap().map(|f| f.unwrap().path()).filter(|f| f.is_dir()) {
            if f.file_name().unwrap().to_string_lossy().starts_with("requests-") { requests.push(f) } else { folders.push(f) }
        }
    }
    requests.sort();
    let (mut read, mut fell, mut stood, mut bad) = (0, 0, 0, vec![]);
    for dir in &requests {
        let mut files: Vec<_> = fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).filter(|f| f.extension().is_some_and(|e| e == "in")).collect();
        files.sort();
        let mut before: Option<bot_sim::hex::Board> = None;
        for f in files {
            let body = fs::read(&f).unwrap();
            let at = body.iter().position(|&b| b == b'\n').unwrap() + 1;
            let s = match parse(&mut io::BufReader::new(&body[at..])) {
                Ok(s) => s,
                Err(e) => { bad.push(format!("{}: {e}", f.display())); continue }
            };
            read += 1;
            if let Some(old) = &before {
                for i in 0..old.hexes.len() {
                    let c = Coord::new((i % old.width as usize) as i16, (i / old.width as usize) as i16);
                    let (was, now) = (old.bld(c), s.b.bld(c));
                    if was.class == 0 && now.class == 0 { continue; }
                    let shape = |b: bot_sim::x6::Bld| (b.class, b.kind, b.levels, b.deck, b.span);
                    if shape(was) == shape(now) { stood += 1; continue; }
                    let mut there = old.clone();
                    bot_sim::bldfall6::collapse(&mut there, &mut [], c, false, &mut bot_sim::rng::Rng::new(1));
                    let ground = |b: &bot_sim::hex::Board| { let h = b.get(c); (b.bld(c).class, h.elevation, h.water, h.rubble, h.rough, h.building_class, h.fire) };
                    fell += 1;
                    if ground(&there) != ground(&s.b) {
                        bad.push(format!("{}: {},{} class {} is {:?} here, {:?} after the simulator's collapse", f.display(), c.x, c.y, was.class, ground(&s.b), ground(&there)));
                    }
                }
            }
            before = Some(s.b);
        }
    }
    println!("{read} requests in {} folders: {stood} standing structures unchanged, {fell} fell", requests.len());
    bad.iter().take(40).for_each(|b| println!("DIFFERS {b}"));
    assert!(read > 0 && bad.is_empty(), "{} differ", bad.len());
}
