// E5: rank the public legal menu once, before any simulations of the extended list.
use super::*;
use std::{
    io::Read,
    net::{SocketAddr, TcpStream},
    sync::Mutex,
    time::Duration,
};

type Entry = (usize, MoveCandidate);
const MAGIC: u32 = 0x4d390001;

// Decision threads are short lived. Lend each concurrent game a separate stream
// from the process pool. Never retry a truncated reply as a different decision.
static POOL: Mutex<Vec<TcpStream>> = Mutex::new(Vec::new());

fn exchange(data: &[u8], n: usize) -> io::Result<Vec<usize>> {
    let mut stream = POOL.lock().unwrap().pop();
    if stream.is_none() {
        let addr: SocketAddr = env::var("BOT_MUSE")
            .unwrap_or_default()
            .parse()
            .map_err(|_| io::Error::other("set BOT_MUSE=127.0.0.1:port"))?;
        if !addr.ip().is_loopback() {
            return Err(io::Error::other("BOT_MUSE must be local"));
        }
        let s = TcpStream::connect_timeout(&addr, Duration::from_secs(5))?;
        s.set_nodelay(true)?;
        s.set_read_timeout(Some(Duration::from_secs(30)))?;
        s.set_write_timeout(Some(Duration::from_secs(30)))?;
        stream = Some(s);
    }
    let mut s = stream.unwrap();
    s.write_all(data)?;
    let mut header = [0; 8];
    s.read_exact(&mut header)?;
    if header[..4] != MAGIC.to_le_bytes() || header[4..] != (n as u32).to_le_bytes() {
        return Err(io::Error::other("bad muse reply header"));
    }
    let mut bytes = vec![0; 4 * n];
    s.read_exact(&mut bytes)?;
    let rank = permutation(&bytes, n)?;
    POOL.lock().unwrap().push(s);
    Ok(rank)
}

fn permutation(bytes: &[u8], n: usize) -> io::Result<Vec<usize>> {
    if bytes.len() != 4 * n {
        return Err(io::Error::other("short muse ranking"));
    }
    let mut seen = vec![false; n];
    bytes
        .chunks_exact(4)
        .map(|b| {
            let k = u32::from_le_bytes(b.try_into().unwrap()) as usize;
            if k >= n || std::mem::replace(&mut seen[k], true) {
                return Err(io::Error::other("out of range or repeated muse index"));
            }
            Ok(k)
        })
        .collect()
}

fn ask(v: &PublicState, loser: u8, menu: &[Entry]) -> Checked<Vec<usize>> {
    let rows = muse_input::encode(v, menu)?;
    let n0 = v.mechs.iter().filter(|m| m.team == 0).count();
    let header = [
        MAGIC,
        v.board.width as u32,
        v.board.height as u32,
        v.mechs.len() as u32,
        n0 as u32,
        v.team().into(),
        loser.into(),
        menu.len() as u32,
        rows.len() as u32,
    ];
    let mut wire = Vec::with_capacity(36 + 4 * rows.len() + 19 * v.board.hexes.len());
    wire.extend(header.into_iter().flat_map(u32::to_le_bytes));
    wire.extend(rows.into_iter().flat_map(f32::to_le_bytes));
    wire.extend(muse_input::hexes(&v.board));
    exchange(&wire, menu.len()).map_err(|e| {
        eprintln!("muse service failed: {e}");
        "muse service failed (BOT_MUSE), no move made"
    })
}

fn same(a: &Entry, b: &Entry) -> bool {
    a.0 == b.0 && a.1.same_end(&b.1)
}

