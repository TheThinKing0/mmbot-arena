// Requests from a four against four game.
// BOT_TEST_MEKS names the mekfiles/meks folder.
use std::io::Write;
use std::process::{Command, Stdio};

fn answer(request: &str) -> String {
    let (phase, body) = request.split_once('\n').unwrap();
    let mut call = Command::new(env!("CARGO_BIN_EXE_bot-turn"));
    call.arg(std::env::var("BOT_TEST_MEKS").expect("BOT_TEST_MEKS"));
    if !phase.is_empty() {
        call.args(["--phase", phase]);
    }
    let mut child = call.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(body.as_bytes()).unwrap();
    String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
}

// The side's focus target, unit 202, was destroyed earlier in the round.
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
