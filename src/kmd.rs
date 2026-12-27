//! KMD, the game's models: objects of vertices and textured triangles and quads (drawn by 0x80050064 and 0x8004EA38);
//! and the atlas a model's texture pages become.

use crate::ps1::{Image, Vram, at_, cut, i16_, tail, u8_, u16_};
use crate::{math::V3, ps1::u32_};
use anyhow::{Result, bail};
use std::collections::BTreeMap;

pub struct Object {
    pub verts: Vec<V3>,
    pub faces: Vec<Face>,
}

/// Three or four corners, a quad's in the GPU's order (a strip).
pub struct Face {
    pub idx: Vec<usize>,
    pub uv: Vec<[u8; 2]>,
    pub clut: u16,
    pub tpage: u16,
}

/// The objects of an unpacked KMD: u32 0x41, u32 0, u32 n; n x s32 [7], the offsets relative to byte 12.
pub fn parse(file: &[u8]) -> Result<Vec<Object>> {
    let d = tail(file, 12)?;
    let object = |i: usize| -> Result<Object> {
        let mut h = [0usize; 6];
        for (k, v) in h.iter_mut().enumerate() {
            *v = at_(d, i * 28 + k * 4)?;
        }
        // A cord's link is a plain TMD object; the body's parts have a count before their vertices.
        let link = h[3] == 0;
        let first = h[0] + if link { 0 } else { 4 };
        let vertex = |v: usize| -> Result<V3> {
            let [x, y, z] = [0, 2, 4].map(|o| i16_(d, first + v * 8 + o));
            Ok([x? as f32, y? as f32, z? as f32])
        };
        let verts = (0..h[1]).map(vertex).collect::<Result<Vec<_>>>()?;
        let faces = if link { link_faces(d, h[4], h[5])? } else { part_faces(d, h[2], h[4])? };
        if faces.iter().flat_map(|f| &f.idx).any(|&v| v >= verts.len()) {
            bail!("a face of object {i} names a vertex it does not have");
        }
        Ok(Object { verts, faces })
    };
    (0..at_(file, 8)?).map(object).collect()
}

/// `n` TMD packets of textured quads, 20 bytes each.
fn link_faces(d: &[u8], o: usize, n: usize) -> Result<Vec<Face>> {
    let face = |i: usize| -> Result<Face> {
        let p = cut(d, o + i * 20, 20)?;
        Ok(Face {
            idx: p[16..20].iter().map(|&v| v as usize).collect(),
            uv: [4, 8, 12, 14].map(|o| [p[o], p[o + 1]]).to_vec(),
            clut: u16_(p, 6)?,
            tpage: u16_(p, 10)?,
        })
    };
    (0..n).map(face).collect()
}

/// Two lists side by side, each the triangles then the quads behind their counts: at `tex` a word per corner (u, v, and
/// the CLUT in the first, the texture page in the second), at `ix` four bytes of vertex numbers per face.
fn part_faces(d: &[u8], mut tex: usize, mut ix: usize) -> Result<Vec<Face>> {
    let mut faces = Vec::new();
    // The game draws a triangle's first two corners exchanged: texture corner 0 belongs to vertex 1.
    for order in [&[1, 0, 2][..], &[0, 1, 2, 3]] {
        let count = u32_(d, tex)?;
        (tex, ix) = (tex + 4, ix + 4);
        for _ in 0..count {
            faces.push(Face {
                idx: (0..order.len()).map(|k| Ok(u8_(d, ix + k)? as usize)).collect::<Result<_>>()?,
                uv: order.iter().map(|k| Ok(u16_(d, tex + k * 4)?.to_le_bytes())).collect::<Result<_>>()?,
                clut: u16_(d, tex + 2)?,
                tpage: u16_(d, tex + 6)?,
            });
            (tex, ix) = (tex + order.len() * 4, ix + 4);
        }
    }
    Ok(faces)
}

