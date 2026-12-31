//! The ground roster uses server IDs and equipment numbers, never Mek critical slots.
//! Keys 1..=256 are the existing Mek id plus one. Higher keys address this snapshot's
//! other sheets only. The original ID remains the join key for movement and damage.
use super::*;
use crate::unit::{EntityId, EquipmentId, MixedState, Pose};

#[derive(Clone, Copy, Debug)]
struct Mount {
    id: EquipmentId,
    flags: u8,
}

#[derive(Clone, Copy, Debug, Default)]
struct Designation {
    key: u16,
    team: u8,
    net: u16,
    parent: u16,
    port: u8,
    kinds: [u8; 4],
    alive: bool,
}

impl Designation {
    fn mek(m: &Mech) -> Self {
        let x = m.x6();
        let [a, b, c] = x.c3_local;
        Self {
            key: 1 + u16::from(m.id),
            team: m.team,
            net: x.c3_net,
            parent: x.c3_parent,
            port: x.c3_port,
            kinds: [x.c3_kind, a, b, c],
            alive: m.alive,
        }
    }
}

#[derive(Clone, Debug)]
struct Ground {
    id: EntityId,
    link: Designation,
    pose: Pose,
    unavailable: bool,
    mounts: [Mount; 4],
}

#[derive(Clone, Debug)]
struct Field {
    id: EntityId,
    team: u8,
    at: crate::hex::Coord,
    radius: i32,
    angel: bool,
    wet: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Network {
    other: Vec<Ground>,
    fields: Vec<Field>,
    // Movement and firing states may XOR every Mek team with the observer.
    original: Vec<(u8, u8)>,
}

fn num<T: std::str::FromStr>(s: &str) -> Result<T, &'static str> {
    s.parse().map_err(|_| "C3 number")
}
fn bit(s: &str) -> Result<bool, &'static str> {
    match s {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err("C3 bit"),
    }
}

