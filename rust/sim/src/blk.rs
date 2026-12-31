//! Shared BLK syntax. Preserve ordering within equipment blocks, including repeated mounts.
//! A design key is not a server equipment number.
use std::collections::BTreeMap;

#[derive(Debug)]
pub struct Blk<'a>(BTreeMap<String, Vec<&'a str>>);

impl<'a> Blk<'a> {
    pub fn read(text: &'a str) -> Result<Self, String> {
        let mut fields = BTreeMap::new();
        let mut key: Option<String> = None;
        let mut values = Vec::new();
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(k) = &key {
                if line.starts_with("</") && line.ends_with('>') {
                    if !line[2..line.len() - 1].eq_ignore_ascii_case(k) {
                        return Err(format!("unmatched {line}"));
                    }
                    let name = key.take().unwrap();
                    if fields.insert(name, std::mem::take(&mut values)).is_some() {
                        return Err(format!("duplicate {line}"));
                    }
                } else {
                    values.push(line);
                }
            } else {
                let name = line
                    .strip_prefix('<')
                    .and_then(|l| l.strip_suffix('>'))
                    .filter(|s| !s.is_empty() && !s.starts_with('/'))
                    .ok_or("expected BLK field")?;
                key = Some(name.to_ascii_lowercase());
            }
        }
        if key.is_some() {
            return Err("unterminated BLK field".into());
        }
        Ok(Self(fields))
    }

    pub fn get(&self, key: &str) -> Option<&[&'a str]> {
        self.0.get(&key.to_ascii_lowercase()).map(Vec::as_slice)
    }
    pub fn one(&self, key: &str) -> Result<&'a str, String> {
        match self.get(key) {
            Some([v]) => Ok(v),
            _ => Err(format!("missing or invalid {key}")),
        }
    }
    pub fn number(&self, key: &str) -> Result<u16, String> {
        self.one(key)?.parse().map_err(|_| format!("invalid {key}"))
    }
}

#[test]
fn blk_preserves_duplicates_within_a_block_only() {
    let b = Blk::read("# note\r\n<Body Equipment>\nMG\nMG\n</body equipment>").unwrap();
    assert_eq!(b.get("BODY Equipment").unwrap(), ["MG", "MG"]);
    for bad in ["<k>\n1", "<x>\n</y>", "<x>\n</x>\n<X>\n</X>"] {
        assert!(Blk::read(bad).is_err());
    }
}
