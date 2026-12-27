// The command line of the runner.
use super::*;

const USAGE: &str = "\
play game <start file> <bot 1> <bot 2> --data <MegaMek data folder> [--seed N] [--rounds N] [--log FILE]
          [--loadouts draw]
play batch <start file or folder> <bot 1> <bot 2> --data <MegaMek data folder> [--games N] [--seed N] [--rounds N]
           [--threads N] [--out FILE] [--loadouts draw]
play designs --data <MegaMek data folder>

game     plays one game and prints the result. --log writes every action; `--log -` prints them.
batch    plays --games games (default 20) over all start files and prints a table. The bots change sides after every
         game, with the same dice. --out writes one line a game.
designs  lists the unit files that can play.

--loadouts draw puts other munitions into some ammunition bins, by the seed; it needs the rule switch MUNITIONS.

Bots: queen, council, starter. The default seed is 1 and the round limit 150.";

struct Options { words: Vec<String>, named: Vec<(String, String)> }

impl Options {
    fn read(allowed: &[&str]) -> R<Options> {
        let mut out = Options { words: vec![], named: vec![] };
        let mut args = env::args().skip(2);
        while let Some(a) = args.next() {
            if let Some(name) = a.strip_prefix("--") {
                if !allowed.contains(&name) { return Err(format!("unknown option {a}\n\n{USAGE}")); }
                out.named.push((name.into(), args.next().ok_or(format!("{a} needs a value"))?));
            } else { out.words.push(a); }
        }
        Ok(out)
    }
    fn get(&self, name: &str) -> Option<&str> { self.named.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.as_str()) }
    fn number<T: FromStr>(&self, name: &str, default: T) -> R<T> { self.get(name).map_or(Ok(default), number) }
    fn data(&self) -> R<PathBuf> {
        let data = PathBuf::from(self.get("data").ok_or("--data must name MegaMek's data folder")?);
        if data.join("mekfiles").is_dir() { Ok(data) } else { Err(format!("{} has no folder mekfiles", data.display())) }
    }
    fn loadouts(&self) -> R<bool> {
        match self.get("loadouts") { None => Ok(false), Some("draw") => Ok(true), Some(x) => Err(format!("--loadouts {x}: only `draw` is known")) }
    }
    /// The start and the two bots.
    fn three(&self) -> R<(&Path, [String; 2])> {
        let [start, a, b] = &self.words[..] else { return Err(USAGE.into()) };
        for name in [a, b] {
            if !known(name) { return Err(format!("no bot named {name}; there are queen, council, {}", player::OWN.join(", "))); }
        }
        Ok((Path::new(start), [a.clone(), b.clone()]))
    }
}

pub fn run() {
    let done = match env::args().nth(1).as_deref() {
        Some("game") => game(),
        Some("batch") => batch(),
        Some("designs") => designs(),
        _ => Err(USAGE.into()),
    };
    if let Err(e) = done {
        eprintln!("{e}");
        std::process::exit(2);
    }
}

fn game() -> R<()> {
    let o = Options::read(&["data", "seed", "rounds", "log", "loadouts"])?;
    let (path, bots) = o.three()?;
    let start = start::load(path, &o.data()?)?;
    let setup = Setup { bots, seed: o.number("seed", 1)?, rounds: o.number("rounds", 150)?, log: o.get("log").is_some(), loadouts: o.loadouts()? };
    let p = play(&start, &setup)?;
    let mut text = p.log.join("\n");
    text.push('\n');
    match o.get("log") {
        Some("-") => print!("{text}"),
        Some(file) => fs::write(file, text).map_err(|e| format!("{file}: {e}"))?,
        None => {}
    }
    let result = match p.outcome {
        Outcome::Side(i) => format!("{} (side {}) wins", setup.bots[i], i + 1),
        Outcome::Draw => "draw".into(),
        Outcome::Unresolved => "unresolved".into(),
    };
    println!("{result} after {} rounds{}{}", p.rounds, if p.note.is_empty() { "" } else { ": " }, p.note);
    println!("seed {}, digest {:016x}, {:.1} s", setup.seed, p.digest, p.seconds);
    Ok(())
}

