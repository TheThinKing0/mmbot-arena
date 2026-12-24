//! Compare the Battle Value calculator with MegaMek's own values.
//!   battle_value designs <mekfiles/meks> <designs.tsv>      every design whole, slots included (export of BvExport.java)
//!   battle_value states <mekfiles/meks> <states.tsv>        random damaged states (same export)
//!   battle_value requests <mekfiles/meks> <list of files>   the UNIT rows of recorded requests of the bridge
use bot_sim::battle_value::{Design, State, Terms};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::{env, fs, path::{Path, PathBuf}};

fn text(p: &Path) -> String { fs::read(p).unwrap().iter().map(|&b| b as char).collect() }
fn csv<T: std::str::FromStr + Default + Copy, const N: usize>(s: &str) -> [T; N] {
    let mut out = [T::default(); N];
    for (o, x) in out.iter_mut().zip(s.split(',')) { *o = x.parse().ok().unwrap(); }
    out
}
fn shots(s: &str) -> Vec<(u8, u8, u16)> {
    if s == "-" { return vec![]; }
    s.split(',').map(|b| { let v: [u16; 3] = csv(&b.replace(':', ",")); (v[0] as u8, v[1] as u8, v[2]) }).collect()
}
/// BV_UNFIXED=1: MegaMek without Core fixes 0207 and 0208, as in every recording before them.
fn fixed() -> bool { env::var("BV_UNFIXED").is_err() }
fn mask(s: &str) -> u8 { if s == "-" { 0 } else { s.parse().unwrap() } }

/// Equal at once, or with the boosters switched off, which the row does not say.
fn check(d: &Design, s: &State, java: u32) -> (u32, &'static str) {
    let v = d.value(s);
    if v == java { return (v, "equal"); }
    let off = State { boosters_on: false, ..s.clone() };
    if d.value(&off) == java { return (v, "equal with the booster off"); }
    // A limb blown off this phase: the row does not say which of its hit slots were hit in this phase.
    let lost: Vec<(usize, usize)> = (0..8).filter(|&l| s.doomed >> l & 1 != 0)
        .flat_map(|l| (0..12).map(move |i| (l, i))).filter(|&(l, i)| (s.hit[l] & !s.pending[l]) >> i & 1 != 0).take(14).collect();
    for pick in 1..1u32 << lost.len() {
        let mut same = s.clone();
        for (n, &(l, i)) in lost.iter().enumerate() { if pick >> n & 1 != 0 { same.pending[l] |= 1 << i; } }
        if d.value(&same) == java { return (v, "equal if hits on a limb lost this phase were of this phase"); }
    }
    (v, if v.abs_diff(java) == 1 { "off by one" } else { "different" })
}

