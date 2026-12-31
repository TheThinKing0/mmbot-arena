//! Compare the independent BLK reader with the Java corpus export.
use bot_sim::{battle_armor::design::read, blk::Blk};
use std::{env, fs, path::PathBuf};

fn main() {
    let root = PathBuf::from(env::args_os().nth(1).expect("battlearmor folder"));
    let oracle = fs::read_to_string(env::args_os().nth(2).expect("sheets.tsv")).unwrap();
    let mut counts = [0; 4];
    let mut mismatches = 0;
    let mut gear = 0;
    use std::io::Write;
    let mut output = env::args_os()
        .nth(3)
        .map(|p| std::io::BufWriter::new(fs::File::create_new(p).unwrap()));
    for line in oracle.lines() {
        let t: Vec<_> = line.split('\t').collect();
        let path = root.join(t[0]);
        let text = fs::read_to_string(&path).unwrap();
        let sheet = Blk::read(&text);
        let d = match sheet.as_ref().map_err(Clone::clone).and_then(read) {
            Ok(d) => d,
            Err(e) => {
                mismatches += 1;
                if mismatches <= 10 {
                    eprintln!("{} {e}", t[0])
                }
                continue;
            }
        };
        let (i, mode) = match d.movement {
            "Jump" => (0, "INF_JUMP"),
            "Leg" => (1, "INF_LEG"),
            "VTOL" => (2, "VTOL"),
            "UMU" => (3, "INF_UMU"),
            _ => unreachable!(),
        };
        let s = d.squad(t[9] == "1");
        let values = [
            s.suits.len() as u16,
            s.suits[0].section.armor,
            s.suits[0].section.armor_type,
            d.walk,
            d.jump,
            d.weight_class,
            u16::from(d.quad),
        ];
        if mode != t[1]
            || values
                .iter()
                .zip(&t[2..9])
                .any(|(a, b)| a.to_string() != *b)
        {
            mismatches += 1;
            if mismatches <= 10 {
                eprintln!("{line} -> {mode} {values:?}")
            }
        }
        counts[i] += 1;
        if let Some(writer) = &mut output {
            for item in &d.items {
                let loc = match item.location {
                    bot_sim::unit::Location::Squad => 0,
                    bot_sim::unit::Location::Suit(n) => n,
                    _ => unreachable!(),
                };
                writeln!(
                    writer,
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    t[0],
                    item.name,
                    loc,
                    item.position.map_or(-1, i16::from),
                    item.dwp,
                    item.ap,
                    item.support,
                    item.shots.unwrap_or(0),
                    item.size.unwrap_or(0.)
                )
                .unwrap();
            }
        }
        gear += d.items.len();
    }
    println!("jump/leg/VTOL/UMU {counts:?}, {gear} listed mounts, {mismatches} mismatches");
    assert_eq!(mismatches, 0);
    assert_eq!(counts, [612, 553, 13, 10]);
}
