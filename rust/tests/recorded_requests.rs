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
