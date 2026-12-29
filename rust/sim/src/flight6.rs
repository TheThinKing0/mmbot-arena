//! Arrow IV due this round (Core pp.182,190). The opaque enemy announcement
//! never contains coordinates. An authority can restore the unredacted rows.
//! IDs and mount slots survive roster reordering and a launcher lost in flight.
use super::{Announcement, Flight, Launch, State};
use crate::{hex::{Board, Coord}, mech::{CritSlot, Mech, Munition}};
use std::collections::HashSet;

fn slot(m: &Mech, w: usize) -> Option<(usize, usize)> {
    m.crits.iter().enumerate().find_map(|(l, row)| row.iter()
        .position(|&s| s == CritSlot::Weapon(w as u8)).map(|k| (l,k)))
}

#[derive(Clone, Copy)]
pub enum Audience { Authority, Side(u8) }

impl Audience {
    fn private(self, side: u8) -> bool {
        match self { Self::Authority => true, Self::Side(s) => s == side }
    }
}

pub fn rows(state: &State, due: u32, ids: &[i32], ms: &[Mech], audience: Audience)
    -> Result<Vec<String>, &'static str> {
    state.next.iter().map(|f| {
        let a = ms.get(f.shooter).ok_or("missing shooter")?;
        let id = ids.get(f.shooter).ok_or("missing shooter id")?;
        let (l,k) = slot(a, f.mount).ok_or("missing launch mount")?;
        let kind = match f.kind {
            Munition::Standard => "standard",
            Munition::Homing => "homing",
            _ => return Err("unsupported flight payload"),
        };
        let mut row = format!("IV6\t{due}\t{id}\t{l}:{k}\t{kind}");
        if audience.private(f.team) {
            let p = f.launch;
            row += &format!("\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}", f.aim.x, f.aim.y, p.origin.x, p.origin.y,
                            p.facing, p.twist, p.loc, u8::from(p.rear), f.tn);
        }
        Ok(row)
    }).collect()
}

fn number<T: std::str::FromStr>(s: &str) -> Result<T, &'static str> {
    s.parse().map_err(|_| "invalid flight number")
}

