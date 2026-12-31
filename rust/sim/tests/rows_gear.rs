//! Test startup settings in a fresh process. The parent may have already read its environment.
use bot_sim::equipment_switches::*;

#[test]
fn optional_orders_are_enabled_together() {
    if let Ok(value) = std::env::var("ROWS_TEST_EXPECTED") {
        let enabled = value == "1";
        let s = EquipmentSwitches::of_program();
        for bit in [WEAPONS_OFF, ELECTRONICS_OFF, TAG_STEP, BOOSTED_WALK_ON, BLADE_IN_PUNCH] {
            assert_eq!(s.on(bit), enabled, "bit {bit}");
        }
        assert_eq!(bot_sim::aiming::at_mobile_targets(), std::env::var("BOT_AIM_MOBILE").as_deref() == Ok("1"));
        assert!(s.on(SINKS_OFF), "explicit mask retained");
        assert!(!s.on(HEX_SHOTS | SIDE_CHOICE | DFA_MISS_HEX));
        return;
    }
    for value in ["", "0", "1", "yes"] {
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", "optional_orders_are_enabled_together"])
            .env_remove("BOT_AIM_MOBILE").env_remove("BOT_ROWS")
            .env("BOT_EQUIPMENT_RULES", "2").env("ROWS_TEST_EXPECTED", value);
        if !value.is_empty() { cmd.env("BOT_ROWS", value); }
        for mobile in ["0","1"] {
            let result = cmd.env("BOT_AIM_MOBILE",mobile).output().unwrap();
            assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stdout));
        }
    }
}