fn main() {
    let a: Vec<String> = env::args().collect();
    let root = PathBuf::from(&a[2]);
    let mut count: BTreeMap<&str, u32> = BTreeMap::new();
    let mut shown = 0;
    let mut show = |line: String| { shown += 1; if shown <= 40 { println!("{line}"); } };
    if a[1] == "requests" { return requests(&a, &root); }
    let mut designs: HashMap<String, Result<Design, String>> = HashMap::new();
    let mut refused: BTreeMap<String, u32> = BTreeMap::new();
    for line in text(Path::new(&a[3])).lines() {
        let t: Vec<&str> = line.split('\t').collect();
        let d = designs.entry(t[0].into()).or_insert_with(|| Design::parse(&text(&root.join(t[0]))));
        let d = match d { Ok(d) => d, Err(e) => { *refused.entry(e.clone()).or_default() += 1; continue } };
        if a[1] == "designs" {
            let names: HashMap<&str, &str> = t[9].split(';').map(|m| { let mut p = m.split('~'); (p.next().unwrap(), p.next().unwrap()) }).collect();
            let mut java: Vec<String> = vec![];
            let mut bins = vec![];
            for s in t[8].split(',') {
                let p: Vec<&str> = s.split(':').collect();
                if let Some(e) = p[2].strip_prefix('E') {
                    java.push(format!("{}:{}:{}", p[0], p[1], names[e]));
                    bins.push((p[0].parse().unwrap(), p[1].parse().unwrap(), 1));
                }
            }
            let key = |s: &String| { let p: Vec<usize> = s.split(':').take(2).map(|x| x.parse().unwrap()).collect(); (p[0], p[1]) };
            java.sort_by_key(key);
            if java != d.layout() { *count.entry("slots differ").or_default() += 1; show(format!("SLOTS {} {:?}", t[0], java.iter().zip(d.layout()).find(|(a, b)| **a != *b))); }
            let armor = armor_of(&text(&root.join(t[0])));
            let (v, class) = check(d, &d.fresh(armor, 4, 5, bins), t[3].parse().unwrap());
            *count.entry(class).or_default() += 1;
            if class == "different" || class.starts_with("off") { show(format!("{class}: {} MegaMek {} here {v}", t[0], t[3])); }
        } else {
            let s = State { gunnery: mask(t[2]), piloting: mask(t[3]), armor: csv(t[5]), internal: csv(t[6]), hit: csv(t[10]),
                shots: shots(t[11]), breached: mask(t[12]), doomed: mask(t[13]), pending: csv(t[14]), boosters_on: true, fixed: fixed() };
            let (v, class) = check(d, &s, t[15].parse().unwrap());
            *count.entry(class).or_default() += 1;
            if class == "different" || class.starts_with("off") { show(format!("{class}: {} state {} MegaMek {} here {v}", t[0], t[1], t[15])); }
        }
    }
    println!("{} {count:?}", a[1]);
    println!("refused {}: {refused:?}", refused.values().sum::<u32>());
}

fn armor_of(text: &str) -> [u8; 11] {
    let mut out = [0; 11];
    for line in text.lines() {
        let Some((k, v)) = line.trim().split_once(':') else { continue };
        let Some(i) = ["hd armor", "ct armor", "lt armor", "rt armor", "la armor", "ra armor", "ll armor", "rl armor", "rtc armor", "rtl armor", "rtr armor"]
            .iter().position(|n| k.eq_ignore_ascii_case(n))
            .or_else(|| ["fll armor", "frl armor", "rll armor", "rrl armor"].iter().position(|n| k.eq_ignore_ascii_case(n)).map(|i| i + 4)) else { continue };
        out[i] = v.rsplit(':').next().unwrap().trim().parse().unwrap();
    }
    out
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut list: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    list.sort();
    for p in list { if p.is_dir() { files(&p, out) } else if p.extension().is_some_and(|x| x == "mtf") { out.push(p) } }
}