/// Parse only IV6 records. A mismatched audience, unknown mount, repeated
/// launch or stale round rejects the entire frame before it affects play.
pub fn read(rows: &[Vec<String>], due: u32, ids: &[i32], ms: &[Mech], board: &Board, audience: Audience)
    -> Result<Vec<Announcement>, &'static str> {
    let mut used = HashSet::new();
    let mut result = vec![];
    for r in rows.iter().filter(|r| r.first().is_some_and(|x| x == "IV6" || x=="IVNOW")) {
        if r.len() < 5 || due == 0 || number::<u32>(&r[1])? != due { return Err("stale flight"); }
        let current=r[0]=="IVNOW";
        let id = number::<i32>(&r[2])?;
        // A queued handler can outlive its actor. Only the explicit departed
        // form may lack a roster entry. Its slot cannot alias a live mount.
        let (shooter, mount, team, position) = if let Some(key) = r[3].strip_prefix("gone1:") {
            if current || id < 0 || ids.contains(&id) { return Err("invalid departed launcher"); }
            let Audience::Side(observer) = audience else { return Err("use a saved authority launch"); };
            let (relative, eq) = key.split_once(':').ok_or("missing departed slot")?;
            let side = match relative { "own" => observer, "enemy" => 1-observer, _ => return Err("departed side") };
            (ms.len()+id as usize, usize::from(number::<u16>(eq)?), side, None)
        } else {
            let shooter = ids.iter().position(|&i| i == id).ok_or("unknown flight actor")?;
            let a = ms.get(shooter).ok_or("missing flight actor")?;
            let (l,k) = r[3].split_once(':').ok_or("missing flight slot")?;
            let Some(CritSlot::Weapon(w)) = a.crits.get(number::<usize>(l)?)
                .and_then(|row| row.get(number::<usize>(k).ok()?)).copied() else { return Err("invalid flight slot"); };
            if w >= a.num_weapons || !super::launcher(a.weapons[usize::from(w)].wtype) {
                return Err("unknown launcher");
            }
            (shooter,usize::from(w),a.team,Some(a.pos))
        };
        if !used.insert((current,shooter,mount)) { return Err("repeated launcher"); }
        let kind = match r[4].as_str() {
            "standard" => Munition::Standard,
            "homing" => Munition::Homing,
            _ => return Err("unknown flight load"),
        };
        if !audience.private(team) {
            if current {
                let aim=match r.len() {
                    5=>None,
                    7=>{
                        let pos=Coord::new(number(&r[5])?,number(&r[6])?);
                        if !board.in_bounds(pos) || !(7..18).contains(&position.ok_or("missing current actor")?.distance(pos)) {return Err("invalid public aim");}
                        Some(pos)
                    }
                    _=>return Err("private enemy launch"),
                };
                result.push(Announcement::Public{shooter,mount,kind,aim});
                continue;
            }
            if r.len() != 5 { return Err("private enemy flight"); }
            result.push(Announcement::Incoming { shooter, mount, kind });
            continue;
        }
        if r.len() != 14 { return Err("incomplete private flight"); }
        let aim = Coord::new(number(&r[5])?,number(&r[6])?);
        let origin = Coord::new(number(&r[7])?,number(&r[8])?);
        let launch = Launch { origin, facing:number(&r[9])?, twist:number(&r[10])?, loc:number(&r[11])?,
            rear: match r[12].as_str() { "0"=>false, "1"=>true, _=>return Err("invalid launch arc") } };
        let f = Flight { shooter, team, mount, aim, kind, launch, tn:number(&r[13])? };
        if !board.in_bounds(aim) || !board.in_bounds(origin) || launch.facing >= 6 || launch.loc >= 8
            || !(-2..=3).contains(&launch.twist) || !current && !f.distant() || current && (Some(origin)!=position || origin.distance(aim)<7) || !launch.covers(aim)
            || !(-128..=512).contains(&f.tn) || kind == Munition::Homing && f.tn != 4 {
            return Err("invalid launch state");
        }
        result.push(if current {Announcement::Launching(f)} else {Announcement::Own(f)});
    }
    Ok(result)
}

/// An authority save retains the immutable launch solution, actor ID and
/// original slot. A client row can corroborate a save, never replace it.
#[derive(Clone, Debug)]
pub struct Saved {
    due:u32,
    records:Vec<(i32,Flight,String)>,
}

pub fn save(state:&State,due:u32,ids:&[i32],ms:&[Mech]) -> Result<Saved,&'static str> {
    let full=rows(state,due,ids,ms,Audience::Authority)?;
    let records=state.next.iter().copied().zip(full).map(|(f,row)|(ids[f.shooter],f,row)).collect();
    Ok(Saved{due,records})
}

impl Saved {
    pub fn resume(&self,due:u32,ids:&[i32],ms:&[Mech],evidence:&[Vec<String>]) -> Result<State,&'static str> {
        if self.due!=due || ids.len()!=ms.len() || self.records.len()!=evidence.len() ||
            ids.iter().enumerate().any(|(k,id)|ids[..k].contains(id)) {return Err("stale launch save");}
        let mut state=State::default();
        for ((id,original,row),provided) in self.records.iter().zip(evidence) {
            if provided.join("\t")!=*row {return Err("flight differs from immutable launch");}
            let mut f=*original;
            // A departed firer cannot take damage or earn live roster credit.
            f.shooter=ids.iter().position(|k|k==id).unwrap_or(usize::MAX);
            if ms.get(f.shooter).is_some_and(|m|m.team!=f.team) {return Err("changed launch team");}
            state.next.push(f);
        }
        Ok(state)
    }
}
