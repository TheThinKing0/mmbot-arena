//! Core pp.56,62,64,70,72. Unit IDs are mapped exactly once at the wire
//! boundary. Coordinates are on the board bound to the declaration history.
use crate::{fire_smoke::HexAttack, hex::{Board,Coord}, mech::Mech};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Unit(usize),
    Clear(Coord),
    Ignite(Coord),
    /// The building, wall or bridge in this hex (Core p.135).
    Structure(Coord),
    /// A legacy non-unit order. Occupies a spotter but cannot serve a shot.
    Unknown,
}

impl Target {
    pub fn valid(self, board: &Board, units: &[Mech]) -> bool {
        match self {
            Self::Unit(i) => i < units.len(),
            Self::Clear(at) | Self::Ignite(at) | Self::Structure(at) => board.in_bounds(at),
            Self::Unknown => true,
        }
    }
    pub fn hex(self) -> Option<Coord> {
        match self { Self::Clear(at) | Self::Ignite(at) | Self::Structure(at) => Some(at), _ => None }
    }
}

pub type SpotOrder = (usize, Target);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Binding {
    pub shooter: usize,
    pub mount: usize,
    pub target: Target,
    pub spotter: usize,
}

impl HexAttack {
    pub fn target(&self) -> Target {
        if self.x6().kind != crate::bldfire6::AT_GROUND { Target::Structure(self.hex) } else if self.x6().ignite { Target::Ignite(self.hex) } else { Target::Clear(self.hex) }
    }

    pub fn binding(&self) -> Option<Binding> {
        Some(Binding { shooter:self.attacker, mount:self.w_idx, target:self.target(),
            spotter:usize::from(self.x6().spotter.checked_sub(1)?) })
    }
}

/// The server accepts one spotter for a shooter's attacks on one target.
/// UI, wire, private replay and public import must reject a lossy request
/// before any shot, rather than silently choosing the first spotter.
pub fn representable(hex: &[HexAttack]) -> bool {
    hex.iter().enumerate().all(|(k,h)| {
        let Some(b) = h.binding() else {return true};
        hex[..k].iter().filter_map(HexAttack::binding).all(|x|
            x.shooter != b.shooter || x.target != b.target || x.spotter == b.spotter)
    })
}

pub fn valid_sequence(d:&crate::combat::WeaponDeclaration, mounts:u32) -> bool {
    let seq = &d.x6().sequence;
    if *seq == [0;crate::mech::MAX_WEAPONS] { return true; }
    let mut seen = 0u32;
    for (w,&rank) in seq.iter().enumerate() {
        if (rank == 0) != (mounts >> w & 1 == 0) || u32::from(rank) > mounts.count_ones() { return false; }
        if rank != 0 {
            let bit = 1u32 << (rank-1);
            if seen & bit != 0 { return false; }
            seen |= bit;
        }
    }
    true
}

#[derive(Clone, Copy)]
pub(crate) enum Step {
    Unit(usize, u32, bool),
    Hex(usize),
}

/// Core pp.72–74. Rank is independent of primary status. Group A,B,A
/// as A,A,B, keeping the within-target order even when ammunition runs out.
pub(crate) fn ordered(d:&crate::combat::WeaponDeclaration, units:&[Step], hex:&[HexAttack]) -> Vec<Step> {
    let explicit = d.x6().sequence != [0;crate::mech::MAX_WEAPONS];
    let mut flat = vec![];
    for &step in units {
        let Step::Unit(t,mut mask,secondary) = step else { unreachable!() };
        while mask != 0 {
            let w = mask.trailing_zeros() as usize;
            mask &= mask-1;
            flat.push((Target::Unit(t),w,Step::Unit(t,1 << w,secondary),secondary));
        }
    }
    for (i,h) in hex.iter().enumerate() {
        flat.push((h.target(),h.w_idx,Step::Hex(i),h.secondary));
    }
    flat.sort_by_key(|&(_,w,_,second)| if explicit { d.x6().sequence[w] } else { u8::from(second) });
    let mut out=Vec::with_capacity(flat.len());
    for (k,&(t,_,_,_)) in flat.iter().enumerate() {
        if flat[..k].iter().any(|x| x.0 == t) { continue; }
        out.extend(flat[k..].iter().filter(|x| x.0 == t).map(|x|x.2));
    }
    out
}

/// Public history is already the server's accepted list. A repeated target
/// after another group is a malformed history, even with sufficient rounds.
pub(crate) fn grouped(d:&crate::combat::WeaponDeclaration, hex:&[HexAttack]) -> bool {
    let own:Vec<_>=hex.iter().filter(|h|h.attacker==d.attacker_idx).copied().collect();
    let explicit=d.x6().sequence.iter().any(|&r|r!=0);
    let mut groups=Vec::new();
    for w in 0..crate::mech::MAX_WEAPONS {
        if d.weapon_mask>>w&1!=0 {groups.push((w,Target::Unit(d.target_idx)));}
        else if d.secondary_weapon_mask>>w&1!=0 {
            let Some(t)=d.secondary_for(w) else {return false};
            groups.push((w,Target::Unit(t)));
        }
    }
    groups.extend(own.iter().map(|h|(h.w_idx,h.target())));
    if explicit {groups.sort_by_key(|&(w,_)|d.x6().sequence[w]);}
    else {groups.retain(|(_,t)|t.hex().is_some());}
    groups.dedup_by_key(|entry|entry.1);
    groups.iter().enumerate().all(|(i,(_,t))|groups[..i].iter().all(|(_,earlier)|earlier!=t))
}

