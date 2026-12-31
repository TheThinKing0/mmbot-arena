// Score a bounded menu of paths the client has already checked. Server IDs,
// coordinates and the board stay on the client, so no compact index can alias.
// The client uses the same menu for a walk-on and a deployment zone.
use super::{number, role, R};

pub(super) fn answer(raw: &str) -> R<String> {
    let mut lines = raw.lines();
    let policy = lines.next().and_then(|h| h.strip_prefix("FIELD1\t")).ok_or("field header")?;
    let council = role(policy)? == 17;
    let mut best = None;
    for (i, line) in lines.by_ref().enumerate() {
        if line == "END" {
            break;
        }
        let fields = line.split('\t').map(number::<i32>).collect::<R<Vec<_>>>()?;
        let [fire, incoming, cover, travel, cost, risk, distance, turn, prone] = fields[..] else {
            return Err("field path".into());
        };
        if fields.iter().any(|&v| v < 0) || turn > 3 || prone > 1 {
            return Err("field value".into());
        }
        // Compare fire in arc to return fire, giving Council the more cautious
        // exchange. Prefer closing outside reach, with room for cover and turns.
        let defence = match travel { 0..=2 => 0, 3..=4 => 1, 5..=6 => 2, 7..=9 => 3, _ => 4 };
        let score = i64::from(fire) * 10
            - i64::from(incoming) * i64::from((if council { 11 } else { 9 }) - (cover.min(3) + defence))
            + i64::from(cover.min(3) + defence) * 40 - i64::from(cost) * 6
            - i64::from(risk) * 120 - i64::from(distance) * 26
            - i64::from(turn) * 48 - i64::from(prone) * 180;
        if best.is_none_or(|(v, _)| v < score) { best = Some((score, i)); }
    }
    if !raw.ends_with("\nEND\n") || lines.next().is_some() { return Err("field end".into()); }
    Ok(format!("FIELD1\t{}", best.ok_or("no legal paths")?.1))
}

#[test]
fn field_is_an_index_into_the_current_menu() {
    let name = if role("queen").is_ok() { "queen" } else { "council" };
    let frame = format!("FIELD1\t{name}\n0\t0\t0\t0\t0\t0\t50000\t3\t0\n10\t0\t1\t3\t3\t0\t4\t0\t0\nEND\n");
    assert_eq!(answer(&frame).unwrap(), "FIELD1\t1");
    assert!(answer(&frame.replace("END", "END\nEND")).is_err());
    assert!(answer(&frame.replace("50000", "-1")).is_err());
}
