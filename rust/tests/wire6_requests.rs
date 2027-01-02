// The v6 wire against requests of release 0.1.3 (wire6.rs).
// BOT_TEST_MEKS names the mekfiles/meks folder.
use std::io::Write;
use std::process::{Command, Stdio};

/// The answer and the units as the program read them.
fn ask(request: &str) -> (String, String) {
    ask_with(request, &[])
}

fn ask_with(request: &str, settings: &[(&str, &str)]) -> (String, String) {
    // One recorded request leaves the policy open; main's tests name Queen there too.
    let request = request.replacen("BOT2\tMOVE\t*\t", "BOT2\tMOVE\tqueen\t", 1);
    let (phase, body) = request.split_once('\n').unwrap();
    let mut call = Command::new(env!("CARGO_BIN_EXE_bot-turn"));
    call.arg(std::env::var("BOT_TEST_MEKS").expect("BOT_TEST_MEKS"));
    if !phase.is_empty() {
        call.args(["--phase", phase]);
    }
    call.env("BOT_DUMP_UNITS", "1").envs(settings.iter().copied());
    let mut child = call.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(body.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

const REQUESTS: [(&str, &str); 7] = [
    ("dead_focus_move", include_str!("dead_focus_move.txt")),
    ("dead_focus_fire", include_str!("dead_focus_fire.txt")),
    ("only_bin_named", include_str!("only_bin_named.txt")),
    ("spot_only_turn", include_str!("spot_only_turn.txt")),
    ("enemy_aimed_shot", include_str!("enemy_aimed_shot.txt")),
    ("lbx_rounds_move", include_str!("lbx_rounds_move.txt")),
    ("walk_on_move", include_str!("walk_on_move.txt")),
];

/// The rows that `Wire6.state` adds for units without new equipment: the version, and an empty X6 row for each unit.
fn with_v6_rows(request: &str) -> String {
    let mut ids: Vec<&str> = vec![];
    for line in request.lines() {
        if let ["UNIT", id, ..] = line.split('\t').collect::<Vec<_>>()[..] {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    let rows: String = std::iter::once("WIRE6\t2\n".to_string()).chain(ids.iter().map(|id| format!("X6\t{id}\t2\n"))).collect();
    assert!(request.contains("\nEND\n"));
    request.replace("\nEND\n", &format!("\n{rows}END\n"))
}

/// One worker can alternate request formats, including after an invalid snapshot.
#[test]
fn a_request_of_the_release_is_read_as_before() {
    let plain = REQUESTS[0].1;
    let extended = with_v6_rows(plain);
    let bad = extended.replace("WIRE6\t2\n", "");
    let mut child = Command::new(env!("CARGO_BIN_EXE_bot-turn"))
        .arg(std::env::var_os("BOT_TEST_MEKS").unwrap()).arg("--serve")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    for body in ["\nWIRE6?\n", plain, &extended, &bad, plain] {
        writeln!(input, "{}", body.len()).unwrap();
        input.write_all(body.as_bytes()).unwrap();
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    let replies: Vec<_> = text.lines().skip(1).step_by(2).collect();
    assert_eq!(replies.len(), 5);
    assert!(matches!(replies[0], "WIRE6\t2" | "WIRE6\t2\tTAG" | "WIRE6\t2\tTAGIV"));
    assert!(replies[1].starts_with("MOVE\t104\t"));
    assert_eq!(replies[2], replies[1]);
    assert_eq!(replies[3], "UNSUPPORTED\tv6 rows without WIRE6");
    assert_eq!(replies[4], replies[1]);
}

/// The v6 rows of units without new equipment change neither a unit nor the answer.
#[test]
fn empty_v6_rows_change_nothing() {
    for (name, request) in REQUESTS {
        let plain = ask(request);
        assert!(!plain.0.starts_with("UNSUPPORTED") && plain.1.contains("MEK\t"), "{name}: {}", plain.0);
        assert_eq!(ask(&with_v6_rows(request)), plain, "{name}");
    }
}

#[test]
fn equipment_rows_require_the_version_marker() {
    for (name, request) in REQUESTS {
        let extended = with_v6_rows(request);
        let missing = extended.replace("WIRE6\t2\n", "");
        assert_eq!(ask(&missing).0.trim_end(), "UNSUPPORTED\tv6 rows without WIRE6", "{name}");
        let wrong = extended.replace("WIRE6\t2\n", "WIRE6\t1\n");
        assert_eq!(ask(&wrong).0.trim_end(), "UNSUPPORTED\tanother version of the v6 rows", "{name}");
    }
}

/// A member that the row does not have is refused by name, never read past.
#[test]
fn an_unknown_member_is_refused() {
    let request = with_v6_rows(REQUESTS[0].1);
    let request = request.split_inclusive('\n').map(|line| {
        if line.starts_with("X6\t") { format!("{}\tnothing=1\n", line.trim_end()) } else { line.to_string() }
    }).collect::<String>();
    let reply = ask(&request).0;
    assert!(reply.starts_with("UNSUPPORTED\tX6 nothing=1: unknown member"), "{reply}");
}

/// Exercise the executable's real lookup, first-reader fallback, second gate
/// and equipment listing. An item's name can also occur in a chassis name.
#[test]
fn stock_designs_include_equipment() {
    use std::collections::BTreeSet;
    let result = Command::new(env!("CARGO_BIN_EXE_bot-turn"))
        .arg(std::env::var_os("BOT_TEST_MEKS").unwrap()).arg("--equipment")
        .output().unwrap();
    assert!(result.status.success(), "{:?}", result.status);
    let text = String::from_utf8(result.stdout).unwrap();
    let mut accepted = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for line in text.lines() {
        let row = line.split('\t').collect::<Vec<_>>();
        assert_eq!(row.len(), 3, "{line}");
        assert!(seen.insert(row[0]), "{line}");
        if row[1] == "-" && row[2] == "-" { accepted.insert(row[0].to_owned()); }
    }
    let extra = usize::from(seen.contains("unofficial/Black Hawk (Nova) Phelan.mtf"));
    assert_eq!(seen.len(), 4305 + extra);
    assert_eq!(accepted.len(), 4258 + extra);
    assert!(accepted.contains("3085u/Phoenix/Goliath GOL-6M.mtf"));
}

// Core p.81. An old client sends the two copies of its PHYS snapshot
// after the enemy's turn. Neither named kick is a protocol upgrade.
#[test]
fn legacy_physical_prefix_with_a_named_kick() {
    for leg in ["KickLeft", "KickRight"] {
        let mut body = String::from("BOT2\tPHYS\tqueen\t20\t102\t4\t4\n");
        for x in 0..4 {
            for y in 0..4 {
                body += &format!("HEX\t{x}\t{y}\t0\t0\t0\t0\t0\t0\t0\t0\n");
            }
        }
        for (id, side, y, facing) in [(102, 0, 2, 0), (201, 1, 1, 3)] {
            body += &format!("UNIT|{id}|{side}|JagerMech JM6-DD|1|{y}|{facing}|2|3|4|0|0|0|0|1|0|0|0|9,16,7,17,0,3,7,0,5,5,0|3,21,15,10,8,10,15,13|4|6|0|0,0,0,0,0,0,0,0|2:4:0,2:5:23,3:4:8,3:5:45|1374|-|116\nPHYSICAL|{id}|0|0|1|1|0|0|0|0\n").replace('|', "\t");
        }
        body += &format!("PHASE\t12345\t20\t0\t1\nUSED\t0\t1\nPDECL\t201\t102\t{leg}\t0\t0\nPOOL\t102\nEND\n");
        let request = format!("12345,20,0,1,0,1\n{body}{body}");
        let old = ask(&request);
        assert!(old.0.starts_with("PHYS\t102\t") || old.0.starts_with("PASS\t102"), "{}", old.0);
        assert_eq!(ask(&with_v6_rows(&request)), old);
        let missing = request.replace("\nEND\n", "\nX6\t201\t2\nEND\n");
        assert_eq!(ask(&missing).0.trim_end(), "UNSUPPORTED\tv6 rows without WIRE6");
    }
}

// Core pp.78–80,114. Falling in Ranged makes an accepted charge miss.
// STEP Physical sees the same outstanding queue as the PHYS turn itself.
#[test]
fn fix26_interrupted_charges_at_the_physical_step() {
    let mut body = String::from("\nBOT2\tSTEP\tqueen\t23\t101\t5\t4\n");
    for x in 0..5 {
        for y in 0..4 {
            body += &format!("HEX\t{x}\t{y}\t0\t0\t0\t0\t0\t0\t0\t0\n");
        }
    }
    for (id, side, x, y, facing, down) in [(101,0,1,1,3,0), (202,1,1,2,0,0), (103,0,3,2,5,1), (204,1,3,1,3,0)] {
        body += &format!("UNIT|{id}|{side}|JagerMech JM6-DD|{x}|{y}|{facing}|2|3|4|{down}|0|0|0|1|2|3|5|9,16,7,17,0,3,7,0,5,5,0|3,21,15,10,8,10,15,13|4|6|0|0,0,0,0,0,0,0,0|2:4:0,2:5:23,3:4:8,3:5:45|1374|-|116\n").replace('|', "\t");
    }
    let request = with_v6_rows(&(body + "STEP\tPhysical\nCDORDER\t1\t202\t101\t0\t5\t1\t1\nCDORDER\t2\t103\t204\t0\t5\t3\t1\nEND\n"));
    let reply = |r: &str| ask(r).0.trim().to_string();
    assert_eq!(reply(&request), "STEP");
    let contact = request.replace("END\n", "CONTACT\t1\t1\t4\t2\t1\nEND\n");
    assert_eq!(reply(&contact), "STEP");
    let single = request.replace("CDORDER\t1\t202\t101\t0\t5\t1\t1\nCDORDER\t2", "CDORDER\t1");
    assert_eq!(reply(&single), "STEP");
    for bad in [request.replace("Physical", "Ranged"), request.replace("Physical", "Heat"),
                request.replace("CDORDER\t2", "CDORDER\t3"), request.replace("204\t0\t5\t3\t1\n", "204\t0\t5\t4\t1\n")] {
        assert_eq!(reply(&bad), "UNSUPPORTED\tinvalid accepted displacement");
    }
}

// When the initial FOCUS call failed (lv3 s14 and s19), Java sent no
// FOCUS row for the rest of the round. Only that absence is recoverable.
#[test]
fn fix26_focus_after_an_interrupted_round_start() {
    let original = REQUESTS[0].1;
    let missing = original.replace("FOCUS\t202\t-1\n", "");
    assert_eq!(ask(&missing).0.trim(), "UNSUPPORTED\tmissing FOCUS");
    let restored = ask(&with_v6_rows(&missing)).0;
    assert!(restored.starts_with("MOVE\t104\t"), "{restored}");
    for bad in ["FOCUS\t203\t104", "FOCUS\t104\t-1", "FOCUS\t203\t-1\nFOCUS\t203\t-1"] {
        let request = with_v6_rows(&original.replace("FOCUS\t202\t-1", bad));
        assert!(ask(&request).0.starts_with("UNSUPPORTED"));
    }
}

// The current planner would activate a different unit from the one that
// already holds the server's turn. It must plan for that unit alone.
#[test]
fn fix26_legal_move_after_a_different_activation() {
    let request = with_v6_rows(REQUESTS[6].1).replacen("MOVE\tqueen\t3\t1\t", "MOVE\tqueen\t3\t2\t", 1);
    let answer = ask(&request).0;
    assert!(answer.starts_with("MOVE\t2\t"), "{answer}");
    let foreign = request.replace("\nEND\n", "\nSEAT\t1\nALLY\t2\nEND\n");
    assert!(ask(&foreign).0.starts_with("UNSUPPORTED"));
}

// Core pp.186,189. Whole BotWire FIRE handoff, including the opponent's
// public sheet. The integral fields are from MegaMek's loaded mounts
// (Wire27Check, java28.tsv), independent of Rust's uses_ammo flag.
#[test]
fn fix28_fixed_rounds_in_both_fire_copies() {
    use bot_sim::mech::CritSlot;
    let root = std::path::PathBuf::from(std::env::var_os("BOT_TEST_MEKS").unwrap());
    let designs = [
        ("3050U/Catapult CPLT-H2.mtf", "Catapult CPLT-H2", 128, &["4.5","5.2","5.5","5.8","2.2","2.5","3.2","3.5"][..]),
        ("3055U/Bombard BMB-1X.mtf", "Bombard BMB-1X", 133, &["2.7","3.7","1.10"][..]),
    ];
    for observer in 0..2 {
        let actor = 7 + observer;
        let mut body = format!("BOT2\tFIRE\tqueen\t1\t{actor}\t4\t4\n");
        for x in 0..4 { for y in 0..4 { body += &format!("HEX\t{x}\t{y}\t0\t0\t0\t0\t0\t0\t0\t0\n"); } }
        let mut state = String::from("WIRE6\t2\n");
        for (i, &(file, name, code, mounts)) in designs.iter().enumerate() {
            let (id, side) = (7 + i, i ^ observer);
            let m = bot_sim::mtf::parse_mtf_file(root.join(file), id as u8, side as u8).unwrap();
            let mut bins = vec![];
            let mut rounds = vec![];
            let mut seen = 0u32;
            for (l, slots) in m.crits.iter().enumerate() {
                for (k, &slot) in slots.iter().enumerate() {
                    match slot {
                        CritSlot::Ammo(b) => {
                            bins.push(format!("{l}:{k}:{}", m.ammo[b as usize].shots));
                            rounds.push(format!("{l}:{k}:128"));
                        }
                        CritSlot::Weapon(w) if side == 0 && seen & (1 << w) == 0 => {
                            seen |= 1 << w;
                            if format!("{l}.{k}") == mounts[0] { continue; }
                            body += &format!("WEAPON\t{w}\t{l}\t{k}\t{id}\n");
                        }
                        _ => {}
                    }
                }
            }
            let csv = |v: &[u8]| v.iter().map(u8::to_string).collect::<Vec<_>>().join(",");
            body += &format!("UNIT|{id}|{side}|{name}|1|{}|{}|4|5|0|0|0|0|0|1|0|0|0|{}|{}|4|6|{}|0,0,0,0,0,0,0,0|{}|1000|-|{}\n",
                2-i, 3*i, csv(&m.max_armor), csv(&m.max_internal), m.effective_jump_mp(),
                if bins.is_empty() { "-".into() } else { bins.join(",") }, m.max_armor.iter().map(|&a| u32::from(a)).sum::<u32>()).replace('|', "\t");
            if !rounds.is_empty() { body += &format!("ROUNDS\t{id}\t{}\n", rounds.join(",")); }
            state += &format!("X6\t{id}\t2");
            for at in mounts { state += &format!("\tw@{at}.round={code}"); }
            state += &format!("\tw@{}.spent=1\n", mounts[0]);
        }
        body += &format!("{state}POOL\t{actor}\nPHASE\t12345\t1\t{observer}\t{observer}\nUSED\t0\t0\nSEED\t7\nEND\n");
        let request = format!("12345,1,{observer},{observer},0,0\n{body}{body}");
        let (reply, _) = ask(&request);
        assert!(reply.starts_with("FIRE\t") || reply.starts_with("PASS\t"), "{reply}");
    }
}

/// Core pp.56,123. Both copies include the human's public non-flamer commitment.
#[test]
fn public_ppc_at_ground_precedes_our_normal_fire() {
    let request = with_v6_rows(REQUESTS[4].1).replace(
        "DECL\t201\t0\t101\t1:10,3:4,4:2,4:4,5:2\t-1\t-\t-\t4:2:1,5:2:1\t-1",
        "DECL\t201\t0\t-1\t-\t-1\t-\t-\t-\t-1\nXHEX\t201\t4:2\t2\t30\t0\t0\t0");
    assert_eq!(request.matches("XHEX\t201").count(),2);
    for (mask, expected) in [("0","UNSUPPORTED\tinvalid repeated or unsupported hex commitment"),("8","FIRE\t101\t")] {
        let (answer,log)=ask_with(&request,&[("BOT_ROWS","1"),("BOT_EQUIPMENT_RULES",mask)]);
        assert!(answer.starts_with(expected),"{mask}: {answer} {log}");
    }
}

/// The host sends surface ice plus depth. A human may arrive below it, or emerge into water.
#[test]
fn a_human_under_ice_does_not_cost_us_the_next_order() {
    for ice in [1,0] {
        let request = with_v6_rows(REQUESTS[4].1)
            .replace("HEX\t2\t31\t2\t0\t0\t0\t0\t0\t0\t0",
                &format!("HEX\t2\t31\t2\t0\t2\t0\t0\t{ice}\t0\t0"))
            .replace("DECL\t201\t0\t101\t1:10,3:4,4:2,4:4,5:2\t-1\t-\t-\t4:2:1,5:2:1\t-1",
                     "DECL\t201\t0\t-1\t-\t-1\t-\t-\t-\t-1\nXACT1\t201");
        assert_eq!(request.matches("HEX\t2\t31\t2\t0\t2").count(),2);
        let (answer,log) = ask_with(&request,&[("BOT_ROWS","1")]);
        assert!(answer.starts_with("FIRE\t101\t") || answer.starts_with("PASS\t"),"{answer} {log}");
    }
}