/// A face's corners as triangles: the console's are clockwise, glTF's counter-clockwise.
pub fn corners(f: &Face) -> &'static [usize] {
    if f.idx.len() == 3 { &[0, 2, 1] } else { &[0, 2, 1, 1, 2, 3] }
}

/// The width of an atlas.
const WIDTH: usize = 512;
/// Texels repeated around each cell, so that an antialiased edge never shows its neighbour.
const PAD: usize = 2;

/// One picture of all the (texture page, CLUT) pairs some faces use, each cropped to the texels they touch.
pub struct Atlas {
    pub image: Image,
    /// Where a pair's cell is, and the (u, v) of its corner.
    cells: BTreeMap<(u16, u16), [usize; 4]>,
}

impl Atlas {
    pub fn new<'a>(vram: &Vram, faces: impl Iterator<Item = &'a Face>) -> Atlas {
        let mut boxes: BTreeMap<(u16, u16), [usize; 4]> = BTreeMap::new(); // u0 v0 u1 v1
        for f in faces {
            for [u, v] in f.uv.iter().map(|uv| uv.map(usize::from)) {
                let b = boxes.entry((f.tpage, f.clut)).or_insert([255, 255, 0, 0]);
                *b = [b[0].min(u), b[1].min(v), b[2].max(u), b[3].max(v)];
            }
        }
        let mut order: Vec<_> = boxes.into_iter().collect();
        order.sort_by_key(|(_, b)| std::cmp::Reverse(b[3] - b[1]));
        let size = |b: &[usize; 4]| (b[2] - b[0] + 1 + 2 * PAD, b[3] - b[1] + 1 + 2 * PAD);
        let (mut x, mut y, mut row, mut places) = (0, 0, 0, Vec::new());
        for (_, b) in &order {
            let (w, h) = size(b);
            if x + w > WIDTH {
                (x, y, row) = (0, y + row, 0);
            }
            places.push((x, y));
            (x, row) = (x + w, row.max(h));
        }
        let mut image = Image::new(WIDTH, (y + row).max(1));
        let mut cells = BTreeMap::new();
        for ((key, b), (x0, y0)) in order.iter().zip(places) {
            let (w, h) = size(b);
            for y in 0..h {
                for x in 0..w {
                    let u = (b[0] + x).saturating_sub(PAD).clamp(b[0], b[2]);
                    let v = (b[1] + y).saturating_sub(PAD).clamp(b[1], b[3]);
                    image.put(x0 + x, y0 + y, vram.texel(key.0, key.1, u, v));
                }
            }
            cells.insert(*key, [x0 + PAD, y0 + PAD, b[0], b[1]]);
        }
        Atlas { image, cells }
    }

    /// Where a corner of one of its faces is in the picture (a texel's centre).
    pub fn uv(&self, f: &Face, corner: usize) -> [f32; 2] {
        let [x, y, u0, v0] = self.cells[&(f.tpage, f.clut)];
        let [u, v] = f.uv[corner].map(usize::from);
        [((x + u - u0) as f32 + 0.5) / self.image.w as f32, ((y + v - v0) as f32 + 0.5) / self.image.h as f32]
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// One triangle: the vertices' count is no coordinate, and the first two texture corners are exchanged.
    #[test]
    fn a_triangle() {
        let words = |w: &[i32]| w.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let mut d = words(&[0x41, 0, 1, 28, 3, 56, -1, 76, 1, 0, 3]);
        d.extend([1i16, 2, 3, 0, 4, 5, 6, 0, 7, 8, 9, 0].iter().flat_map(|c| c.to_le_bytes()));
        d.extend(words(&[1, 0x0a0a, 0x0b0b, 0x0c0c, 0, 1, 0x020100, 0]));
        let o = &parse(&d).unwrap()[0];
        assert_eq!(o.verts, [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]]);
        assert_eq!((o.faces.len(), &o.faces[0].idx[..]), (1, &[0, 1, 2][..]));
        assert_eq!(o.faces[0].uv, [[11, 11], [10, 10], [12, 12]]);
        d[12 + 80] = 9;
        assert!(parse(&d).is_err());
    }
}