impl Network {
    pub fn read(board: &Board, ids: &[i32], units: &[Mech], rows: &[Vec<String>]) -> Result<Self, &'static str> {
        let mut net = Self::default();
        let mut parents = Vec::new();
        for r in rows.iter().filter(|r| matches!(r[0].as_str(), "C3V1" | "C3E1")) {
            if !board.switches.on(crate::equipment_switches::C3)
                || !board.switches.on(crate::equipment_switches::TAG_STEP)
            {
                return Err("mixed C3 disabled");
            }
            let [tag, id, team, tail @ ..] = r.as_slice() else {
                return Err("short mixed C3");
            };
            let id = EntityId(num(id)?);
            let team = u8::from(bit(team)?);
            if id.0 < 0 || ids.contains(&id.0) {
                return Err("mixed C3 id");
            }
            let coord = |x: &str, y: &str| {
                let p = crate::hex::Coord::new(num(x)?, num(y)?);
                board.in_bounds(p).then_some(p).ok_or("C3 hex")
            };
            if tag == "C3E1" {
                let [x, y, radius, angel, wet] = tail else {
                    return Err("C3 field");
                };
                let radius = num::<u8>(radius)?;
                if net.fields.iter().any(|f| f.id == id) {
                    return Err("duplicate C3 field");
                }
                net.fields.push(Field {
                    id,
                    team,
                    at: coord(x, y)?,
                    radius: radius.into(),
                    angel: bit(angel)?,
                    wet: bit(wet)?,
                });
                continue;
            }
            let [group, parent, port, x, y, level, height, shutdown, cut, chips @ ..] = tail else {
                return Err("C3 sheet");
            };
            if !(1..=4).contains(&chips.len()) || net.other.iter().any(|u| u.id == id) {
                return Err("duplicate or empty C3 sheet");
            }
            let mut link = Designation {
                key: u16::try_from(257 + net.other.len()).map_err(|_| "C3 roster")?,
                team,
                net: num(group)?,
                port: num(port)?,
                alive: true,
                ..Default::default()
            };
            if link.net == 0 {
                return Err("unlinked ground C3");
            }
            let mut mounts = [Mount {
                id: EquipmentId(0),
                flags: 0,
            }; 4];
            for (k, chip) in chips.iter().enumerate() {
                let mut fields = chip.split(':');
                let mount = EquipmentId(num(fields.next().ok_or("C3 equipment")?)?);
                let kind = num(fields.next().ok_or("C3 type")?)?;
                let flags = num(fields.next().ok_or("C3 state")?)?;
                if fields.next().is_some()
                    || !(SLAVE..=BOOSTED_MASTER).contains(&kind)
                    || k > 0 && (!master(kind) || !master(link.kinds[0]))
                    || flags > 15
                    || mounts[..k].iter().any(|m| m.id == mount)
                {
                    return Err("C3 mount");
                }
                link.kinds[k] = kind;
                mounts[k] = Mount { id: mount, flags };
            }
            let pose = Pose {
                hex: Some(coord(x, y)?),
                elevation: num(level)?,
                height: num(height)?,
                ..Default::default()
            };
            let unavailable = bit(shutdown)? | bit(cut)?;
            parents.push(num::<i32>(parent)?);
            net.other.push(Ground {
                id,
                link,
                pose,
                unavailable,
                mounts,
            });
        }
        if !net.fields.is_empty() && net.other.is_empty() {
            return Err("orphan C3 field");
        }
        for (i, id) in parents.into_iter().enumerate() {
            if id != -1 {
                net.other[i].link.parent = net.resolve(ids, units, id, net.other[i].link.team)?;
            }
        }
        if !net.other.is_empty() {
            net.original = units.iter().map(|m| (m.id, m.team)).collect();
        }
        Ok(net)
    }

    pub fn resolve(&self, ids: &[i32], units: &[Mech], id: i32, team: u8) -> Result<u16, &'static str> {
        if let Some(i) = ids.iter().position(|&n| n == id) {
            if units[i].team != team {
                return Err("enemy C3 master");
            }
            return Ok(u16::from(units[i].id) + 1);
        }
        self.other
            .iter()
            .find(|u| u.id.0 == id && u.link.team == team)
            .map(|u| u.link.key)
            .ok_or("missing mixed C3 master")
    }

    pub fn bind(self, board: &mut Board, units: &[Mech]) -> Result<(), &'static str> {
        validate_links(units, &self, true)?;
        if !self.other.is_empty() {
            board.c3 = Some(std::sync::Arc::new(self));
        }
        Ok(())
    }
}

