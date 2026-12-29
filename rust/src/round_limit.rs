// The agreed two-side BV format. A harness guard never enters this module.
use super::Mech;
use bot_sim::mech::MOST_UNITS;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    /// Rounds remaining AFTER the round simulated by the search.
    pub after: u32,
    // UNIT and GONE slots stay in the same order, even when FIRE flips both teams. `None`: MegaMek's own turn limit, after which an
    // undecided game is a draw whoever has more left.
    initial: Option<[u16; MOST_UNITS]>,
}

thread_local! { static CLOCK: std::cell::Cell<Option<Clock>> = const { std::cell::Cell::new(None) }; }
pub fn current() -> Option<Clock> { CLOCK.with(|c| c.get()) }
pub fn set(clock: Option<Clock>) { CLOCK.with(|c| c.set(clock)); }
/// No round follows once `rounds` have been played from here, the present one among them.
pub fn over(rounds: u32) -> bool { current().is_some_and(|c| rounds > c.after) }

impl Clock {
    pub fn new(after: u32, values: impl Iterator<Item = u16>, count: usize) -> Result<Self, &'static str> {
        let mut initial = [0; MOST_UNITS];
        if count > MOST_UNITS || count == 0 { return Err("LIMIT roster"); }
        let mut values = values;
        for v in &mut initial[..count] {
            *v = values.next().filter(|x| *x > 0).ok_or("LIMIT starting BV")?;
        }
        if values.next().is_some() { return Err("LIMIT extra BV"); }
        Ok(Self { after, initial: Some(initial) })
    }

    pub fn parse(row: &[&str], round: u32, count: usize) -> Result<Self, &'static str> {
        let (n, start) = match row {
            ["LIMIT", n, "bv5", start] => (n, Some(start)),
            ["LIMIT", n, "draw"] => (n, None),
            _ => return Err("LIMIT fields or rule"),
        };
        let n = n.parse::<u32>().map_err(|_| "LIMIT rounds")?;
        let after = n.checked_sub(round).ok_or("LIMIT expired")?;
        let Some(start) = start else { return Ok(Self { after, initial: None }) };
        Self::new(after, start.split(',').map(|x| x.parse().unwrap_or(0)), count)
    }

    /// `None` if nothing is counted at the end.
    pub fn tally(self, units: &[Mech]) -> Option<Tally> {
        let mut bv = Tally { left: [0; 2], total: [0; 2] };
        for (m, v) in units.iter().zip(self.initial?) {
            let t = m.team as usize;
            bv.total[t] += i64::from(v);
            if m.alive { bv.left[t] += i64::from(v); }
        }
        Some(bv)
    }
}

pub struct Tally { pub left: [i64; 2], pub total: [i64; 2] }
impl Tally {
    /// Side zero. Elimination takes precedence even with a lone survivor worth less than 5%.
    pub fn result(&self) -> i8 {
        let [a, b] = self.left;
        if a == 0 || b == 0 { return (a-b).signum() as i8; }
        let [x, y] = self.total;
        let diff = a*y - b*x;
        if diff.abs()*20 < x*y { 0 } else { diff.signum() as i8 }
    }

    pub fn gap(&self) -> f64 {
        let [a, b] = self.left;
        let [x, y] = self.total;
        (a*y - b*x) as f64 / (x*y) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_and_strict_draw_band() {
        let score = |a, b| Tally { left: [a, b], total: [1000, 2000] }.result();
        assert_eq!([score(600, 1200), score(649, 1200), score(650, 1200), score(550, 1200)], [0, 0, 1, -1]);
        assert_eq!([score(1, 0), score(0, 1), score(0, 0)], [1, -1, 0]);
    }

    #[test]
    fn declaration_needs_complete_starting_values() {
        let parse = |n, rule, bv| Clock::parse(&["LIMIT", n, rule, bv], 3, 2);
        assert_eq!(parse("15", "bv5", "1200,800").unwrap().after, 12);
        assert_eq!(parse("3", "bv5", "1200,800").unwrap().after, 0);
        assert!(parse("2", "bv5", "1,2").is_err());
        assert!(parse("3", "other", "1,2").is_err());
        assert!(parse("3", "draw", "1,2").is_err());
        let own = Clock::parse(&["LIMIT", "4", "draw"], 3, 2).unwrap();
        assert!(own.after == 1 && own.tally(&[]).is_none());
        assert!(Clock::parse(&["LIMIT", "2", "draw"], 3, 2).is_err());
        let past = |rounds| { set(Some(own)); let v = over(rounds); set(None); v };
        assert_eq!([past(1), past(2), over(99)], [false, true, false]);
        for bad in ["1", "1,2,3", "0,2", "65536,1", "1,x"] { assert!(parse("3", "bv5", bad).is_err()); }
    }
}
