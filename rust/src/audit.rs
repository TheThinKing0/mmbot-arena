// Where Council's candidates come from, what its search makes of them and what each step costs. BOT_COUNCIL_AUDIT=<file> writes one
// JSON line for every decision; off by default, and no answer depends on it. On a share of the decisions (BOT_COUNCIL_AUDIT_SHARE,
// default 0) every candidate, and candidates that Council does not offer, are also played on BOT_COUNCIL_AUDIT_SEEDS (64) other
// dice, in two halves: `audit_deep.rs`. With BOT_COUNCIL_AUDIT_TRUTH=<n> up to n moves of a close look are also written with every die's
// value, the fitted score's terms and the vote's three judges, and handed to the league to be played on to the end (truth.rs). BOT_COUNCIL_AUDIT_JOINT=1
// looks closely only where several Meks may still move. Decisions of Queen's own search are looked at closely only with BOT_COUNCIL_AUDIT_QUEEN=1. Read by arena/livebot/tools/best_of/ensemble.py.
use super::*;
use std::cell::{Cell, RefCell};

/// Who offered a move. A candidate of the search can have several.
pub const WIN: u32 = 1; // the vote's winner
pub const PRET: u32 = 1 << 1; // Pretender's own choice
pub const HELD: u32 = 1 << 2; // the best of Queen's three by her weighed score
pub const SPAT: u32 = 1 << 3; // the spatial proposer's finalist with the best mark of the sampled judge
pub const PLAIN: u32 = 1 << 4; // the best run without a booster, beside a boosted one
pub const RANK: u32 = 1 << 5; // Queen's two-ply ranking, with its place
pub const COVER: u32 = 1 << 6; // `wide_extras`
pub const BAND: u32 = 1 << 7; // four bits: ranges 0-3, 4-6, 7-9, 10 and more
pub const REAR: u32 = 1 << 11;
pub const CONTACT: u32 = 1 << 12; // the way to the enemy after quiet rounds
pub const VOICE: u32 = 1 << 13; // the pick of Queen's own search
pub const FINAL: u32 = 1 << 14; // another finalist of the spatial proposer
pub const STAY: u32 = 1 << 15; // no move at all
pub const LEGAL: u32 = 1 << 16; // found among all legal moves only
pub const NEAR: u32 = 1 << 17; // the hex and facing of the search's pick turned or shifted by one
pub const HERD: u32 = 1 << 18; // the standing end nearest the middle of the unit's friends
pub const EVADE: u32 = 1 << 19; // the largest target movement modifier, then Pretender's score
pub const QUEEN1: u32 = 1 << 20; // the released Queen's own move for the unit
pub const TURN: u32 = 1 << 21; // the unit's first candidate turned by one hexside
pub const SCOUT: u32 = 1 << 22; // found by the quick look at many legal moves (`council_move::scout`)
pub const MUSE: u32 = 1 << 25;
pub const RESERVE: u32 = 1 << 26;
pub const REACH: u32 = 1 << 24; // `reach_move`
pub const STAGE: u32 = 1 << 27; // a hidden end with a supported shot next turn
pub const SCOUT_MORE: u32 = 1 << 23; // in a close look: the fifth to eighth of a quick look for eight

pub fn extra_bit(tag: &str) -> u32 {
    match tag { "cover" => COVER, "band0_3" => BAND, "band4_6" => BAND << 1, "band7_9" => BAND << 2, "band10" => BAND << 3, "rear" => REAR,
        "flank" => 1 << 28, "arcguard" => 1 << 29, "brawl" => 1 << 30, _ => 0 }
}

/// Clocks of a decision, in microseconds: the vote's three proposers, its judges, the ranking, the extras, the way to the enemy,
/// Queen's pick, the simulated rounds, all of it.
pub const PARTS: [&str; 10] = ["pretender", "queen", "spatial", "judges", "ranking", "extras", "contact", "voice", "rounds", "all"];

