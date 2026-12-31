//! A request-local work allowance and the public forces outside a tactical view.
//! This is not an opponent model. Neither seat nor program name is an input.
use super::{MoveCandidate, PublicState};
use std::cell::Cell;

#[derive(Clone, Copy, Default)]
pub struct View {
    units: usize,
    paths: usize,
    // [own, enemy] by bearing. Values are visible roster counts and BV.
    outside: [[(u32,u32);6];2],
}
thread_local! { static CURRENT: Cell<Option<View>> = const { Cell::new(None) }; }

pub struct Scope(Option<View>);
impl Drop for Scope {
    fn drop(&mut self) { CURRENT.set(self.0); }
}
pub fn current() -> Option<View> { CURRENT.get() }

pub fn enter(line: &str) -> Result<Scope, &'static str> {
    let mut fields = line.split('\t');
    if fields.next()!=Some("VIEW2") {return Err("view header");}
    let mut num = || fields.next().and_then(|s|s.parse::<u32>().ok()).ok_or("view number");
    let mut v = View { units:num()? as usize, paths:num()? as usize, ..View::default() };
    if v.units==0 || v.paths==0 {return Err("empty view");}
    let mut count=0u64;
    for side in &mut v.outside {
        for row in side { *row=(num()?,num()?); count+=u64::from(row.0); }
    }
    if fields.next().is_some() || count>=v.units as u64 {return Err("view roster");}
    Ok(Scope(CURRENT.replace(Some(v))))
}

impl View {
    pub fn pressure(self) -> f64 {
        // Blend continuously from the full allowance toward the smaller
        // race. With 24 units or fewer the ordinary allowance is unchanged.
        let excess=(self.units as f64-24.).max(0.);
        (excess * (self.paths as f64 / 2400.).sqrt() / 20.).clamp(0.,1.)
    }

    // Path work grows with the number of units that can reply and the size
    // of their menus. Clamp only the ends, not particular roster sizes.
    pub fn work(self, legal:usize) -> (usize, usize) {
        let load = (self.paths as f64 / 2400.).sqrt()
            * (self.units as f64 / 24.).powf(0.25)
            * (legal.max(24) as f64 / 180.).powf(0.20);
        let mix=self.pressure();
        // Keep the ordinary single-actor ballot and its extra proposals
        // together for typical company-sized views. As path work increases,
        // reduce repeat draws before dropping most of the nominees.
        let width=(18. / load.powf(0.32)).clamp(5.,16.);
        let samples=(30. / load.sqrt()).clamp(8.,32.);
        let ordinary=if super::search_plan::plan().quick!=0 {16.} else {48.};
        ((16.+mix*(width-16.)).round() as usize,
         (ordinary+mix*(samples.min(ordinary)-ordinary)).round() as usize)
    }

    /// A small positional term on the same scale as the end-of-round score.
    /// Preserve the local result when there are no omitted forces. Pressure
    /// from several bearings discourages leaving one's rear exposed.
    pub fn adjustment(self, s:&PublicState, actor:usize, mv:&MoveCandidate) -> f64 {
        let mut value=0.;
        let mut mass=0.;
        let unit=&s.mechs[actor];
        for (side, bins) in self.outside.iter().enumerate() {
            for (bearing,&(count,bv)) in bins.iter().enumerate() {
                let weight=f64::from(count)+f64::from(bv)/1200.;
                if weight==0. { continue; }
                let turn=mv.facing.abs_diff(bearing as u8);
                let arc=f64::from(turn.min(6-turn));
                let progress=if unit.walk_on!=0 || mv.dest==unit.pos {0.} else {
                    let t=unit.pos.direction_to(mv.dest).abs_diff(bearing as u8);
                    (1. - f64::from(t.min(6-t))*2./3.) * f64::from(mv.dest.distance(unit.pos).min(8))
                };
                mass+=weight;
                value+=weight*if side==0 {0.25*progress} else {1.0-arc+0.12*progress};
            }
        }
        0.003*value/(mass+4.)
    }
}

// Leave time to check the chosen path and write the reply.
pub fn finish_round(until: Option<std::time::Instant>) -> bool {
    until.is_some_and(|end| end.saturating_duration_since(std::time::Instant::now())
        <= std::time::Duration::from_millis(1200))
}

#[test]
fn window_keeps_the_nominees() {
    let game=View { units:48, paths:5016, ..View::default() };
    let (width,rolls)=game.work(410);
    assert!(width>=12 && rolls>=width);
    let larger=View { units:200, paths:26000, ..View::default() };
    assert!(larger.work(410).0 < width && larger.work(410).1 <= rolls);
    assert!(!finish_round(None));
    assert!(finish_round(Some(std::time::Instant::now())));
}

#[test]
fn allowance_is_monotone_and_scoped() {
    let mut prior=(usize::MAX,usize::MAX);
    for n in 1..=240 {
        let v=View{units:n,paths:100*n,..View::default()};
        let cur=v.work(120);
        assert!(cur.0<=prior.0 && cur.1<=prior.1);
        prior=cur;
    }
    let line=format!("VIEW2\t100\t9000{}", "\t1\t1000".repeat(12));
    {let _guard=enter(&line).unwrap();assert!(current().is_some());}
    assert!(current().is_none());
    assert!(enter(&(line+"\t1")).is_err());
}