fn requests(a: &[String], root: &Path) {
    let mut paths = vec![];
    files(root, &mut paths);
    let mut by_name: HashMap<String, Vec<(u32, PathBuf)>> = HashMap::new();
    for p in paths {
        let t = String::from_utf8_lossy(&fs::read(&p).unwrap()).into_owned();
        let get = |k: &str| t.lines().filter_map(|l| l.split_once(':')).find(|(n, _)| n.trim().eq_ignore_ascii_case(k)).map_or("", |v| v.1.trim()).to_string();
        let (c, m) = (get("clanname"), get("model"));
        let name = get("chassis") + &if c.is_empty() { c } else { format!(" ({c})") } + &if m.is_empty() { m } else { format!(" {m}") };
        by_name.entry(name).or_default().push((armor_of(&t).iter().map(|&x| u32::from(x)).sum(), p));
    }
    let mut designs: HashMap<(String, u32), Option<Design>> = HashMap::new();
    let mut seen: HashSet<String> = HashSet::new();
    let (mut count, mut fresh, mut rows, mut requests): (BTreeMap<String, u32>, BTreeMap<&str, u32>, u64, u32) = (BTreeMap::new(), BTreeMap::new(), 0, 0);
    let mut names = HashSet::new();
    let mut shares: Vec<f64> = vec![];
    let mut whole_and_now: Vec<(String, [Terms; 3], f64, f64)> = vec![];
    let mut lowest: HashMap<String, (f64, String)> = HashMap::new();
    let mut shown: BTreeMap<String, u32> = BTreeMap::new();
    for file in fs::read_to_string(&a[3]).unwrap().lines() {
        let body = String::from_utf8_lossy(&fs::read(file).unwrap()).into_owned();
        requests += 1;
        let pending: HashMap<&str, Vec<&str>> = body.lines().filter(|l| l.starts_with("PENDING\t")).map(|l| { let t: Vec<_> = l.split('\t').collect(); (t[1], t) }).collect();
        for line in body.lines() {
            let t: Vec<&str> = line.split('\t').collect();
            if t[0] == "GONE" { *count.entry("destroyed unit, no damage in the row".into()).or_default() += 1; continue; }
            if t[0] != "UNIT" { continue; }
            rows += 1;
            let p = pending.get(t[1]);
            // The state alone, without place, heat and movement
            let key = format!("{}|{}|{}|{:?}|{:?}", t[3], t[7..9].join(" "), t[18..20].join(" "), &t[21..], p.map(|p| p[2..].join(" ")));
            if !seen.insert(key) { continue; }
            let total: u32 = t[27].parse().unwrap();
            let d = designs.entry((t[3].into(), total)).or_insert_with(|| by_name.get(t[3]).and_then(|l| l.iter().find(|x| x.0 == total))
                .and_then(|x| Design::parse(&text(&x.1)).map_err(|e| println!("REFUSED {} {e}", t[3])).ok()));
            let Some(d) = d else { *count.entry("no design".into()).or_default() += 1; continue };
            names.insert(t[3].to_string());
            let java: u32 = t[25].parse().unwrap();
            let s = State { gunnery: mask(t[7]), piloting: mask(t[8]), armor: csv(t[18]), internal: csv(t[19]), hit: csv(t[23]), shots: shots(t[24]),
                breached: mask(t[26]), doomed: p.map_or(0, |p| mask(p[2])), pending: p.map_or([0; 8], |p| csv(p[3])), boosters_on: true, fixed: fixed() };
            let start = by_name[t[3]].iter().find(|x| x.0 == total).map(|x| armor_of(&text(&x.1))).unwrap();
            let whole = d.fresh(start, s.gunnery, s.piloting, d_bins(d));
            let share = f64::from(java) / f64::from(d.value(&whole));
            let damaged = s.armor != whole.armor || s.internal != whole.internal || s.hit != [0; 8] || s.breached != 0;
            let (v, class) = check(d, &s, java);
            *count.entry(class.into()).or_default() += 1;
            if !damaged { *fresh.entry(class).or_default() += 1; } else {
                shares.push(share);
                let (w, n) = (d.terms(&whole, None), d.terms(&s, None));
                let sum = |s: &State| s.armor.iter().chain(&s.internal).map(|&x| f64::from(x)).sum::<f64>();
                whole_and_now.push((format!("{} {file} id {}", t[3], t[1]), [w, n, d.terms(&s, Some(w.heat_limit))], share, sum(&s) / sum(&whole)));
            }
            let unit = format!("{} {}", Path::new(file).parent().unwrap().display(), t[1..4].join(" "));
            let low = lowest.entry(unit).or_insert((share, String::new()));
            if share <= low.0 { *low = (share, t[3].into()); }
            if class.contains("off") || class == "different" {
                let n = shown.entry(class.into()).or_default();
                *n += 1;
                if *n <= 12 { println!("{class}: MegaMek {java} here {v} {file}\n  {line}\n  {p:?}"); }
            }
        }
    }
    if env::var("BV_LOSSES").is_ok() { losses(&whole_and_now); }
    let q = |v: &mut Vec<f64>, f: f64| { v.sort_by(f64::total_cmp); if v.is_empty() { 1.0 } else { v[((v.len() - 1) as f64 * f) as usize] } };
    println!("requests {requests}, unit rows {rows}, distinct states {}, designs {}", seen.len(), names.len());
    println!("states {count:?}\nof these undamaged {fresh:?}");
    println!("live / starting value over {} damaged states: median {:.3}, 10% {:.3}, worst {:.3}", shares.len(), q(&mut shares, 0.5), q(&mut shares, 0.1), q(&mut shares, 0.0));
    let mut low: Vec<f64> = lowest.values().map(|x| x.0).collect();
    println!("lowest value per unit and recording over {} units: median {:.3}, worst {:.3}", low.len(), q(&mut low, 0.5), q(&mut low, 0.0));
}
/// Every slot as if it held rounds: only bins are looked up.
fn d_bins(_: &Design) -> Vec<(u8, u8, u16)> { (0..8).flat_map(|l| (0..12).map(move |s| (l, s, 1))).collect() }

