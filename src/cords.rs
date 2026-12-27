//! Cords: the strands (belt ends, headbands, ponytails) the game swings every frame (0x80058DE8).

use crate::exe::{DEVIL, Exe};
use crate::math::{M3, V3, Xf, add, dot, mul, rot, scale, sin_cos, sub};
use anyhow::{Result, bail};

/// Per character (0..17) two costumes' records of 0x68 bytes.
const CORD_TABLE: u32 = 0x8009_fa38;
/// Steps the first pose is held before a clip, so that its strands start settled.
const SETTLE: usize = 60;

pub struct Strand {
    joint: usize,
    /// The point a link behind the root, along the strand's rest direction; and the root (in the joint's space).
    back: V3,
    root: V3,
    pub links: usize,
    /// The length of a link.
    len: f32,
}

/// A character's strands and what they do not pass through: a plane of the body (a point, the normal, a point on the
/// side that counts) and a ball, each on a joint.
#[derive(Default)]
pub struct Cords {
    pub strands: Vec<Strand>,
    plane: Option<(usize, V3, V3, V3)>,
    ball: Option<(usize, V3, f32)>,
}

impl Cords {
    pub fn of(exe: &Exe, id: usize, joints: usize) -> Result<Cords> {
        let b = CORD_TABLE + (id % 17) as u32 * 0xd0 + (id / 17 % 2) as u32 * 0x68;
        let n = exe.u16(b)? as u32;
        if id == DEVIL || n == 0 {
            return Ok(Cords::default());
        }
        let joint = |o: u32| -> Result<usize> {
            match exe.u32(b + o)? as usize {
                j if j < joints => Ok(j),
                j => bail!("character {id}'s cords hang on joint {j}"),
            }
        };
        let (links, len) = (exe.u16(b + 0x28)? as usize, exe.i16(b + 0x2a)? as f32);
        let strand = |i: u32| -> Result<Strand> {
            let (tip, root) = (exe.v3(b + 8 + 16 * i)?, exe.v3(b + 16 + 16 * i)?);
            let dir = sub(tip, root);
            Ok(Strand { joint: joint(4)?, back: add(root, scale(dir, len / dot(dir, dir).sqrt())), root, links, len })
        };
        let mut cords = Cords { strands: (0..n).map(strand).collect::<Result<_>>()?, plane: None, ball: None };
        if exe.u16(b + 0x34)? != 0 {
            let at = exe.v3(b + 0x3c)?;
            let normal = sub(exe.v3(b + 0x44)?, at);
            let normal = scale(normal, 1.0 / dot(normal, normal).sqrt().max(1.0));
            cords.plane = Some((joint(0x38)?, at, normal, exe.v3(b + 0x4c)?));
        }
        if exe.u16(b + 0x54)? != 0 {
            cords.ball = Some((joint(0x58)?, exe.v3(b + 0x5c)?, exe.i16(b + 0x64)? as f32));
        }
        Ok(cords)
    }

    /// The links of strand `c` in each of `poses` (the joints in the world): each link's place, its x axis along it.
    pub fn swing<const J: usize>(&self, c: &Strand, poses: &[[Xf; J]]) -> Vec<Vec<Xf>> {
        let Some(start) = poses.first() else { return Vec::new() };
        let ends = |w: &[Xf; J]| (w[c.joint].apply(c.back), w[c.joint].apply(c.root));
        let (back, root) = ends(start);
        let dir = sub(root, back);
        let mut p: Vec<V3> =
            (0..c.links + 2).map(|i| add(back, scale(scale(dir, 1.0 / c.len), c.len * i as f32))).collect();
        let mut vel = vec![[0.0f32; 3]; c.links + 2];
        let mut out = Vec::with_capacity(poses.len());
        for (step, w) in std::iter::repeat_n(start, SETTLE).chain(poses).enumerate() {
            (p[0], p[1]) = ends(w);
            for k in 2..p.len() {
                self.step(&mut p, &mut vel[k], k, c.len, w);
            }
            if step >= SETTLE {
                out.push((1..=c.links).map(|k| Xf { m: along(sub(p[k + 1], p[k])), t: p[k] }).collect());
            }
        }
        out
    }

    /// Point `k`'s step: gravity and a spring towards the straight, drag, what it hits, and the link's length kept.
    fn step(&self, p: &mut [V3], v: &mut V3, k: usize, len: f32, w: &[Xf]) {
        v[1] += 1.0;
        let bend = sub(sub(scale(p[k - 1], 2.0), p[k - 2]), p[k]);
        *v = scale(add(*v, scale(bend, 12.0 / 1024.0)), 127.0 / 128.0);
        let mut hit = p[k][1] > 0.0;
        if hit {
            p[k][1] = 0.0; // the floor
        }
        if let Some((j, at, normal, side)) = self.plane {
            let (at, normal, side) = (w[j].apply(at), rot(&w[j].m, normal), w[j].apply(side));
            let depth = dot(sub(p[k], at), normal);
            let on = sub(p[k], scale(normal, depth));
            if depth < 0.0 && dot(sub(on, at), sub(side, at)) > 0.0 {
                p[k] = add(p[k], scale(sub(on, p[k]), 0.75));
                hit = true;
            }
        }
        if let Some((j, centre, radius)) = self.ball {
            let centre = w[j].apply(centre);
            let d = sub(p[k], centre);
            let l = dot(d, d).sqrt().max(1.0);
            if l < radius {
                p[k] = add(centre, scale(d, radius / l));
                hit = true;
            }
        }
        if hit {
            *v = [0.0, v[1] * 0.75, 0.0];
        }
        p[k] = add(p[k], *v);
        let d = sub(p[k - 1], p[k]);
        let l = dot(d, d).sqrt().max(1.0);
        let fix = scale(d, (l - len) / l);
        p[k] = add(p[k], fix);
        *v = add(*v, scale(fix, 0.09375));
    }
}

/// The rotation whose x axis goes along `d`: a turn about y, then one about z.
fn along(d: V3) -> M3 {
    let h = (d[0] * d[0] + d[2] * d[2]).sqrt();
    let (hx, hz) = if h < 1.0 { (1.0, 0.0) } else { (d[0] / h, d[2] / h) };
    let (s, c) = sin_cos(libm::atan2f(d[1], h));
    mul(&[[hx, 0.0, -hz], [0.0, 1.0, 0.0], [hz, 0.0, hx]], &[[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A strand held out level falls, keeps its links' lengths, and stays above the floor (y is down).
    #[test]
    fn a_strand_falls() {
        let c = Strand { joint: 0, back: [0.0, -100.0, 0.0], root: [10.0, -100.0, 0.0], links: 4, len: 10.0 };
        let still = Xf { m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], t: [0.0; 3] };
        let links = Cords::default().swing(&c, &[[still]; 100]).pop().unwrap_or_default();
        assert_eq!(links.len(), 4);
        for w in links.windows(2) {
            let d = sub(w[1].t, w[0].t);
            assert!((dot(d, d).sqrt() - 10.0).abs() < 1.0);
            assert!(w[1].t[1] > w[0].t[1] && w[1].t[1] <= 0.0);
        }
    }
}