#[derive(Default)]
struct Notes {
    offers: Vec<(usize, MoveCandidate, u32, u8)>,
    us: [u64; 10],
    /// Time of the audit's own work inside the decision, which is taken off the whole.
    own: u64,
    volleys: Vec<(String, &'static str)>,
}
thread_local! {
    static NOTES: RefCell<Notes> = RefCell::new(Notes::default());
    /// Set while the outer decision of this thread is being made; cleared inside the audit's own extra work.
    static LISTENING: Cell<bool> = const { Cell::new(false) };
    static WHERE: RefCell<String> = const { RefCell::new(String::new()) };
}

fn file() -> Option<&'static std::sync::Mutex<fs::File>> {
    static F: std::sync::OnceLock<Option<std::sync::Mutex<fs::File>>> = std::sync::OnceLock::new();
    F.get_or_init(|| env::var("BOT_COUNCIL_AUDIT").ok().filter(|p| !p.is_empty())
        .map(|p| std::sync::Mutex::new(fs::OpenOptions::new().create(true).append(true).open(p).unwrap()))).as_ref()
}
pub fn setting(name: &str, default: f64) -> f64 { env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default) }
pub fn wanted() -> bool { file().is_some() }
pub fn on() -> bool { LISTENING.with(|x| x.get()) }

/// The game and round a decision belongs to, from whoever knows it (the simulator league).
pub fn set_place(text: String) { WHERE.with(|w| *w.borrow_mut() = text); }
pub fn place() -> String { WHERE.with(|w| w.borrow().clone()) }

pub struct Listening(bool);
impl Drop for Listening { fn drop(&mut self) { LISTENING.with(|x| x.set(self.0)); } }
/// Starts the notes of a decision, unless one is already being noted on this thread (Queen's search inside Council's).
pub fn begin() -> Option<Listening> {
    // A place that begins with "!" is a game the league plays for its own measurements (truth.rs): no notes of it.
    if !wanted() || on() || DEAF.with(|x| x.get()) || WHERE.with(|w| w.borrow().starts_with('!')) { return None; }
    NOTES.with(|n| *n.borrow_mut() = Notes::default());
    Some(Listening(LISTENING.with(|x| x.replace(true))))
}
thread_local! { static DEAF: Cell<bool> = const { Cell::new(false) }; }
pub struct Deaf(bool, bool);
impl Drop for Deaf { fn drop(&mut self) { LISTENING.with(|x| x.set(self.0)); DEAF.with(|x| x.set(self.1)); } }
/// Work whose candidates are not those of the decision being noted.
pub fn aside() -> Deaf { Deaf(LISTENING.with(|x| x.replace(false)), DEAF.with(|x| x.replace(true))) }
pub struct Own(Deaf, u64);
impl Drop for Own { fn drop(&mut self) { if self.0.0 { let spent = clock() - self.1; NOTES.with(|n| n.borrow_mut().own += spent); } } }
/// Work that only the audit asks for: it is not part of the decision's time either.
pub fn own() -> Own { Own(aside(), clock()) }

pub fn offer(unit: usize, m: &MoveCandidate, bits: u32, place: usize) {
    if on() { NOTES.with(|n| n.borrow_mut().offers.push((unit, *m, bits, place.min(255) as u8))); }
}
/// Who offered this move of this unit, and its best place in the ranking (255: not ranked).
pub fn offered(unit: usize, m: &MoveCandidate) -> (u32, u8) {
    NOTES.with(|n| n.borrow().offers.iter().filter(|o| o.0 == unit && o.1.same_end(m))
        .fold((0, 255), |(bits, place), o| (bits | o.2, if o.2 & RANK != 0 { place.min(o.3) } else { place })))
}
pub fn volley(key: String, kind: &'static str) { if on() { NOTES.with(|n| n.borrow_mut().volleys.push((key, kind))); } }
pub fn volley_kinds(key: &str) -> Vec<&'static str> {
    NOTES.with(|n| n.borrow().volleys.iter().filter(|v| v.0 == key).map(|v| v.1).collect())
}

/// Microseconds on the wall: Windows counts a thread's processor time in steps of 15.6 ms, too coarse for the parts of a decision. On a
/// loaded machine only the shares mean something; absolute times want a timing run.
fn clock() -> u64 { static T: std::sync::OnceLock<Instant> = std::sync::OnceLock::new(); T.get_or_init(Instant::now).elapsed().as_micros() as u64 }
pub fn now() -> u64 { if wanted() { clock() } else { 0 } }
/// `f`, with its time added to part `k` of the decision being noted.
pub fn timed<T>(k: usize, f: impl FnOnce() -> T) -> T {
    if !on() { return f(); }
    let t = clock();
    let out = f();
    NOTES.with(|n| n.borrow_mut().us[k] += clock() - t);
    out
}
pub fn times() -> [u64; 10] { NOTES.with(|n| { let n = n.borrow(); let mut us = n.us; us[9] = us[9].saturating_sub(n.own); us }) }
/// The clock now, for `add`.
pub fn lap() -> u64 { if on() { clock() } else { 0 } }
/// The time since `since` goes to part `k`.
pub fn add(k: usize, since: u64) { if on() { NOTES.with(|n| n.borrow_mut().us[k] += clock() - since); } }