pub(super) struct Notes {
    bit: u32,
    legal: usize,
    us: u128,
    // The original top K (including overlaps) and the actual additions are
    // separate populations. Otherwise the novelty rate is always 100%.
    top: Vec<Entry>,
    added: Vec<Entry>,
    cut: Option<Vec<usize>>,
}
impl Notes {
    pub(super) fn cut(&mut self, alive: &[usize]) {
        if audit::on() {
            self.cut = Some(alive.to_vec());
        }
    }
    pub(super) fn json(&self, list: &[Entry], pick: usize) -> String {
        let describe = |rows: &[Entry]| {
            rows.iter()
                .map(|m| {
                    let index = list.iter().position(|x| same(m, x));
                    let kept =
                        index.is_some_and(|i| self.cut.as_ref().is_none_or(|a| a.contains(&i)));
                    let new = self.added.iter().any(|x| same(m, x));
                    let won = index == Some(pick);
                    format!(
                        r#"{{"u":{},"i":{},"new":{new},"kept":{kept},"won":{won}}}"#,
                        m.0,
                        index.map_or(-1, |i| i as i32)
                    )
                })
                .collect::<Vec<_>>()
                .join(",")
        };
        let name = if self.bit == audit::MUSE {
            "muse"
        } else {
            "reserve"
        };
        format!(
            r#","proposals":{{"name":"{name}","legal":{},"us":{},"cut":{},"top":[{}],"added":[{}]}}"#,
            self.legal,
            self.us,
            self.cut.is_some(),
            describe(&self.top),
            describe(&self.added)
        )
    }
}

fn accept(rows: &mut Vec<Entry>, m: Entry, cap: usize) -> bool {
    if rows.iter().filter(|x| x.0 == m.0).count() >= cap || rows.iter().any(|x| same(x, &m)) {
        return false;
    }
    rows.push(m);
    true
}

pub(super) fn add(
    v: &PublicState,
    loser: u8,
    w: &SearchConfig,
    joint: bool,
    list: &mut Vec<Entry>,
) -> Checked<Notes> {
    let start = Instant::now();
    let p = search_plan::plan();
    let k = p.muse.max(p.reserve) as usize;
    let units = if joint { v.own() } else { vec![v.actor()] };
    let cap = if p.quick > 0 {
        let n = breadth(v, true).map_or(units.len(), |b| b.units.min(units.len()));
        (p.quick as usize).div_ceil(n).max(2).max(p.each as usize)
    } else if joint {
        breadth(v, false).map_or(w.k.div_ceil(units.len()).max(3).max(p.each as usize), |b| {
            b.moves
        })
    } else {
        w.k.max(p.each as usize)
    };
    let mut menu = vec![];
    for i in units {
        let mut state = v.clone();
        if joint {
            state.set_actor(i);
        }
        menu.extend(state.legal().into_iter().map(|m| (i, m)));
    }
    if menu.is_empty() {
        return Err("empty proposer menu");
    }
    let (bit, rank) = if p.muse > 0 {
        (audit::MUSE, ask(v, loser, &menu)?)
    } else {
        let scores: Vec<_> = menu
            .iter()
            .map(|(i, m)| bot_sim::bot::score_move_candidate(&v.board, &v.mechs, *i, m))
            .collect();
        let mut ids: Vec<_> = (0..menu.len()).collect();
        ids.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
        (audit::RESERVE, ids)
    };
    let mut notes = Notes {
        bit,
        legal: menu.len(),
        us: 0,
        top: vec![],
        added: vec![],
        cut: None,
    };
    for id in rank {
        let m = menu[id];
        let top = notes.top.len() < k && accept(&mut notes.top, m, cap);
        let extra = !list.iter().any(|x| same(x, &m)) && accept(&mut notes.added, m, cap);
        if top || extra {
            audit::offer(m.0, &m.1, bit, 0);
        }
        if extra {
            list.push(m);
            if notes.added.len() == k {
                break;
            }
        }
    }
    notes.us = start.elapsed().as_micros();
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_rank_only() {
        assert_eq!(permutation(&[1, 0, 0, 0, 0, 0, 0, 0], 2).unwrap(), [1, 0]);
        assert!(permutation(&[0; 8], 2).is_err());
        assert!(permutation(&[1, 0, 0, 0], 1).is_err());
        assert!(permutation(&[0; 3], 1).is_err());
    }

    #[test]
    fn off_and_isolated() {
        assert_eq!(search_plan::parse("muse=0;reserve=0"), search_plan::SHIPPED);
        assert_eq!(queen_plan::parse("moves=1;muse=2").search.muse, 2);
        assert_eq!(search_plan::parse("reserve=3").reserve, 3);
        assert!(std::panic::catch_unwind(|| search_plan::parse("reserve=2;muse=2")).is_err());
    }
}
