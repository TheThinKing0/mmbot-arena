//! Optional referee log. Open only around actual resolution, never inside forecasts.
//! These rows may include a private grid, so do not send them to a playing seat.
use crate::{hex::Coord, mech::Mech};
use std::cell::RefCell;

thread_local! {
    static EVENTS: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

pub struct Capture;
impl Capture {
    pub fn begin() -> Self {
        EVENTS.with(|events| *events.borrow_mut() = Some(Vec::new()));
        Self
    }

    pub fn finish(self) -> Vec<String> {
        EVENTS.with(|events| events.take().unwrap_or_default())
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        EVENTS.with(|events| events.take());
    }
}

pub(crate) fn event(row: impl FnOnce() -> String) {
    EVENTS.with(|events| {
        if let Some(out) = events.borrow_mut().as_mut() { out.push(row()); }
    });
}

pub(crate) fn impact(actor:usize, mount:usize, kind:&str, aim:Coord, center:Option<Coord>) {
    event(|| {
        let p = center.map_or_else(|| "-".to_owned(), |c| format!("{},{}",c.x,c.y));
        format!("ART1\timpact\t{actor}\t{mount}\t{kind}\t{},{}\t{p}",aim.x,aim.y)
    });
}

pub(crate) fn loss(ms:&[Mech], actor:usize, victim:usize, lost:u32) {
    if lost==0 {return;}
    event(|| {
        let relation=match ms.get(actor) {
            Some(a) if a.team==ms[victim].team => "friend",
            Some(_) => "enemy",
            None => "unknown",
        };
        format!("ART1\tloss\t{actor}\t{victim}\t{relation}\t{lost}")
    });
}