/// Whether this decision is one of the share that is looked at closely: the same decisions whenever a game is played again.
pub fn drawn(s: &PublicState, seed: u64) -> bool {
    let share = setting("BOT_COUNCIL_AUDIT_SHARE", 0.0);
    if share <= 0.0 { return false; }
    let text = format!("{seed}{:?}{:?}", s.order, s.mechs.iter().map(|m| (m.pos.x, m.pos.y, m.facing, m.total_armor(), m.heat, m.alive)).collect::<Vec<_>>());
    (fnv64(text.as_bytes()) >> 11) as f64 / (1u64 << 53) as f64 <= share
}

thread_local! { static ASKED: RefCell<Vec<(usize, usize, MoveCandidate)>> = const { RefCell::new(Vec::new()) }; }
/// Moves of the last close look whose worth is to be found by playing on from them (the league's truth.rs): place in the look, unit, move.
pub fn ask_truth(rows: Vec<(usize, usize, MoveCandidate)>) { ASKED.with(|a| *a.borrow_mut() = rows); }
pub fn take_asked() -> Vec<(usize, usize, MoveCandidate)> { ASKED.with(|a| std::mem::take(&mut *a.borrow_mut())) }

pub fn write(line: &str) {
    if let Some(f) = file() { let mut f = f.lock().unwrap(); f.write_all(line.as_bytes()).unwrap(); f.write_all(b"\n").unwrap(); }
}

/// What a move is, for a reader of the log: end hex, facing, mode, hexes, heat, prone, booster, attack; then the nearest enemy, whether
/// any enemy sees the end hex, the woods there, and how many enemies have the end hex in their rear arc's reach reversed (ours in theirs).
pub fn describe(s: &PublicState, unit: usize, m: &MoveCandidate) -> String {
    let me = &s.mechs[unit];
    let foes: Vec<&Mech> = s.mechs.iter().filter(|e| e.alive && e.team != me.team).collect();
    let near = foes.iter().map(|e| m.dest.distance(e.pos)).min().unwrap_or(99);
    let was = foes.iter().map(|e| me.pos.distance(e.pos)).min().unwrap_or(99);
    let seen = foes.iter().filter(|e| compute_los(&s.board, e.pos, e.prone, m.dest, m.end_prone).has_los).count();
    let rear = foes.iter().filter(|e| matches!(bot_sim::los::hit_arc(m.dest, m.facing, e.pos), bot_sim::los::Arc::Rear)).count();
    // For reading why a Mek lies down: who would see it standing in the end hex, against how many of those it would have partial cover
    // there, who saw it where it began, and whether it lay there already.
    let standing: Vec<_> = foes.iter().map(|e| compute_los(&s.board, e.pos, e.prone, m.dest, false)).filter(|l| l.has_los).collect();
    let (up, cover) = (standing.len(), standing.iter().filter(|l| l.partial_cover).count());
    let before = foes.iter().filter(|e| compute_los(&s.board, e.pos, e.prone, me.pos, me.prone).has_los).count();
    let h = s.board.get(m.dest);
    format!("{{\"x\":{},\"y\":{},\"f\":{},\"mode\":{},\"hexes\":{},\"heat\":{},\"prone\":{},\"boost\":{},\"attack\":{},\"stays\":{},\"near\":{near},\"was\":{was},\"seen\":{seen},\"up\":{up},\"cover\":{cover},\"before\":{before},\"lay\":{},\"rear\":{rear},\"woods\":{},\"water\":{},\"level\":{}}}",
        m.dest.x, m.dest.y, m.facing, m.mode as u8, m.hexes_moved, m.heat, u8::from(m.end_prone), m.boost, u8::from(m.run_path.attack().is_some()),
        u8::from(m.dest == me.pos), u8::from(me.prone), h.woods, h.water, h.elevation)
}
