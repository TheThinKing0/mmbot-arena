//! One immutable label per distinct design loaded by a process. Retain the
//! exact 48 bytes used for equality, debug output and old trace hashes.
//! Mech is Copy, so the catalogue must outlive every roster and worker.
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

type Label = [u8; 48];

pub(crate) fn intern(bytes: Label) -> &'static Label {
    // Hex targets are made in the hot attack loop, outside the design loader.
    const HEX: Label = {
        let mut name = [0; 48];
        name[0] = b'h';
        name[1] = b'e';
        name[2] = b'x';
        name
    };
    if bytes == HEX { return &HEX; }
    static NAMES: OnceLock<Mutex<HashSet<&'static Label>>> = OnceLock::new();
    let mut names = NAMES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&stored) = names.get(&bytes) { return stored; }
    let stored: &'static Label = Box::leak(Box::new(bytes));
    names.insert(stored);
    stored
}

#[test]
fn identical_names_share_storage_and_print_the_same_bytes() {
    let bytes = [65; 48];
    let first = intern(bytes);
    assert!(std::ptr::eq(first, intern(bytes)));
    assert_eq!(format!("{first:?}"), format!("{bytes:?}"));
    assert_ne!(first, intern([66; 48]));
}