/// Where the value goes. The terms change one group after another, forward and backward, and the two results are averaged.
fn losses(rows: &[(String, [Terms; 3], f64, f64)]) {
    const GROUPS: [&str; 7] = ["armor, structure", "defensive equipment", "weapons lost", "less heat", "ammunition", "speed: harder to hit", "speed: offence"];
    let step = |t: &mut Terms, [w, n, cool]: &[Terms; 3], g: usize, back: bool| match g {
        0 => { let x = if back { w } else { n }; t.armor = x.armor; t.structure = x.structure }
        // the penalty for ammunition goes with the ammunition
        1 => { let x = if back { w } else { n }; t.equipment = x.equipment; t.other = x.other }
        2 => t.weapons = if back { w.weapons } else { cool.weapons },
        3 => t.weapons = if back { cool.weapons } else { n.weapons },
        4 => { let x = if back { w } else { n }; t.ammo = x.ammo; t.explosives = x.explosives }
        5 => t.target = if back { w.target } else { n.target },
        _ => t.speed = if back { w.speed } else { n.speed },
    };
    let split = |x: &[Terms; 3]| {
        let mut out = [0.0; 7];
        for back in [false, true] {
            let mut t = x[usize::from(back)];
            for g in 0..7 {
                let g = if back { 6 - g } else { g };
                let before = t.base();
                step(&mut t, x, g, back);
                out[g] += (before - t.base()).abs().copysign(if back { t.base() - before } else { before - t.base() }) / 2.0 / x[0].base();
            }
        }
        out
    };
    println!("left (armor+structure) | states | live value, median | defence, offence left (means) | share of the start lost to: {}", GROUPS.join("; "));
    for (low, high) in [(0.75, 1.01), (0.5, 0.75), (0.25, 0.5), (0.0, 0.25)] {
        let b: Vec<_> = rows.iter().filter(|r| r.3 >= low && r.3 < high).collect();
        if b.is_empty() { continue; }
        let mean = |f: &dyn Fn(&&(String, [Terms; 3], f64, f64)) -> f64| b.iter().map(f).sum::<f64>() / b.len() as f64;
        let mut s: Vec<f64> = b.iter().map(|r| r.2).collect();
        s.sort_by(f64::total_cmp);
        let parts: Vec<String> = (0..7).map(|g| format!("{:.3}", mean(&|r| split(&r.1)[g]))).collect();
        println!("{low}-{high} | {} | {:.3} (mean {:.3}, lowest {:.3}) | {:.3}, {:.3} | {} || defence was {:.3} of the start; speed factor {:.2} -> {:.2}", b.len(), s[s.len() / 2],
            mean(&|r| r.2), s[0], mean(&|r| r.1[1].defence() / r.1[0].defence()), mean(&|r| r.1[1].offence() / r.1[0].offence()), parts.join(" | "),
            mean(&|r| r.1[0].defence() / (r.1[0].defence() + r.1[0].offence())), mean(&|r| r.1[0].speed), mean(&|r| r.1[1].speed));
    }
    let mut all: Vec<_> = rows.iter().collect();
    all.sort_by(|a, b| a.2.total_cmp(&b.2));
    let mut units = HashSet::new();
    for r in all.iter().filter(|r| units.insert(r.0.split(" id ").next().unwrap().split("capture").next().unwrap().to_string())).take(4) {
        println!("\n{} share {:.3}, armor and structure {:.3}\n  whole {:?}\n  now   {:?}\n  now at the first heat limit: weapons {}\n  lost {:.3?}", r.0, r.2, r.3, r.1[0], r.1[1], r.1[2].weapons, split(&r.1));
    }
}
