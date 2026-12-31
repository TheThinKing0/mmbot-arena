//! Installed by the kit before any process-wide rule or plan is latched.
//! Standalone tools retain their individual settings when no profile is supplied.
const TABLE: &str = include_str!("kit_capabilities.txt");

fn profile(which: &str, mut set: impl FnMut(&str, &str)) -> Result<String, &'static str> {
    // The server's KIT1 "all" means every row *in the receipt*. For a
    // selection reconstruct those rows from the worker's own table.
    let mut selected = which.strip_prefix("only:").map(|s| s.split(',').peekable());
    if selected.is_none() && !matches!(which, "off" | "all") {
        return Err("unknown kit profile");
    }
    let enabled = which != "off";
    let mut fields = vec!["KIT1".to_string(), if enabled { "all" } else { "off" }.to_string()];
    let mut mask = 0_u32;
    for row in TABLE.lines() {
        let words = row.split_ascii_whitespace().collect::<Vec<_>>();
        let [name, _, variable, bits] = words.as_slice() else { return Err("invalid kit table") };
        if let Some(names) = &mut selected {
            if names.peek() != Some(name) { continue; }
            names.next();
        }
        if enabled {
            mask |= bits.parse::<u32>().map_err(|_| "invalid equipment mask")?;
            if *variable != "-" { set(variable, "1"); }
        }
        fields.push(words.join(" "));
    }
    if selected.is_some_and(|mut names| names.next().is_some()) {
        return Err("unknown, duplicate or unordered capability");
    }
    if mask != 0 { set("BOT_EQUIPMENT_RULES", &mask.to_string()); }
    Ok(fields.join(";"))
}

pub fn start() -> bool {
    let query = std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--kit-capabilities"));
    let Some(which) = std::env::var_os("BOT_KIT_PROFILE").or_else(|| query.then(|| "off".into())) else {
        return false;
    };
    for key in ["BOT_MIXED_FLIP", "BOT_SIDESLIP"] { std::env::remove_var(key); }
    let receipt = profile(&which.to_string_lossy(), |k, v| std::env::set_var(k, v))
        .unwrap_or_else(|why| { eprintln!("{why}"); std::process::exit(2) });
    if query { println!("{receipt}"); }
    query
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_menu_switches_are_independent() {
        for (row, key) in [("mixed_flip","BOT_MIXED_FLIP"),("sideslip","BOT_SIDESLIP")] {
            let mut got = Vec::new();
            profile(&format!("only:{row}"), |k,v| got.push((k.to_owned(),v.to_owned()))).unwrap();
            assert_eq!(got, [(key.to_string(),"1".to_string())]);
        }
    }
    #[test]
    fn selected_rows_are_bound_in_table_order() {
        for bad in ["only:", "only:unknown", "only:c3,c3", "only:mobile,rows"] {
            assert!(profile(bad, |_, _| {}).is_err());
        }
        let mut settings = std::collections::HashMap::new();
        let reply = profile("only:c3,mobile", |k,v| { settings.insert(k.to_string(), v.to_string()); }).unwrap();
        assert_eq!(reply, "KIT1;all;c3 queen.c3 - 272;mobile - BOT_AIM_MOBILE 0");
        assert_eq!(settings.len(), 2);
        assert_eq!(settings["BOT_EQUIPMENT_RULES"], "272");
        assert_eq!(settings["BOT_AIM_MOBILE"], "1");
    }
    #[test]
    fn profile_is_explicit_and_unions_independent_masks() {
        assert!(profile("off", |_, _| panic!("unexpected default")).unwrap().starts_with("KIT1;off;"));
        assert!(profile("other", |_, _| unreachable!()).is_err());
        let mut settings = std::collections::HashMap::new();
        profile("all", |k,v| { settings.insert(k.to_string(), v.to_string()); }).unwrap();
        assert_eq!(settings["BOT_EQUIPMENT_RULES"], "16777528");
        for key in ["BOT_BRIDGES", "BOT_ROWS", "BOT_AIM_MOBILE", "BOT_EXPOSURE", "BOT_ARROW_SMOKE", "BOT_VICTORY", "BOT_OBJECTIVES"] {
            assert_eq!(settings[key], "1");
        }
    }
}
