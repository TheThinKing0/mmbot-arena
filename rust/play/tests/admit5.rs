//! Exercise both seats through play's real entry point. Its main sets the fixed search
//! configuration before either bot is initialized, which a Rust unit-test process does not.
use std::{env, fs, path::PathBuf, process::Command};

#[test]
fn admit5_queen_and_council() {
    let meks = PathBuf::from(env::var_os("BOT_TEST_MEKS").unwrap());
    let data = meks.parent().unwrap().parent().unwrap();
    let play = env!("CARGO_BIN_EXE_play");
    let file = PathBuf::from(play).with_file_name(format!("admit5-{}.txt", std::process::id()));
    // Core pp.78,194,196. The Hachiwara has both charge weapons. The Turkina's
    // HarJel slots are themselves armoured (pp.207-208). The Quickdraw has a
    // changed SRM bin and a changed LRM bin (pp.192-193).
    for enemy in [
        "bv 1000  file mekfiles/meks/3085u/ONN/Turkina U.mtf",
        "bv 1192  file mekfiles/meks/3039u/Quickdraw QKD-4G.mtf|RT.4=inferno,LT.4=semi-guided",
    ] {
        let text = format!("board boards/GrassLands/16x17 Grasslands Foothills 1.board\n\
            unit 1  hex 0808  facing S  gunnery 4  piloting 5  bv 2385  file mekfiles/meks/3055U/Hachiwara HCA-6P.mtf\n\
            unit 2  hex 0810  facing N  gunnery 4  piloting 5  {enemy}\n");
        fs::write(&file, text).unwrap();
        for bots in [["queen", "council"], ["council", "queen"]] {
            let run = Command::new(play).arg("game").arg(&file).args(bots).arg("--data").arg(data)
                .args(["--seed", "9288", "--rounds", "2", "--log", "-"])
                .env("BOT_EQUIPMENT_RULES", "32").env("BOT_THREADS", "1")
                .output().unwrap();
            let log = String::from_utf8_lossy(&run.stdout);
            assert!(run.status.success() && log.contains("Round 1:") && log.contains("digest ")
                && (!log.contains("unresolved after") || log.contains("undecided after 2 rounds"))
                && !log.contains("could not play") && !log.contains("panic:"),
                "{bots:?} {enemy}\n{log}\n{}", String::from_utf8_lossy(&run.stderr));
        }
    }
    fs::remove_file(file).unwrap();
}
