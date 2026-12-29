//! The groups of Mek designs and equipment that joined after release 0.1.4. Each is on unless its setting is "0", which
//! older games need to be replayed. The bridge asks the same question (`X6.group` in X6.java).
pub fn on(setting: &str) -> bool {
    std::env::var_os(setting).is_none_or(|value| value != "0")
}
