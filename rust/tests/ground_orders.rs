//! Replay real legal order menus from the local Core comparison. These tests
//! exercise the worker dispatch, full Mek decoder and mixed playout together.
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

#[test]
fn ground_orders_and_mixed_activation() {
    let Some(root) = std::env::var_os("VEHICLE_ORACLE") else {
        return;
    };
    let dir = std::path::PathBuf::from(root).join("../vehicle-kit");
    let mut worker = Command::new(env!("CARGO_BIN_EXE_bot-turn"))
        .arg(std::env::var_os("BOT_TEST_MEKS").unwrap())
        .arg("--serve")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = worker.stdin.take().unwrap();
    let mut reader = BufReader::new(worker.stdout.take().unwrap());
    let mut ask = |body: &str| {
        writeln!(input, "{}", body.len() + 1).unwrap();
        writeln!(input).unwrap();
        input.write_all(body.as_bytes()).unwrap();
        input.flush().unwrap();
        let mut size = String::new();
        reader.read_line(&mut size).unwrap();
        let mut bytes = vec![0; size.trim().parse::<usize>().unwrap()];
        reader.read_exact(&mut bytes).unwrap();
        String::from_utf8(bytes).unwrap().trim_end().to_owned()
    };
    assert_eq!(ask("GROUND?\n"), "GROUND\t2");
    for file in [
        "1",
        "2",
        "5",
        "6",
        "mixed-move",
        "mixed-fire",
        "jam",
        "hold",
    ] {
        let body = std::fs::read_to_string(dir.join(format!("{file}.menu"))).unwrap();
        let reply = ask(&body);
        assert!(reply.starts_with("GROUND\t2\t"), "{file}: {reply}");
        assert_eq!(ask(&body), reply);
        let fields: Vec<_> = reply.split('\t').collect();
        let index = fields[3].parse::<usize>().unwrap();
        let is_option =
            |l: &&str| l.starts_with("M1\t") || l.starts_with("F1\t") || l.starts_with("J1\t");
        let choices: Vec<_> = body.lines().filter(is_option).collect();
        assert_eq!(choices[index].split('\t').nth(1), Some(fields[2]));
        if file.starts_with("mixed-") {
            for actor in ["10", "12"] {
                // Simulate a named server turn. The other actor remains in the
                // position as a friendly, but cannot be selected in this slot.
                let mut only = body
                    .lines()
                    .filter(|l| !is_option(l) || l.split('\t').nth(1) == Some(actor))
                    .collect::<Vec<_>>()
                    .join("\n");
                only.push('\n');
                assert!(
                    ask(&only).starts_with(&format!("GROUND\t2\t{actor}\t")),
                    "{file}: {actor}"
                );
            }
        }
        assert!(ask(&body.replace("UNITS\t1", "UNITS\t3")).starts_with("UNSUPPORTED"));
    }
    // Main already supports a Mek's equipment questions when only enemy tanks remain.
    let raw = std::fs::read_to_string(dir.join("mixed-step.menu")).unwrap();
    let step = raw.strip_prefix("GROUND\t2\tqueen\tSTEP\n").unwrap_or(&raw);
    assert!(ask(step).starts_with("STEP"));
    assert!(ask(&step.replace("\t12\t9\t9\n", "\t99\t9\t9\n")).starts_with("UNSUPPORTED"));
    drop(input);
    assert!(worker.wait().unwrap().success());
}

#[test]
fn flight_joint_menus() {
    let Some(dir)=std::env::var_os("FLIGHT_ORACLE") else{return};
    let dir=std::path::PathBuf::from(dir);
    let mut worker = Command::new(env!("CARGO_BIN_EXE_bot-turn"))
        .arg(std::env::var_os("BOT_TEST_MEKS").unwrap())
        .arg("--serve")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = worker.stdin.take().unwrap();
    let mut reader = BufReader::new(worker.stdout.take().unwrap());
    let mut ask = |body: &str| {
        writeln!(input, "{}", body.len() + 1).unwrap();
        writeln!(input).unwrap();
        input.write_all(body.as_bytes()).unwrap();
        input.flush().unwrap();
        let mut size = String::new();
        reader.read_line(&mut size).unwrap();
        let mut bytes = vec![0; size.trim().parse::<usize>().unwrap()];
        reader.read_exact(&mut bytes).unwrap();
        String::from_utf8(bytes).unwrap().trim_end().to_owned()
    };
    assert_eq!(ask("GROUND?\n"), "GROUND\t2");

    for phase in ["MOVEMENT","FIRING"] {
        let body=std::fs::read_to_string(dir.join(format!("joint-{phase}.menu"))).unwrap();
        let (prefix, options)=body.split_once("\nMENU\n").unwrap();
        // Test each actor forced, and the actual joint decision.
        for actor in [None,Some("10"),Some("12")] {
            let mut candidates=Vec::new();
            let mut packet=format!("{prefix}\nMENU\n");
            for l in options.lines() {
                if l.starts_with("V1\t") || l.starts_with("M1\t") || l.starts_with("F1\t") || l.starts_with("J1\t") {
                    let id=l.split('\t').nth(1).unwrap();
                    if actor.is_some_and(|required|id!=required){continue}
                    candidates.push(id);
                }
                packet.push_str(l);
                packet.push('\n');
            }
            let reply=ask(&packet);
            let fields:Vec<_>=reply.split('\t').collect();
            assert!(reply.starts_with("GROUND\t2\t"),"{phase} {actor:?} {reply}");
            assert_eq!(candidates[fields[3].parse::<usize>().unwrap()],fields[2]);
        }
    }
    drop(input);
    assert!(worker.wait().unwrap().success());
}
