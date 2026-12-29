// Fixed-budget movement diagnostics. One file per worker, replaced at each decision.
// All orders use a zero-based actor in the public roster and the complete path key.
thread_local! {
    static RECORD: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

fn output() -> Option<&'static PathBuf> {
    static PATH: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| env::var_os("BOT_MOVEMENT_TRACE").map(PathBuf::from)).as_ref()
}

pub(super) fn tracing() -> bool { output().is_some() }

pub(super) fn pilot(i: usize, m: &MoveCandidate, seed: u64, score: f64) {
    use std::fmt::Write;
    RECORD.with(|r| writeln!(r.borrow_mut(), "B\t{}\t{seed}\t{score}", order(i, m)).unwrap());
}

pub(super) fn replacement(parent: usize, removed: usize, added: usize) {
    use std::fmt::Write;
    RECORD.with(|r| writeln!(r.borrow_mut(), "R\t{parent}\t{removed}\t{added}").unwrap());
}

// First successful-device branch, first matched sample. Report the actual
// simulated firing hexes and shared targets. Neither plan promises a helper.
thread_local! {
    static FIRST: std::cell::RefCell<Option<(String,u64)>> = const { std::cell::RefCell::new(None) };
}
pub(super) fn first_order(actor: usize, m: &MoveCandidate, seed: u64) {
    FIRST.with(|x| x.replace(Some((order(actor, m), seed))));
}
pub(super) fn exchange(s: &PublicState, shots: &[WeaponDeclaration]) {
    use std::fmt::Write;
    let Some((key, seed)) = FIRST.with(|x| x.take()) else { return };
    RECORD.with(|r| {
        let mut out = r.borrow_mut();
        write!(out, "T\t{key}\t{seed}").unwrap();
        for (i, m) in s.mechs.iter().enumerate() {
            write!(out, "\t{i},{},{},{},{}", m.team, m.pos.x, m.pos.y, m.facing).unwrap();
            for a in shots.iter().filter(|a| a.attacker_idx == i && a.weapon_mask != 0) {
                if a.weapon_mask != a.secondary_weapon_mask { write!(out, ",{}", a.target_idx).unwrap(); }
                if let Some(t) = a.secondary_target_idx.filter(|_| a.secondary_weapon_mask != 0) {
                    write!(out, ",{t}").unwrap();
                }
            }
        }
        out.push('\n');
    });
}

fn order(i: usize, m: &MoveCandidate) -> String {
    format!("{i}:{}:{}", m.key(), u8::from(m.entered_water))
}

pub(super) fn source(i: usize, m: &MoveCandidate, name: &str) {
    use std::fmt::Write;
    RECORD.with(|r| writeln!(r.borrow_mut(), "S\t{}\t{name}", order(i, m)).unwrap());
}

pub(super) fn ranking(s: &PublicState, legal: &[MoveCandidate], k: usize, choices: &[MoveCandidate]) {
    use std::fmt::Write;
    let i = s.actor();
    let (one, two, plain) = vote_weighted::RANK_LOG.with(|x| x.take().unwrap());
    let mut first = vec![(0, 0.); legal.len()];
    let mut reply = first.clone();
    for (n, (score, j)) in one.into_iter().enumerate() { first[j] = (n + 1, score); }
    for (n, (score, j)) in two.into_iter().enumerate() { reply[j] = (n + 1, score); }
    RECORD.with(|r| {
        let mut out = r.borrow_mut();
        writeln!(out, "U\t{i}\t{k}\t{}\t{}", s.mechs[i].id, u8::from(s.mechs[i].mid_move())).unwrap();
        for (j, m) in legal.iter().enumerate() {
            let (a, x) = first[j];
            let (b, y) = reply[j];
            let charge = m.run_path.attack().map_or(-1, |(kind, target)| i32::from(kind)*1000 + target as i32);
            writeln!(out, "L\t{}\t{a}\t{x}\t{b}\t{y}\t{}\t{}\t{}\t{}\t{charge}\t{}",
                     order(i, m), u8::from(plain == Some(j)), u8::from(choices.contains(m)),
                     m.tmm(), m.x6().charge_weapon, bot_sim::fall_risk::price(&s.board, &s.mechs, i, m)).unwrap();
        }
    });
}

pub(super) fn record(f: &Field, candidates: &[(usize, MoveCandidate)], pick: usize, trace: &[(usize,u64,u64)]) {
    use std::fmt::Write;
    let mut out = RECORD.with(|r| r.take());
    writeln!(out, "P\t{pick}\t{}\t{}", f.seed, search_plan::plan().ends).unwrap();
    for (j, &(i, m)) in candidates.iter().enumerate() {
        writeln!(out, "C\t{j}\t{}", order(i, &m)).unwrap();
    }
    for &(j, seed, bits) in trace {
        writeln!(out, "D\t{j}\t{seed}\t{}", f64::from_bits(bits)).unwrap();
    }
    // The caller selects orders before seeing these dice. Never inject them into the menu.
    if let Some(path) = env::var_os("BOT_MOVEMENT_PAIRS") {
        let input = fs::read_to_string(path).unwrap();
        let mut lines = input.lines();
        let mut head = lines.next().unwrap().split_whitespace();
        let family: u64 = head.next().unwrap().parse().unwrap();
        let n: usize = head.next().unwrap().parse().unwrap();
        let wanted: std::collections::HashSet<_> = lines.collect();
        let mut moves = vec![candidates[pick]];
        for (i, _, legal) in units(f) {
            for m in legal {
                if wanted.contains(order(i, &m).as_str()) && !moves.contains(&(i, m)) {
                    moves.push((i, m));
                }
            }
        }
        let mut rng = Rng::new(family ^ 0x97eb_19bc_b524_7a53);
        let seeds: Vec<_> = (0..n).map(|_| rng.next_u64()).collect();
        assert!(seeds.iter().all(|z| !trace.iter().any(|x| x.1 == *z)));
        let fresh = std::sync::Mutex::new(Menus::default());
        let field = Field { menus: &fresh, ..*f };
        match rolled(&field, &moves, &seeds, 0, n, None) {
            Ok(scores) => {
                for ((i, m), values) in moves.iter().zip(scores) {
                    write!(out, "J\t{}", order(*i, m)).unwrap();
                    for v in values { write!(out, "\t{v}").unwrap(); }
                    out.push('\n');
                }
            }
            Err(e) => writeln!(out, "E\t{e}").unwrap(),
        }
    }
    fs::write(output().unwrap(), out).unwrap();
}
