// Requests from a four against four game.
// BOT_TEST_MEKS names the mekfiles/meks folder.
use std::io::Write;
use std::process::{Command, Stdio};

fn answer(request: &str) -> String {
    answer_and_units(request).0
}

/// The answer, and the units as the program read them.
fn answer_and_units(request: &str) -> (String, String) {
    ask(request, None)
}

/// `log`: where the program writes what it reads differently from MegaMek.
fn ask(request: &str, log: Option<&std::path::Path>) -> (String, String) {
    let (phase, body) = request.split_once('\n').unwrap();
    let mut call = Command::new(env!("CARGO_BIN_EXE_bot-turn"));
    call.arg(std::env::var("BOT_TEST_MEKS").expect("BOT_TEST_MEKS"));
    if !phase.is_empty() {
        call.args(["--phase", phase]);
    }
    call.env("BOT_DUMP_UNITS", "1");
    if let Some(log) = log {
        call.env("BOT_IMPORT_LOG", log);
    }
    let mut child = call.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(body.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

// Two Meks cannot see each other across the ridge. A round number alone
// cannot tell us whether their side has been looking for contact.
#[test]
fn only_the_request_can_supply_quiet_rounds() {
    let mut board = String::new();
    for y in 0..17 {
        for x in 0..16 {
            let level = if y == 5 && (4..=10).contains(&x) { 3 } else { 0 };
            board.push_str(&format!("HEX\t{x}\t{y}\t{level}\t0\t0\t0\t0\t0\n"));
        }
    }
    let request = |round, quiet: &str| format!(
        "\nBOT2\tMOVE\tqueen\t{round}\t201\t16\t17\n{board}\
        UNIT\t101\t1\tStrider SR1-OB\t7\t3\t1\t2\t5\t0\t0\t0\t0\t0\t0\t0\t0\t0\t9,5,14,14,12,12,0,0,6,5,5\t3,12,10,10,6,6,4,9\t6\t9\t0\t0,0,0,0,0,0,0,0\t2:0:0,3:0:0\t1036\t-\t120\n\
        CHECK\t101\t6\t9\t0\t5\t10\nSHOULDER\t101\t1\t1\n\
        UNIT\t201\t0\tCataphract CTF-1X\t7\t7\t0\t5\t4\t0\t0\t0\t0\t0\t0\t0\t0\t0\t9,25,6,3,5,10,19,0,9,6,6\t3,22,15,15,11,11,15,14\t4\t6\t0\t0,0,0,0,0,0,0,0\t3:8:0\t1071\t-\t176\n\
        CHECK\t201\t4\t6\t0\t4\t16\nSHOULDER\t201\t1\t1\n\
        FOCUS\t101\t-1\nSLOTS\t1\nMOVECTX\t1\t1\n{quiet}SEED\t7638899553980879892\nEND\n"
    );
    let late = request(17, "");
    let fresh = answer(&late);
    assert!(fresh.starts_with("MOVE\t201\t"), "{fresh}");
    let mut child = Command::new(env!("CARGO_BIN_EXE_bot-turn"))
        .arg(std::env::var("BOT_TEST_MEKS").unwrap()).arg("--serve")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    for body in [request(1, ""), late.clone(), request(17, "QUIET\t16\n"), late,
                 request(17, "QUIET\t17\n"), request(17, "QUIET\t1\nQUIET\t2\n")] {
        writeln!(input, "{}", body.len()).unwrap();
        input.write_all(body.as_bytes()).unwrap();
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    let replies: Vec<_> = text.lines().skip(1).step_by(2).collect();
    assert_eq!(replies.len(), 6);
    assert_eq!(replies[1], fresh.trim_end());
    assert!(replies[2].starts_with("MOVE\t201\t"));
    assert_ne!(replies[2], replies[1]);
    assert_eq!(replies[3], replies[1]);
    assert!(replies[4..].iter().all(|r| r.starts_with("UNSUPPORTED\t")));
}

// The side's focus target, unit 202, was destroyed earlier in the round.
#[test]
fn simultaneous_firing_is_also_movement_context() {
    let frame = include_str!("dead_focus_move.txt").replace("END\n", "SIMFIRE\t1\nEND\n");
    assert!(frame.contains("SIMFIRE\t1\n"));
    let reply = answer(&frame);
    assert!(reply.starts_with("MOVE\t104\t"), "{reply}");
    assert!(answer(&frame.replace("SIMFIRE\t1","SIMFIRE\t2")).starts_with("UNSUPPORTED"));
}

#[test]
fn a_destroyed_focus_target_does_not_stop_the_move() {
    let reply = answer(include_str!("dead_focus_move.txt"));
    assert!(reply.starts_with("MOVE\t104\t"), "{reply}");
}

#[test]
fn a_destroyed_focus_target_does_not_stop_the_shots() {
    let reply = answer(include_str!("dead_focus_fire.txt"));
    assert!(reply.starts_with("FIRE\t104\t") || reply.starts_with("PASS\t104"), "{reply}");
}

// Unit 101 fired with its only ammunition bin named.
#[test]
fn a_named_only_bin_does_not_stop_the_shots() {
    let reply = answer(include_str!("only_bin_named.txt"));
    assert!(["FIRE\t103\t", "FIRE\t104\t", "PASS\t103", "PASS\t104"].iter().any(|r| reply.starts_with(r)), "{reply}");
}

// Enemy unit 104 used its turn only to spot; its teammate 103 then fired indirectly with it.
#[test]
fn a_spot_only_turn_does_not_stop_the_shots() {
    let reply = answer(include_str!("spot_only_turn.txt"));
    assert!(reply.starts_with("FIRE\t201\t"), "{reply}");
}

// Enemy unit 203 spotted on its own turn the target that its teammate 202 had fired at directly.
#[test]
fn a_spot_order_after_a_direct_volley_does_not_stop_the_shots() {
    let reply = answer(include_str!("spot_after_volley.txt"));
    assert!(reply.starts_with("FIRE\t103\t"), "{reply}");
}

// Enemy unit 201 has a targeting computer and aimed two shots at the centre torso of a unit that can move.
const AIMED: &str = include_str!("enemy_aimed_shot.txt");
const AIMS: &str = "\t4:2:1,5:2:1\t";
const TARGET: &str = "9,1,22,22,20,20,23,23,8,7,7\t3,22,15,15,11,11,15,15\t5\t8\t5\t";

fn aimed(edits: &[(&str, String)]) -> String {
    // Flat and dry, so that no leg is behind cover.
    let flat = |l: &str| match l.split('\t').collect::<Vec<_>>()[..] {
        ["HEX", x, y, ..] => format!("HEX\t{x}\t{y}\t0\t0\t0\t0\t0\t0\t0\t0\n"),
        _ => format!("{l}\n"),
    };
    let mut request: String = AIMED.lines().map(flat).collect();
    for (old, new) in edits {
        assert_eq!(request.matches(old).count(), 2, "{old:?}");
        request = request.replace(old, new);
    }
    answer(&request)
}

fn at(loc: usize) -> (&'static str, String) {
    (AIMS, format!("\t4:2:{loc},5:2:{loc}\t"))
}

fn fires(reply: &str) -> bool {
    reply.starts_with("FIRE\t101\t") || reply.starts_with("PASS\t101")
}

#[test]
fn an_aimed_shot_at_a_mobile_unit_does_not_stop_the_shots() {
    for loc in 1..8 {
        let reply = aimed(&[at(loc)]);
        assert!(fires(&reply), "location {loc}: {reply}");
    }
}

// MegaMek lets a player aim at a location that is gone (AimedShotHandler.createEnabledMask).
#[test]
fn an_aimed_shot_at_a_destroyed_location_does_not_stop_the_shots() {
    let arm = [(TARGET, "9,1,22,22,20,0,23,23,8,7,7\t3,22,15,15,11,0,15,15\t5\t8\t5\t".into()),
        ("WEAPON\t4\t5\t5\t101\nWEAPON\t5\t5\t6\t101\n", String::new())];
    let leg = [(TARGET, "9,1,22,22,20,20,23,0,8,7,7\t3,22,15,15,11,11,15,0\t1\t2\t0\t".into())];
    for loc in 1..8 {
        for gone in [&arm[..], &leg[..]] {
            let edits: Vec<_> = gone.iter().cloned().chain([at(loc)]).collect();
            let reply = aimed(&edits);
            assert!(fires(&reply), "location {loc}, {gone:?}: {reply}");
        }
    }
}

// The head of a unit that is shut down: +3, with or without a computer. Unit 102 is a copy of 101 without power.
#[test]
fn an_aimed_shot_at_the_head_of_an_immobile_unit_does_not_stop_the_shots() {
    let row = AIMED.lines().find(|l| l.starts_with("UNIT\t101\t")).unwrap();
    let mut f: Vec<&str> = row.split('\t').collect();
    (f[1], f[5], f[11]) = ("102", "27", "1");
    let friend = (row, format!("{row}\n{}", f.join("\t")));
    let target = ("DECL\t201\t0\t101\t", "DECL\t201\t0\t102\t".to_string());
    let lost = ("0,0,0,0,0,0,0,0\t1:11:12", "0,0,0,64,0,0,0,0\t1:11:12".to_string());
    for loc in 0..8 {
        let reply = aimed(&[friend.clone(), target.clone(), at(loc)]);
        assert!(fires(&reply), "with a computer, location {loc}: {reply}");
        let reply = aimed(&[friend.clone(), target.clone(), at(loc), lost.clone()]);
        assert!(fires(&reply), "without, location {loc}: {reply}");
    }
}

// Enemy unit 101 fired both its LB-X autocannons with cluster rounds (row LOAD). Our unit 201 has LB-X autocannons too: it
// fires slugs, and its reply names the bins.
#[test]
fn the_load_of_an_enemy_lbx_shot_does_not_stop_the_shots() {
    let request = include_str!("enemy_cluster_shot.txt");
    let row = "LOAD\t101\t4:2:1,5:2:1\n";
    assert_eq!(request.matches(row).count(), 2);
    for load in [row, "LOAD\t101\t4:2:0,5:2:1\n", "LOAD\t101\t4:2:0,5:2:0\n", ""] {
        let reply = answer(&request.replace(row, load));
        assert!(reply.starts_with("FIRE\t201\t") && reply.contains("\tBIN\t"), "{load}{reply}");
    }
    for load in ["LOAD\t101\t2:6:1\n", "LOAD\t101\t4:2\n", "LOAD\t102\t4:2:1\n"] {
        assert!(answer(&request.replace(row, load)).starts_with("UNSUPPORTED"), "{load}");
    }
    // The enemy loaded both bins with cluster rounds before the game: slugs are then impossible.
    let bins = "ROUNDS\t101\t1:10:1,1:11:1\n";
    let reply = answer(&request.replace(row, &format!("{bins}{row}")));
    assert!(reply.starts_with("FIRE\t201\t"), "{reply}");
    let slug = row.replace(":1\n", ":0\n");
    assert!(answer(&request.replace(row, &format!("{bins}{slug}"))).starts_with("UNSUPPORTED"));
}

// Every kind of request says what LB-X bins hold.
#[test]
fn the_rounds_in_lbx_bins_do_not_stop_the_move() {
    let request = include_str!("lbx_rounds_move.txt");
    assert!(request.contains("\nROUNDS\t202\t"));
    let reply = answer(&request.replacen("\t*\t", "\tqueen\t", 1));
    assert!(reply.starts_with("MOVE\t202\t"), "{reply}");
}

// Units after a move with a booster, as MegaMek sends them (UNIT fields from the gunnery on, PENDING if any): MASC that
// worked, 8 hexes of a unit with Running MP 6; MASC that failed with two hits on the right leg, before and after the end of
// the phase; a supercharger that worked, 12 hexes of 9; one that failed: itself and two engine slots.
const BOOSTED: [(&str, &str, Option<&str>); 5] = [
    ("Caesar CES-4R", "4\t5\t0\t0\t0\t0\t0\t1\t2\t8\t8\t9,28,22,22,22,22,27,27,11,8,8\t3,22,15,15,11,11,15,15\t4\t6\t0\t0,0,0,0,0,0,0,0\t2:4:8,2:5:8\t2024\t-\t206", None),
    ("Caesar CES-4R", "4\t5\t0\t0\t0\t0\t0\t1\t2\t6\t6\t9,28,22,22,22,22,27,27,11,8,8\t3,22,15,15,11,11,15,15\t4\t6\t0\t0,0,0,0,0,0,0,3\t2:4:8,2:5:8\t2024\t-\t206", Some("0\t0,0,0,0,0,0,0,3")),
    ("Caesar CES-4R", "4\t5\t0\t0\t0\t0\t0\t1\t2\t6\t6\t9,28,22,22,22,22,27,27,11,8,8\t3,22,15,15,11,11,15,15\t2\t3\t0\t0,0,0,0,0,0,0,3\t2:4:8,2:5:8\t1465\t-\t206", None),
    ("Rook NH-3X", "4\t5\t0\t0\t0\t0\t0\t1\t2\t12\t12\t9,27,20,20,18,18,26,26,9,6,6\t3,18,13,13,9,9,13,13\t6\t9\t6\t0,0,0,0,0,0,0,0\t-\t1746\t-\t185", None),
    ("Rook NH-3X", "4\t5\t0\t0\t0\t0\t0\t1\t2\t9\t9\t9,27,20,20,18,18,26,26,9,6,6\t3,18,13,13,9,9,13,13\t6\t9\t6\t0,1027,0,0,0,0,0,0\t-\t1432\t-\t185", None),
];

/// `request` with unit `id` replaced by a boosted one in its place.
fn with_boosted(request: &str, id: &str, (name, fields, pending): (&str, &str, Option<&str>)) -> String {
    let mut out = String::new();
    for line in request.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f[0] {
            "UNIT" if f[1] == id => {
                out += &format!("UNIT\t{id}\t{}\t{name}\t{}\t{}\t{}\t{fields}\n", f[2], f[4], f[5], f[6]);
                if let Some(hits) = pending {
                    out += &format!("PENDING\t{id}\t{hits}\n");
                }
            }
            "CHECK" | "ROUNDS" if f[1] == id => {}
            _ => out += &format!("{line}\n"),
        }
    }
    out
}

#[test]
fn a_boosted_move_does_not_stop_the_bot() {
    // The enemy 104 before our shots, our own 202 (moved by Princess Fixed) before the others', the enemy 101 before our move.
    let shots = include_str!("spot_only_turn.txt");
    let own = shots.replace("DECL\t202\t0\t101\t5:2\t", "DECL\t202\t0\t-1\t-\t").replace("DECL\t202\t0\t-1\t-\t-1", "DECL\t202\t1\t-1\t-\t-1");
    let step = include_str!("lbx_rounds_move.txt").replacen("\t*\t", "\tqueen\t", 1);
    for unit in BOOSTED {
        for (request, id, want) in [(shots, "104", "FIRE\t201\t"), (&own, "202", "FIRE\t201\t"), (&step, "101", "MOVE\t202\t")] {
            let reply = answer(&with_boosted(request, id, unit));
            assert!(reply.starts_with(want), "{id} {unit:?}: {reply}");
        }
    }
    // Running MP with the armed booster in it, as MegaMek counts, is another unit to the program.
    let armed = ("Caesar CES-4R", BOOSTED[0].1.replace("\t4\t6\t0\t", "\t4\t8\t0\t"), None);
    assert!(answer(&with_boosted(&step, "101", (armed.0, &armed.1, armed.2))).contains("MP"));
}

// Our unit ran 10 MP with a supercharger under Princess Fixed and fell; the bot ends the move.
#[test]
fn a_fall_in_a_boosted_move_does_not_stop_the_move() {
    let step = include_str!("lbx_rounds_move.txt").replacen("\t*\t", "\tqueen\t", 1);
    let fallen = BOOSTED[3].1.replacen("4\t5\t0\t0\t0\t0\t0\t1\t2\t12\t12", "4\t5\t0\t1\t0\t0\t0\t0\t0\t0\t0", 1);
    let request = with_boosted(&step, "202", ("Rook NH-3X", &fallen, None)).replace("\nSEED", "\nWINDOW\t202\t2\t9\t10\t0\t0\nSEED");
    let reply = answer(&request);
    assert!(reply.starts_with("MOVE\t202\t"), "{reply}");
}

// Round 15 of a game on 28 December 2026: an IndustrialMek fell while it stood up, its engine stalled, and MegaMek asked how it goes
// on. It stays, with the MP and the mode of the move so far.
#[test]
fn an_engine_that_stalls_in_the_move_ends_it() {
    let request = include_str!("stalled_window.txt");
    assert_eq!(answer(request).trim_end(), "MOVE\t1\t7\t10\t0\t2\t2\tH");
    // The same Mek with its engine running goes on.
    let running = answer(&request.replace("\tstalled=1\tstall_new=1", "").replace("\t3\t4\t0\t1\t1\t", "\t3\t4\t0\t1\t0\t"));
    assert!(running.starts_with("MOVE\t1\t"), "{running}");
}

// The last modular plate of the enemy went in this phase. Used up exactly it slows the Mek until the phase ends, by a larger hit no more
// (Entity.getDamageReductionFromModularArmor); the rows are the same but for the MP.
#[test]
fn a_used_up_plate_counts_until_the_phase_ends_or_not() {
    let request = include_str!("plates_used_up.txt");
    let with = |mp: &str| answer(&request.replace("\t4\t6\t0\t0,64", &format!("\t{mp}\t0\t0,64")));
    for mp in ["4\t6", "5\t8"] {
        assert!(!with(mp).contains("UNSUPPORTED"), "{}", with(mp));
    }
    assert!(with("3\t5").contains("MP"));
}

// The arm went with its torso. Its modular plate is missing in MegaMek, not destroyed, and is still reported with ten points.
#[test]
fn the_plate_of_a_lost_limb_does_not_stop_the_bot() {
    let request = include_str!("plate_of_a_lost_arm.txt");
    let reply = answer(request);
    assert!(!reply.contains("UNSUPPORTED"), "{reply}");
    // A whole arm cannot have more than is left of its plate.
    assert!(answer(&request.replace("modular1=0,0,0,10,10,10", "modular1=0,0,0,11,10,10")).contains("invalid modular armour"));
}

// MegaMek reports the clubs that rubble holds in every kind of request.
#[test]
fn rubble_does_not_stop_the_move() {
    let step = include_str!("lbx_rounds_move.txt").replacen("\t*\t", "\tqueen\t", 1);
    let reply = answer(&step.replacen("\nHEX\t", "\nRUBBLE\t0\t0\nHEX\t", 1));
    assert!(reply.starts_with("MOVE\t202\t"), "{reply}");
}

// MegaMek lets a player declare two guns on one last round.
#[test]
fn more_enemy_shots_than_rounds_do_not_stop_the_shots() {
    let request = include_str!("enemy_cluster_shot.txt");
    let bins = "1:10:10,1:11:10\t1500\t-\t192";
    assert_eq!(request.matches(bins).count(), 2);
    let reply = answer(&request.replace(bins, "1:10:10,1:11:1\t1500\t-\t192"));
    assert!(reply.starts_with("FIRE\t201\t"), "{reply}");
}

// Princess Fixed moved our unit 202 with MASC, the roll failed, and MegaMek asks again: the bot answers with a run, or stands
// still in it (mode 0 on the wire).
#[test]
fn after_a_failed_booster_the_bot_goes_on_with_a_run() {
    let step = include_str!("lbx_rounds_move.txt").replacen("\t*\t", "\tqueen\t", 1);
    let waiting = BOOSTED[0].1.replacen("4\t5\t0\t0\t0\t0\t0\t1\t2\t8\t8", "4\t5\t0\t0\t0\t0\t0\t0\t0\t0\t0", 1);
    let request = with_boosted(&step, "202", ("Caesar CES-4R", &waiting, None));
    let reply = answer(&request.replace("\nSEED", "\nRUNONLY\t202\nSEED"));
    let f: Vec<&str> = reply.trim_end().split('\t').collect();
    assert!(f[0] == "MOVE" && f[1] == "202", "{reply}");
    assert!(f[6] == "2" && f[5] != "0" && !f[7].contains(['B', 'J']) || f[5..] == ["0", "0", "H"], "{reply}");
    // Only for a unit that has not moved.
    assert!(answer(&request.replace("\nSEED", "\nRUNONLY\t101\nSEED")).starts_with("UNSUPPORTED"));
}

// Our unit 202 has MASC and a supercharger that work, and the enemies are out of reach of a plain run.
#[test]
fn the_reply_names_the_boosters() {
    let step = include_str!("lbx_rounds_move.txt").replacen("\t*\t", "\tqueen\t", 1);
    let waiting = BOOSTED[3].1.replacen("4\t5\t0\t0\t0\t0\t0\t1\t2\t12\t12", "4\t5\t0\t0\t0\t0\t0\t0\t0\t0\t0", 1);
    let request = with_boosted(&step, "202", ("Rook NH-3X", &waiting, None));
    let with = |row: &str| answer(&request.replace("\nSEED", &format!("\n{row}SEED")));
    // Without the row, with a device that is switched off, and with one that would fail almost surely: no boost.
    for row in ["", "BOOST\t202\t-\t0:0:3:0\n"] {
        let reply = with(row);
        assert!(reply.starts_with("MOVE\t202\t") && !reply.contains(":"), "{row}{reply}");
    }
    let reply = with("BOOST\t202\t-\t1:0:3:0\n");
    let f: Vec<&str> = reply.trim_end().split('\t').collect();
    assert!(f[0] == "MOVE" && ["0", "1", "2", "2:2", "3"].contains(&f[6]) && (f[5].parse::<u8>().unwrap() <= 9 || f[6] == "2:2"), "{reply}");
    // A roll that failed: a run within the plain Running MP, and no other device.
    let reply = with("BOOST\t202\t-\t0:0:3:2\nRUNONLY\t202\n");
    let f: Vec<&str> = reply.trim_end().split('\t').collect();
    assert!(f[0] == "MOVE" && (f[6] == "2" || f[5..] == ["0", "0", "H"]) && f[5].parse::<u8>().unwrap() <= 9, "{reply}");
    for row in ["BOOST\t202\t-\n", "BOOST\t202\t-\t1:0:3\n", "BOOST\t202\t-\t1:0:3:4\n"] {
        assert!(with(row).starts_with("UNSUPPORTED"), "{row}");
    }
}

// The first round of a game from the map's edges: nobody is on the board yet (Core pp.37, 224). The route names the entry hex.
#[test]
fn a_unit_walks_on_from_its_edge() {
    let request = include_str!("walk_on_move.txt");
    let reply = answer(request);
    let f: Vec<&str> = reply.trim_end().split('\t').collect();
    let row = if request.contains("WAIT\t1\t2\t0") { "0" } else { "16" };
    let entry = f[7].split('.').nth(1).unwrap_or_default();
    assert!(f[0] == "MOVE" && f[1] == "1" && f[7].starts_with('E') && entry == row, "{reply}");
    // Each waiting unit has its row; an unknown zone is refused.
    assert!(answer(&request.replacen("WAIT\t1\t", "WAIT\t1\t1", 1)).starts_with("UNSUPPORTED"));
    // Core pp.98, 224: with a destroyed gyro it cannot enter. It stays off, and the server destroys it (Core patch 0276).
    // Both Meks of the side, so that no other goes first.
    let lame = request.replacen("0,0,0,0,0,0,0,0\t2:8:6,3:8:6", "0,24,0,0,0,0,0,0\t2:8:6,3:8:6", 1)
        .replacen("0,0,0,0,0,0,0,0\t5:5:25", "0,24,0,0,0,0,0,0\t5:5:25", 1);
    let reply = answer(&lame);
    let f: Vec<&str> = reply.trim_end().split('\t').collect();
    assert!(f[..2] == ["MOVE", "1"] && f[5..] == ["0", "0", "H"], "{reply}");
}

/// A request on a flat, dry board. In `rows`, | stands for a tab.
fn flat(phase: &str, kind: &str, round: u8, actor: u8, rows: &str) -> String {
    let mut body = format!("BOT2\t{kind}\tqueen\t{round}\t{actor}\t32\t17\n");
    for (x, y) in (0..32).flat_map(|x| (0..17).map(move |y| (x, y))) {
        body += &format!("HEX\t{x}\t{y}\t0\t0\t0\t0\t0\t0\t0\t0\n");
    }
    for row in rows.lines() {
        body += &format!("{}\n", row.trim().replace("|", "\t"));
    }
    body += "END\n";
    // Before a physical attack the client sends its view twice.
    format!("{phase}\n{body}{}", if kind == "PHYS" { &body } else { "" })
}

// Core p.77: an attack that needs more than 12 cannot be made. Unit 102's arms are spent, so it can only kick.
#[test]
fn a_kick_never_needs_more_than_12() {
    let ask = |piloting: i32, hexes: i32| answer(&flat("4365107141207193627,20,0,1,0,0", "PHYS", 20, 102, &format!(
        "UNIT|102|0|Javelin JVN-10F 'Fire Javelin'|11|16|1|2|{piloting}|13|0|0|0|0|1|2|3|6|7,0,0,0,0,2,13,1,4,0,4|3,4,0,5,0,5,7,7|4|6|6|0,0,15,0,15,0,0,0|-|690|-|96
        UNIT|201|1|JagerMech JM6-DD|11|15|0|2|3|4|0|0|0|0|1|2|{hexes}|{hexes}|9,16,7,17,0,3,7,0,5,5,0|3,21,15,10,8,10,15,13|4|6|0|0,0,0,0,0,0,0,0|2:4:0,2:5:23,3:4:8,3:5:45|1374|-|116
        SHOULDER|102|0|1
        SHOULDER|201|1|1
        PHASE|4365107141207193627|20|0|1
        USED|0|0
        PHYSICAL|102|0|0|1|1|0|0|0|0
        PHYSICAL|201|0|1|1|1|0|1|0|0
        POOL|102")));
    let (mut kicks, mut holds) = (0, 0);
    for hexes in [0, 5, 10, 18, 25] {
        let first = ask(0, hexes);
        let least: i32 = first.split('\t').nth(6).unwrap_or_else(|| panic!("{hexes} hexes: {first}")).parse().unwrap();
        for piloting in 0..=8 {
            let (tn, reply) = (least + piloting, ask(piloting, hexes));
            if tn <= 12 && reply.starts_with(&format!("PHYS\t102\t201\tKickEither\t0\t0\t{tn}\t")) {
                kicks += 1;
            } else {
                // Queen also holds where a miss, and the fall that may follow, costs more than the kick is worth.
                assert_eq!(reply.trim(), "PASS\t102", "needs {tn}");
                holds += usize::from(tn > 12);
            }
        }
    }
    assert!(kicks > 0 && holds > 0);
}

// Core p.183: the first critical hit damages an autocannon, the second destroys it. MegaMek leaves the slot of a
// one-slot autocannon undamaged after the first, so the UNIT row alone looks the same.
#[test]
fn the_first_hit_on_a_one_slot_autocannon_counts() {
    let quickdraw = "UNIT|101|0|Quickdraw QKD-4G|20|15|1|2|6|3|0|0|0|1|1|2|2|8|4,3,7,9,0,0,15,15,8,7,7|3,20,14,14,2,9,14,14|5|8|5|0,0,0,0,16,2,0,0|2:4:6,3:4:20|1162|48|128";
    let blackjack = "UNIT|201|1|Blackjack BJ-1|21|14|1|2|3|4|0|0|0|0|1|2|2|6|9,18,10,13,8,5,17,13,7,6,0|3,14,11,7,7,7,11,11|4|6|4|0,0,0,0,0,0,0,0|1:10:35|1430|-|136";
    let waits = |unit: &str| unit.replace("|1|2|2|8|4,3", "|0|0|0|0|4,3");
    let units = format!("{quickdraw}\n{blackjack}\nSHOULDER|101|0|0\nSHOULDER|201|1|1\n");
    for (kind, phase, rows) in [
        ("MOVE", "", format!("{}FOCUS|201|-1\nMOVECTX|0|0\nSEED|7\n", waits(&units))),
        ("PHYS", "8519212345068824052,7,0,1,0,0", format!("{units}PHASE|8519212345068824052|7|0|1\nUSED|0|0
            PHYSICAL|101|0|0|0|0|0|0|0|0\nPHYSICAL|201|0|1|1|1|0|1|0|0\nPOOL|101\n")),
    ] {
        for (row, hit) in [("", 0), ("ACHIT|201|4|3", 1), ("ACHIT|201|4|3\nACHIT|201|5|3", 2)] {
            let (reply, seen) = answer_and_units(&flat(phase, kind, 7, 101, &format!("{rows}{row}")));
            assert!(!reply.is_empty() && !reply.starts_with("UNSUPPORTED"), "{kind} {row}: {reply}");
            let mek = seen.lines().find(|l| l.starts_with("MEK\t201\t")).unwrap();
            assert_eq!(mek.matches("ac_damaged: true").count(), hit, "{kind} {row}");
        }
        // The Quickdraw has a laser there.
        let reply = answer(&flat(phase, kind, 7, 101, &format!("{rows}ACHIT|101|2|2")));
        assert!(reply.starts_with("UNSUPPORTED\tACHIT weapon"), "{reply}");
    }
}

// Four players, each a side of its own. Every enemy is of side 1, and MegaMek deals the turns.
#[test]
fn a_volley_among_four_sides() {
    let request = include_str!("four_sides_fire.txt");
    let reply = answer(request);
    assert!(reply.starts_with("FIRE\t103\t"), "{reply}");
    // The dealt turns decide whose turn it is.
    let later = request.replace("TURNS\t0\t1\t1\t1\t0\t1", "TURNS\t0\t1\t1\t1\t1\t0");
    assert!(answer(&later).starts_with("UNSUPPORTED\tnot observer's turn"));
}

// Units 102 and 104 are an ally's.
#[test]
fn a_bot_moves_only_its_own_units() {
    let request = include_str!("ally_move.txt");
    // Asked for each unit of the side in turn: the one it moves is one of its own two.
    let moved: Vec<&str> = ["101", "102", "103", "104"].into_iter()
        .filter(|id| answer(&request.replacen("queen\t1\t101\t", &format!("queen\t1\t{id}\t"), 1)).starts_with(&format!("MOVE\t{id}\t"))).collect();
    assert!(moved == ["101"] || moved == ["103"], "{moved:?}");
    let other = request.replace("SEAT\t101\t103", "SEAT\t101\t102");
    assert!(answer(&other).starts_with("UNSUPPORTED\tSEAT"));
}

// A storm, snow and rapids come as rows of their own after the first line of the state.
fn under(request: &str, rows: &str) -> String {
    let mut out = String::new();
    for line in request.lines() {
        out += &format!("{line}\n");
        if line.starts_with("BOT2\t") {
            out += rows;
        }
    }
    out
}

#[test]
fn mixed_contact_is_not_a_mek_or_a_destination() {
    let request = include_str!("dead_focus_move.txt");
    let lone: String = request.lines()
        .filter(|line| !matches!(line.split('\t').nth(1), Some("203")) || line.starts_with("HEX\t"))
        .map(|line| format!("{line}\n")).collect::<String>().replace("FOCUS\t202\t", "FOCUS\t-1\t");
    assert!(answer(&lone).starts_with("UNSUPPORTED"));
    assert!(answer(&under(&lone, "CONTACT\t1\t0\t3\t12\t1\n")).starts_with("UNSUPPORTED"));
    assert!(answer(&under(&lone, "CONTACT\t1\t1\t999\t12\t1\n")).starts_with("UNSUPPORTED"));
    let (reply, units) = answer_and_units(&under(&lone, "CONTACT\t1\t1\t3\t12\t1\n"));
    assert!(reply.starts_with("MOVE\t104\t"), "{reply}");
    assert!(!reply.starts_with("MOVE\t104\t3\t12\t"), "{reply}");
    assert_eq!(units.lines().filter(|line| line.starts_with("MEK\t")).count(), 7);
}

#[test]
fn weather_is_read_in_every_phase() {
    let rows = "WEATHER\t1\t3\t4\t1\t4\t2\t1\nSNOW\t1\t1\nRAPIDS\t2\t2\t1\n";
    for (request, kinds) in [(include_str!("dead_focus_move.txt"), ["MOVE\t104\t"; 2]), (include_str!("dead_focus_fire.txt"), ["FIRE\t104\t", "PASS\t104"])] {
        let (reply, units) = answer_and_units(&under(request, rows));
        assert!(kinds.iter().any(|k| reply.starts_with(k)), "{reply}");
        assert_eq!(units.lines().filter(|l| l.starts_with("MEK\t")).count(), units.matches("weather: Weather { shots: [1, 3, 4, 1], balance: 4, cooling: 2, gravity: 0 }").count());
        assert!(units.contains("weather: Weather"));
        assert!(answer(&under(request, "WEATHER\t1\t3\t4\t1\t4\t2\n")).starts_with("UNSUPPORTED"));
        assert!(!answer(&under(request, "GRAVITY\t3\n")).starts_with("UNSUPPORTED"));
        assert!(answer(&under(request, "GRAVITY\t0\n")).starts_with("UNSUPPORTED"));
    }
}

// Core p.127: the shoulder in a breached arm does not work, and MegaMek says so.
#[test]
fn a_breached_arm_is_read_as_megamek_reads_it() {
    let whole = include_str!("dead_focus_move.txt");
    let log = std::env::temp_dir().join(format!("bot-import-{}.txt", std::process::id()));
    let shoulders = |request: &str| {
        let _ = std::fs::remove_file(&log);
        assert!(ask(request, Some(&log)).0.starts_with("MOVE\t"));
        let said = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_file(&log);
        said.lines().filter(|l| l.contains("\t203\tshoulder")).count()
    };
    let unit = whole.lines().find(|l| l.starts_with("UNIT\t203\t")).unwrap();
    let mut fields: Vec<&str> = unit.split('\t').collect();
    fields[26] = "16"; // the left arm
    let breached = whole.replace(unit, &fields.join("\t"));
    assert_eq!(shoulders(whole), 0);
    assert_eq!(shoulders(&breached.replace("SHOULDER\t203\t1\t1", "SHOULDER\t203\t0\t1")), 0);
    assert_eq!(shoulders(&breached), 1, "a real difference is still reported");
}

// HEX, field rough: 0, 1 rough terrain or rubble, 2 both (Core p.47: +1 MP for each).
#[test]
fn rough_terrain_and_rubble_in_one_hex_are_read() {
    let request = include_str!("walk_on_move.txt");
    let hex = request.lines().find(|l| l.starts_with("HEX\t8\t8\t")).unwrap();
    let with = |v: &str| {
        let mut f: Vec<&str> = hex.split('\t').collect();
        f[6] = v;
        answer(&request.replacen(hex, &f.join("\t"), 1).replacen("WAIT\t1", "RUBBLE\t8\t8\nWAIT\t1", 1))
    };
    assert!(with("1").starts_with("MOVE\t") && with("2").starts_with("MOVE\t") && with("3").starts_with("UNSUPPORTED"));
}

#[test]
fn overlap_requires_an_airborne_dfa_order() {
    let rows = "UNIT|101|0|Quickdraw QKD-4G|20|15|0|2|6|3|0|0|0|1|1|3|2|2|4,3,7,9,0,0,15,15,8,7,7|3,20,14,14,2,9,14,14|5|8|5|0,0,0,0,16,2,0,0|2:4:6,3:4:20|1162|48|128
UNIT|201|1|Blackjack BJ-1|20|14|1|2|3|4|0|0|0|0|1|2|2|6|9,18,10,13,8,5,17,13,7,6,0|3,14,11,7,7,7,11,11|4|6|4|0,0,0,0,0,0,0,0|1:10:35|1430|-|136
UNIT|102|0|Blackjack BJ-1|20|15|1|2|3|4|0|0|0|0|1|2|2|6|9,18,10,13,8,5,17,13,7,6,0|3,14,11,7,7,7,11,11|4|6|4|0,0,0,0,0,0,0,0|1:10:35|1430|-|136
";
    let ask = |extra: &str| answer(&flat("", "FOCUS", 7, 101, &format!("{rows}{extra}")));
    assert!(ask("").starts_with("UNSUPPORTED\tambiguous roster or overlap"));
    assert_eq!(ask("CDORDER|1|101|201|1|2|20|14").trim(), "FOCUS\t201\t-1");
}

#[test]
fn simultaneous_movement_accepts_mixed_contacts() {
    let request = include_str!("dead_focus_move.txt");
    let mixed = under(request, "SIMFIRE\t1\nMIXED_GAME\t1\nCONTACT\t2\t1\t3\t12\t1\t5:6:12:18\n");
    let reply = answer(&mixed);
    assert!(reply.starts_with("MOVE\t104\t"), "{reply}");
}

/// A Mek and other units of ours are still to move, and so is an enemy Mek. The unit named by WAITS goes first if our Mek is then to
/// move after the enemy's, and not if nothing changes but that the unit has gone.
#[test]
fn another_unit_goes_before_a_mek_if_that_is_worth_it() {
    let request = include_str!("another_unit_first.txt").replace("\r\n", "\n");
    let row = request.lines().find(|l| l.starts_with("WAITS\t")).unwrap();
    assert_eq!(row, "WAITS\t104\t10\t10");
    let ask = |other: &str| answer(&request.replacen(row, other, 1));
    assert_eq!(answer(&request).trim(), "WAIT\t104");
    assert_eq!(ask("WAITS\t104\t01\t01").trim(), "ACT\t102");
    assert_eq!(answer(&request.replacen(&format!("{row}\n"), "", 1)).trim(), "ACT\t102");
    for wrong in ["WAITS\t104\t1\t10", "WAITS\t104\t100\t10", "WAITS\t104\t10", "WAITS\t104\t12\t10"] {
        assert!(ask(wrong).starts_with("UNSUPPORTED"), "{wrong}");
    }
}

/// A LAM of ours that Princess Fixed plays, on its legs: read from the file in its GUEST row, a Mek of the side that is not in the seat.
#[test]
fn a_guest_is_a_mek_that_another_player_moves() {
    let request = include_str!("guest_first.txt").replace("\r\n", "\n");
    let row = request.lines().find(|l| l.starts_with("GUEST\t201\t")).unwrap();
    let (first, units) = answer_and_units(&request);
    assert!(units.lines().any(|l| l.starts_with("MEK\t201\t") && l.contains("ally: true")), "{units}");
    assert_eq!(first.trim(), "WAIT\t201");
    assert_eq!(answer(&request.replace("WAITS\t201\n", "")).trim(), "ACT\t202");
    for wrong in ["WAITS\t101", "WAITS\t202", "WAITS\t999", "WAITS"] {
        assert!(answer(&request.replace("WAITS\t201", wrong)).starts_with("UNSUPPORTED"), "{wrong}");
    }
    for wrong in [String::new(), format!("{row}\n{row}\n"), format!("{row}\n{}\n", row.replace("201", "7")), row.replace("Searchlight", "Avionics") + "\n"] {
        assert!(answer(&request.replace(&format!("{row}\n"), &wrong)).starts_with("UNSUPPORTED"), "{}", &wrong[..wrong.len().min(20)]);
    }
}
