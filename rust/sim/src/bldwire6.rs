//! The structures of a board on the wire, as `Wire6.java` of main's generator sends them. Written only for what is not at its
//! default. `read` refuses a row unless the board's switch `STRUCTURES` is on: the bot program then answers UNSUPPORTED.
//!
//! `BLD <tab> 1 <tab> x y class kind levels deck span doomed heat [exits]` for a hex (exits: of a bridge's deck, once Java sends them), and for a bridge
//! `SPAN <tab> 1 <tab> id <tab> x,y;x,y <tab> x,y`: its hexes at the start of the game, then those destroyed.
use crate::bld6::{BRIDGE, CASTLE_BRIAN};
use crate::x6::{Bld, Span};
use crate::hex::{Board, Coord};

/// As `bldload6` takes a board file.
const MOST_LEVELS: u8 = 60;

fn list(hexes: &[Coord]) -> String {
    hexes.iter().map(|c| format!("{},{}", c.x, c.y)).collect::<Vec<_>>().join(";")
}

pub fn rows(board: &Board) -> Vec<String> {
    let mut out = vec![];
    if !board.has_bld() {
        return out;
    }
    if let Some((turn, id)) = board.structures_of().and_then(|x| x.sight) {
        out.push(format!("BSIGHT\t1\t{turn}\t{id}"));
    }
    for i in 0..board.hexes.len() {
        let Bld { class, kind, levels, deck, span, doomed, heat, exits } = board.bld_at(i);
        if board.bld_at(i) != Bld::default() {
            let (x, y) = (i % board.width as usize, i / board.width as usize);
            out.push(format!("BLD\t1\t{x} {y} {class} {kind} {levels} {deck} {span} {doomed} {heat}{}", if exits == 0 { String::new() } else { format!(" {exits}") }));
        }
    }
    for (id, s) in board.spans().iter().enumerate() {
        out.push(format!("SPAN\t1\t{id}\t{}\t{}", list(&s.original), list(&s.destroyed)));
    }
    out
}

/// Puts a `BLD` or `SPAN` row on a board whose `HEX` rows are in.
pub fn read(row: &str, board: &mut Board) -> Result<(), String> {
    let bad = || format!("structure row: {row}");
    if !board.switches.on(crate::equipment_switches::STRUCTURES) {
        return Err("structures are not played".into());
    }
    let f: Vec<&str> = row.split('\t').collect();
    match f[..] {
        ["BSIGHT", "1", turn, id] => {
            if board.structures_of().is_some_and(|x| x.sight.is_some()) { return Err(bad()); }
            board.set_building_sight(turn.parse().map_err(|_| bad())?, id.parse().map_err(|_| bad())?);
        }
        ["BLD", "1", values] => {
            let mut parts = values.split(' ');
            let mut place = || -> Result<i16, String> { parts.next().and_then(|x| x.parse().ok()).ok_or_else(bad) };
            let c = Coord::new(place()?, place()?);
            let v: Vec<u8> = parts.map(|x| x.parse().map_err(|_| bad())).collect::<Result<_, _>>()?;
            let (v, exits) = match v.len() {
                8 => (&v[..7], v[7]),
                _ => (&v[..], 0),
            };
            let [class, kind, levels, deck, span, doomed, heat] = v[..] else { return Err(bad()) };
            if !board.in_bounds(c) || class > CASTLE_BRIAN || kind > BRIDGE || doomed > crate::bldhit6::PENDING || class == 0 || exits > 63
                || exits != 0 && kind != BRIDGE || levels.max(deck) > MOST_LEVELS || board.bld(c).class != 0 {
                return Err(bad());
            }
            if (kind == BRIDGE) != (levels == 0) {
                return Err(bad());
            }
            *board.bld_mut(c) = Bld { class, kind, levels, deck, span, doomed, heat, exits };
        }
        ["SPAN", "1", id, original, destroyed] => {
            if id.parse() != Ok(board.spans().len()) {
                return Err(bad());
            }
            let hexes = |text: &str| -> Result<Vec<Coord>, String> {
                text.split(';').filter(|p| !p.is_empty()).map(|p| {
                    let (x, y) = p.split_once(',').ok_or_else(bad)?;
                    let c = Coord::new(x.parse().map_err(|_| bad())?, y.parse().map_err(|_| bad())?);
                    if board.in_bounds(c) { Ok(c) } else { Err(bad()) }
                }).collect()
            };
            let span = Span { original: hexes(original)?, destroyed: hexes(destroyed)? };
            if span.original.is_empty() || span.destroyed.iter().any(|c| !span.original.contains(c)) {
                return Err(bad());
            }
            board.spans_mut().push(span);
        }
        _ => return Err(bad()),
    }
    Ok(())
}