pub(super) fn validate_links(meks: &[Mech], network: &Network, snapshot: bool) -> Result<(), &'static str> {
    let units: Vec<_> = meks
        .iter()
        .map(Designation::mek)
        .chain(network.other.iter().map(|g| g.link))
        .collect();
    let controls = |m: &Designation, child: &Designation| child.parent == m.key;
    for m in units.iter().filter(|m| m.net != 0) {
        if m.port > 3 || m.parent == 0 && m.port != 0 || m.kinds[0] == IMPROVED && m.parent != 0 {
            return Err("invalid C3 designation");
        }
        let group = || units.iter().filter(|u| m.team == u.team && m.net == u.net);
        let improved = m.kinds[0] == IMPROVED;
        if group().any(|u| (u.kinds[0] == IMPROVED) != improved)
            || !((if snapshot { 1 } else { 2 })..=if improved { 6 } else { 12 }).contains(&group().count())
        {
            return Err("C3 network type or size");
        }
        if improved {
            continue;
        }
        let roots = group().filter(|u| u.parent == 0).count();
        if roots > 1 || !snapshot && roots != 1 || m.parent == 0 && !master(m.kinds[0]) {
            return Err("C3 root");
        }
        if m.parent != 0 && m.kinds[1] != 0 {
            return Err("only a company controller can consolidate lances");
        }
        let mut node = m;
        for _ in 0..2 {
            if node.parent == 0 {
                break;
            }
            if let Some(p) = group().find(|p| controls(p, node)) {
                node = p;
            } else if snapshot
                && units
                    .iter()
                    .any(|p| !p.alive && p.team == node.team && p.key == node.parent)
            {
                let siblings = || group().filter(|u| u.parent == node.parent && u.port == node.port);
                if siblings().count() > 3 || siblings().any(|s| master(s.kinds[0]) != master(node.kinds[0])) {
                    return Err("invalid children of lost C3 controller");
                }
                break;
            } else {
                return Err("missing C3 master");
            }
        }
        if node.parent != 0 && group().any(|p| controls(p, node)) {
            return Err("C3 cycle or depth");
        }
        let children = || group().filter(|u| controls(m, u));
        let mut lances = 0;
        for port in 0..=3 {
            let on_port = || children().filter(|u| u.port == port);
            let count = on_port().count();
            if count == 0 {
                continue;
            }
            let masters = on_port().filter(|u| master(u.kinds[0])).count();
            if !master(m.kinds[0])
                || count > 3
                || (masters != 0 && masters != count)
                || (port != 0 && m.kinds[port as usize] == 0)
            {
                return Err("C3 master capacity or mixed children");
            }
            lances += if port == 0 && masters != 0 { count } else { 1 };
        }
        if lances > 3 {
            return Err("C3 company capacity");
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Body<'a> {
    Mek(&'a Mech),
    Ground(&'a Ground),
}

#[derive(Clone, Copy)]
struct Node<'a> {
    link: Designation,
    pose: Pose,
    body: Body<'a>,
}

pub fn mek_pose(b: &Board, m: &Mech) -> Pose {
    let (at, stand) = crate::bld6::place(m);
    let elevation = if b.in_bounds(at) {
        i16::from(crate::bld6::floor_at(b, at, stand)) - i16::from(b.get(at).elevation)
    } else {
        0
    };
    Pose {
        hex: Some(at),
        elevation,
        height: u8::from(!m.prone) + u8::from(m.is_superheavy()),
        facing: m.facing,
    }
}

struct View<'a> {
    b: &'a Board,
    meks: &'a [Mech],
    sheets: Option<&'a MixedState>,
    net: Option<&'a Network>,
    flip: u8,
    target: Option<&'a Mech>,
}

impl<'a> View<'a> {
    fn new(b: &'a Board, meks: &'a [Mech], sheets: Option<&'a MixedState>, target: Option<&'a Mech>) -> Self {
        let net = b.c3.as_deref();
        let flip = net
            .and_then(|n| {
                meks.first()
                    .and_then(|m| n.original.iter().find(|p| p.0 == m.id).map(|p| p.1 ^ m.team))
            })
            .unwrap_or(0);
        let sheets = sheets.or_else(|| b.encounter.as_ref().map(|e| &e.sheets));
        Self {
            b,
            meks,
            sheets,
            net,
            flip,
            target,
        }
    }

    fn mek(&self, m: &'a Mech) -> Node<'a> {
        Node {
            link: Designation::mek(m),
            pose: mek_pose(self.b, m),
            body: Body::Mek(m),
        }
    }

    fn sheet(&self, id: EntityId) -> Option<&'a crate::unit::OtherUnit> {
        self.sheets?.others.iter().find(|u| u.id == id)
    }

    fn ground(&self, g: &'a Ground) -> Node<'a> {
        let mut link = g.link;
        link.team ^= self.flip;
        let mut pose = g.pose;
        if let Some(u) = self.sheet(g.id) {
            link.alive = u.alive && !u.doomed;
            pose = u.pose;
        }
        Node {
            link,
            pose,
            body: Body::Ground(g),
        }
    }

    fn nodes(&self) -> impl Iterator<Item = Node<'a>> + '_ {
        self.meks
            .iter()
            .filter(|m| linked(m))
            .map(|m| self.mek(m))
            .chain(self.net.into_iter().flat_map(|n| &n.other).map(|g| self.ground(g)))
    }

    fn destroyed(&self, n: Node, port: u8) -> bool {
        if !n.link.alive {
            return true;
        }
        match n.body {
            Body::Ground(g) => {
                let chip = g.mounts[port as usize];
                chip.flags & 4 != 0
                    || self
                        .sheet(g.id)
                        .is_some_and(|u| u.mounts.iter().any(|m| m.id == chip.id && m.state.destroyed))
            }
            Body::Mek(m) => {
                let at = usize::from(place(m, port));
                let (loc, slot) = (at / 12, at % 12);
                let chip = Computer {
                    kind: n.link.kinds[port as usize],
                    loc,
                    slot,
                    off: false,
                    rear: false,
                };
                m.internal.get(loc) == Some(&0)
                    || m.crit_hit
                        .get(loc)
                        .and_then(|hits| hits.get(slot..slot + chip.size(m.is_superheavy())))
                        .is_some_and(|hits| hits.contains(&true))
            }
        }
    }

    fn wet(&self, n: Node, port: u8) -> Option<bool> {
        if !n.link.alive || !self.b.in_bounds(n.pose.hex?) {
            return None;
        }
        match n.body {
            Body::Mek(m) => Some(submerged(self.b, m, computer(m, port)?)),
            Body::Ground(g) => {
                let chip = *g.mounts.get(usize::from(port))?;
                if g.unavailable
                    || chip.flags & 7 != 0
                    || n.link.kinds[port as usize] == 0
                    || self.sheet(g.id).is_some_and(|u| {
                        u.mounts
                            .iter()
                            .any(|m| m.id == chip.id && (m.state.destroyed || m.state.disabled))
                    })
                {
                    return None;
                }
                Some(chip.flags & 8 != 0)
            }
        }
    }

    fn jammed(&self, n: Node, kind: u8) -> bool {
        let boosted = matches!(kind, BOOSTED_MASTER | BOOSTED_SLAVE);
        let at = n.pose.hex.unwrap();
        if let Body::Mek(m) = n.body {
            if !boosted && crate::narc6::carries(m, crate::narc6::ECM) {
                return true;
            }
        }
        if self.meks.iter().any(|e| {
            let e = self.target.filter(|t| t.id == e.id && t.team == e.team).unwrap_or(e);
            (!boosted || e.x6().ecm_kind == ECM_ANGEL)
                && match n.body {
                    Body::Mek(_) => ecm6::reaches(self.b, e, n.link.team, at),
                    Body::Ground(_) => ecm6::reaches_at(self.b, e, n.link.team, at, || {
                        (-i32::from(n.pose.elevation)).clamp(0, 255) as u8
                    }),
                }
        }) {
            return true;
        }
        self.net.is_some_and(|net| {
            net.fields.iter().any(|f| {
                if f.team ^ self.flip == n.link.team || boosted && !f.angel {
                    return false;
                }
                let source = self.sheet(f.id);
                if source.is_some_and(|u| !u.alive || u.doomed) {
                    return false;
                }
                let pos = self
                    .target
                    .filter(|t| i32::from(t.id) == f.id.0)
                    .map(|t| t.pos)
                    .or_else(|| source.and_then(|u| u.pose.hex))
                    .unwrap_or(f.at);
                pos.distance(at) <= f.radius
                    && if f.wet {
                        n.pose.elevation < 0
                    } else {
                        n.pose.elevation + i16::from(n.pose.height) >= 0
                    }
            })
        })
    }

    // Only an endpoint and its immediate controller degrade the attack. A
    // destroyed company computer splits lances. A shutdown cuts them temporarily.
    fn endpoint(&self, shooter: Node<'a>, mut n: Node<'a>) -> Option<(bool, bool, u16)> {
        let wet = self.wet(n, 0)?;
        let mut degraded = self.jammed(n, n.link.kinds[0]);
        if n.link.kinds[0] == IMPROVED {
            return Some((wet, degraded, 0));
        }
        for depth in 0..=2 {
            let local = master(n.link.kinds[0]).then_some((wet, degraded, n.link.key));
            if n.link.parent == 0 {
                return local;
            }
            let parent =
                |p: &Node| p.link.key == n.link.parent && p.link.net == n.link.net && p.link.team == n.link.team;
            let p = if parent(&shooter) {
                shooter
            } else if let Some(p) = self.nodes().find(parent) {
                p
            } else {
                return local;
            };
            let port = n.link.port;
            let kind = *p.link.kinds.get(usize::from(port))?;
            if !master(kind) {
                return None;
            }
            if self.destroyed(p, port) {
                return local;
            }
            if self.wet(p, port)? != wet || port != 0 && self.wet(p, 0)? != wet {
                return None;
            }
            if depth == 0 {
                degraded |= self.jammed(p, kind);
            }
            n = p;
        }
        None
    }

    fn distances(&self, a: Node<'a>, target: Pose, skip: Option<u8>) -> u32 {
        let Some(at) = target.hex.filter(|&p| self.b.in_bounds(p)) else {
            return 0;
        };
        let Some((wet, jammed, root)) = self.endpoint(a, a) else {
            return 0;
        };
        let d = a.pose.hex.unwrap().distance(at);
        let mut best = [d; 2];
        for eye in self.nodes() {
            if eye.link.key == a.link.key
                || eye.link.team != a.link.team
                || eye.link.net != a.link.net
                || skip.is_some_and(|id| eye.link.key == 1 + u16::from(id))
                || (eye.link.kinds[0] == IMPROVED) != (a.link.kinds[0] == IMPROVED)
            {
                continue;
            }
            let Some(pos) = eye.pose.hex else { continue };
            let range = pos.distance(at);
            if range >= d {
                continue;
            }
            let Some((under, degraded, group)) = self.endpoint(a, eye) else {
                continue;
            };
            let k = usize::from(jammed || degraded);
            if group != root || under != wet || range >= best[k] {
                continue;
            }
            let sight = match (eye.body, self.target) {
                (Body::Mek(m), Some(t)) => crate::los::combat_los(self.b, m, t),
                (Body::Mek(m), None) => {
                    crate::los::target_los_from(self.b, crate::bld6::place(m), m.prone, m.is_superheavy(), target)
                }
                (Body::Ground(_), _) => crate::los::flight_los(self.b, eye.pose, target),
            };
            if sight.has_los {
                best[k] = range;
            }
        }
        let encode = |r: i32| if r < d { r.clamp(1, 255) as u32 } else { 0 };
        encode(best[0]) << 8 | encode(best[1]) << 16
    }
}

pub(super) fn distances(b: &Board, units: &[Mech], a: &Mech, t: &Mech, skip: Option<u8>) -> u32 {
    let view = View::new(b, units, None, Some(t));
    view.distances(view.mek(a), mek_pose(b, t), skip)
}

/// The ground planners may move a vehicle or Mek to a candidate hex. The
/// declaration itself always uses the host's legal TN for that exact order.
pub fn pair(
    b: &Board,
    units: &[Mech],
    sheets: Option<&MixedState>,
    id: EntityId,
    from: Pose,
    to: Pose,
) -> EcmFlags {
    if b.c3.is_none() || !b.switches.on(crate::equipment_switches::C3) {
        return EcmFlags::NONE;
    }
    let view = View::new(b, units, sheets, None);
    let Some(mut a) = view.nodes().find(|n| match n.body {
        Body::Mek(m) => i32::from(m.id) == id.0,
        Body::Ground(g) => g.id == id,
    }) else {
        return EcmFlags::NONE;
    };
    a.pose = from;
    EcmFlags(view.distances(a, to, None))
}