/// A clipped board edge has only one legal ray, hence no draw.
pub fn split(board:&Board, from:Coord, to:Coord)->bool {
    let (mut divided,mut edge)=(false,false);
    crate::hex::sight_line(from,to,|step| {
        if let Some(other)=step.alt {
            divided=true;
            edge |= !board.in_bounds(step.primary) || !board.in_bounds(other);
        }
        true
    });
    divided && !edge
}

impl Board {
    pub fn hex_side(&self,m:&Mech,at:Coord)->u8 {
        self.hex_lines.iter().find(|(id,p,_)| *id==m.id && *p==at).map_or(0,|e|e.2)
    }

    /// Same round/viewer/grid mix as LosEffects.anonymousSide. No preview consumes phase dice.
    pub fn choose_hex_side(&mut self,m:&Mech,at:Coord,_rng:&mut crate::rng::Rng)->u8 {
        let saved=self.hex_side(m,at);
        if saved!=0 || !self.in_bounds(at) || !self.in_bounds(m.pos) || !split(self,m.pos,at) {return saved;}
        let mut k=0u64;
        for n in [self.sight_round, u32::from(m.id), 0, at.x as u32, at.y as u32] {
            k=k.wrapping_add(u64::from(n)).wrapping_add(0x9e3779b97f4a7c15);
            k=(k^(k>>30)).wrapping_mul(0xbf58476d1ce4e5b9);
            k=(k^(k>>27)).wrapping_mul(0x94d049bb133111eb);
            k^=k>>31;
        }
        let side=1 + (k&1) as u8;
        self.hex_lines.push((m.id,at,side));
        side
    }

    pub fn keep_hex_side(&mut self,m:&Mech,at:Coord,side:u8)->Result<(),&'static str> {
        if !self.in_bounds(at) || !self.in_bounds(m.pos) || side>2
            || (side!=0) != split(self,m.pos,at) {return Err("invalid anonymous sight line");}
        let old=self.hex_side(m,at);
        if old!=0 && old!=side {return Err("changed anonymous sight line");}
        if side!=0 && old==0 {self.hex_lines.push((m.id,at,side));}
        Ok(())
    }

    pub fn prepare_hex(&mut self,ms:&[Mech],h:&mut HexAttack,rng:&mut crate::rng::Rng) -> Result<(),&'static str> {
        if h.x6().kind != crate::bldfire6::AT_GROUND { return Ok(()); } // the round itself decides (`bldfire6::left_side`)
        let a=ms.get(h.attacker).ok_or("missing hex attacker")?;
        let spotter=h.binding().map(|b|ms.get(b.spotter).ok_or("missing hex spotter")).transpose()?;
        let line=self.choose_hex_side(a,h.hex,rng);
        let spot=spotter.map_or(0,|m|self.choose_hex_side(m,h.hex,rng));
        if (h.x6().line!=0 && line!=h.x6().line) || (h.x6().spot_line!=0 && spot!=h.x6().spot_line) {
            return Err("changed anonymous sight line");
        }
        let x=h.x6_mut();
        (x.line,x.spot_line)=(line,spot);
        Ok(())
    }
}

/// Replaying a private record starts with the same phase stream. If the
/// eligibility pass already ran on this board, the cache costs no extra draw.
/// Imported public boards already have the authoritative choices installed.
pub(crate) fn firing_board<'a>(board:&'a Board, units:&[Mech], rows:&[HexAttack],
                               rng:&mut crate::rng::Rng) -> std::borrow::Cow<'a,Board> {
    let mut view:std::borrow::Cow<'a,Board>=std::borrow::Cow::Borrowed(board);
    for h in rows {
        let a=&units[h.attacker];
        if !crate::area6::armed(a) || h.x6().kind != crate::bldfire6::AT_GROUND { continue; }
        for (i,expected) in std::iter::once((h.attacker,h.x6().line))
            .chain(h.binding().map(|b|(b.spotter,h.x6().spot_line))) {
            let viewer=&units[i];
            let mut side=view.hex_side(viewer,h.hex);
            if side==0 && board.in_bounds(h.hex) && split(board,viewer.pos,h.hex) {
                if expected != 0 {
                    view.to_mut().keep_hex_side(viewer,h.hex,expected).expect("invalid committed line");
                    side=expected;
                } else { side=view.to_mut().choose_hex_side(viewer,h.hex,rng); }
            }
            assert!(expected==0 || expected==side, "changed anonymous sight line on replay");
        }
    }
    view
}

/// The log is in roll order. Compare complete records by the unique mount,
/// since the declaration may have listed A,B,A and rolled A,A,B.
pub(crate) fn check_committed() {
    let mut logged=crate::fire_smoke::last_attacks();
    let mut declared=crate::alternating_turns::hex_attacks();
    if logged != declared {
        for rows in [&mut logged,&mut declared] {
            rows.sort_by_key(|h|(h.attacker,h.w_idx));
            // What a structure's spotter adds is known only when all have declared.
            for h in rows.iter_mut().filter(|h| h.x6().spot_mod != 0) { h.x6_mut().spot_mod = 0; }
        }
        assert_eq!(logged,declared,"hex commitments changed");
    }
}