fn batch() -> R<()> {
    let o = Options::read(&["data", "seed", "rounds", "games", "threads", "out", "loadouts"])?;
    let (path, bots) = o.three()?;
    let data = o.data()?;
    let mut files = vec![path.to_path_buf()];
    if path.is_dir() {
        files = fs::read_dir(path).map_err(|e| e.to_string())?.filter_map(|e| e.ok()).map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "txt")).collect();
        files.sort();
    }
    let starts = files.iter().map(|f| start::load(f, &data)).collect::<R<Vec<_>>>()?;
    if starts.is_empty() { return Err(format!("{} holds no .txt start files", path.display())); }
    let games: usize = o.number("games", 20)?;
    let threads: usize = o.number("threads", std::thread::available_parallelism().map_or(1, |n| n.get() / 2))?.max(1);
    let (seed, rounds): (u64, u32) = (o.number("seed", 1)?, o.number("rounds", 150)?);
    let loadouts = o.loadouts()?;
    let mut file = match o.get("out") {
        Some(f) => Some(fs::File::create(f).map_err(|e| format!("{f}: {e}"))?),
        None => None,
    };
    if let Some(f) = &mut file { writeln!(f, "game\tstart\tside1\tside2\tseed\tresult\trounds\tseconds\tdigest\tnote").map_err(|e| e.to_string())?; }

    let t = Instant::now();
    let (next, rows, file) = (AtomicUsize::new(0), Mutex::new(vec![]), Mutex::new(file));
    std::thread::scope(|scope| for _ in 0..threads.min(games) {
        scope.spawn(|| loop {
            let k = next.fetch_add(1, Ordering::Relaxed);
            if k >= games { return; }
            // Two games a pair: the same start and dice, the bots on changed sides.
            let (pair, swap) = (k / 2, k % 2 == 1);
            let start = &starts[pair % starts.len()];
            let sides = if swap { [bots[1].clone(), bots[0].clone()] } else { bots.clone() };
            // At most 53 bits, so that spreadsheets keep every digit.
            let setup = Setup { bots: sides, seed: mix(seed, pair as u64) >> 11, rounds, log: false, loadouts };
            let p = play(start, &setup).unwrap_or_else(|note| Played { outcome: Outcome::Unresolved, rounds: 0, note, digest: 0, log: vec![], seconds: 0.0 });
            let result = match p.outcome { Outcome::Side(i) => (i + 1).to_string(), Outcome::Draw => "draw".into(), Outcome::Unresolved => "unresolved".into() };
            if let Some(f) = file.lock().unwrap().as_mut() {
                let note = p.note.replace(['\t', '\r', '\n'], " ");
                if let Err(e) = writeln!(f, "{}\t{}\t{}\t{}\t{}\t{result}\t{}\t{:.2}\t{:016x}\t{note}", k + 1, start.name, setup.bots[0], setup.bots[1],
                    setup.seed, p.rounds, p.seconds, p.digest) { eprintln!("the result file: {e}"); }
            }
            let mut rows = rows.lock().unwrap();
            rows.push((k, swap, p));
            if rows.len() % 20 == 0 { eprintln!("{} of {games} games, {:.0} s", rows.len(), t.elapsed().as_secs_f64()); }
        });
    });
    let mut rows = rows.into_inner().unwrap();
    rows.sort_by_key(|r| r.0);
    // wins[bot][side]
    let (mut wins, mut draws, mut open) = ([[0u32; 2]; 2], 0, 0);
    for (_, swap, p) in &rows {
        match p.outcome { Outcome::Side(i) => wins[i ^ usize::from(*swap)][i] += 1, Outcome::Draw => draws += 1, Outcome::Unresolved => open += 1 }
    }
    let percent = |n: u32| 100.0 * f64::from(n) / games.max(1) as f64;
    println!("{games} games on {} starts, seed {seed}\n", starts.len());
    println!("{:<14}{:>6}{:>8}{:>12}{:>12}", "", "games", "share", "on side 1", "on side 2");
    for b in 0..2 {
        let n = wins[b][0] + wins[b][1];
        println!("{:<14}{n:>6}{:>7.1}%{:>12}{:>12}", format!("{} wins", bots[b]), percent(n), wins[b][0], wins[b][1]);
    }
    println!("{:<14}{draws:>6}{:>7.1}%", "draws", percent(draws));
    println!("{:<14}{open:>6}{:>7.1}%", "unresolved", percent(open));
    let n = rows.len().max(1) as f64;
    println!("\nAverage game: {:.1} rounds, {:.1} s. All games: {:.0} s with {threads} threads.", rows.iter().map(|r| f64::from(r.2.rounds)).sum::<f64>() / n,
        rows.iter().map(|r| r.2.seconds).sum::<f64>() / n, t.elapsed().as_secs_f64());
    for (k, _, p) in rows.iter().filter(|r| r.2.outcome == Outcome::Unresolved) { println!("game {}: {}", k + 1, p.note); }
    Ok(())
}

fn designs() -> R<()> {
    let o = Options::read(&["data"])?;
    let data = o.data()?;
    let root = data.join("mekfiles/meks");
    let mut files = vec![];
    walk(&root, &root, &mut files)?;
    files.sort();
    let mut n = 0;
    for (rel, _, _) in &files {
        if start::design(&root.join(rel), 0, 0).is_ok() {
            println!("mekfiles/meks/{rel}");
            n += 1;
        }
    }
    eprintln!("{n} of {} unit files can play", files.len());
    Ok(())
}
