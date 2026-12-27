//! Arenas (BG/STG*) as glTF: the 10 x 10 floor plan, repeated, inside the panorama's layers of sprites and the sky's
//! gradients; and the same two as flat pictures for export_media.
//!
//! usage: t1_convert export_stages DISC OUTDIR [stage,...] [--jobs N]

use crate::convert_all::{merge_index, module_args, parallel};
use crate::exe::STAGES;
use crate::glb::{self, Glb};
use crate::kmd::{Atlas, Face, corners};
use crate::math::{SCALE, sin_cos};
use crate::ps1::{Files, Image, Source, Vram, at_, cut, i16_, tail, tims, u8_, u16_, u32_};
use anyhow::{Context, Result, bail};
use ok_converter_common::io::{Ctx, join, print_line};
use serde_json::{Value, json};
use std::f32::consts::TAU;

const TILE: f32 = 6000.0; // a floor tile's side
const PLAN: usize = 10; // tiles of the plan's side
const REACH: i32 = 10; // tiles of the floor on each side of the middle
const TURN: usize = 6144; // the panorama's pixels in a full turn
const TALL: f32 = 1.6; // how much taller than wide a pixel of the 512 x 240 mode is
const EYE: f32 = 1000.0; // the horizon's height
const FAR: f32 = 60000.0; // the panorama's radius
const ROWS: usize = 480; // the flat panorama's height, the middle at the screen's
const HALF: i32 = ROWS as i32 / 2;

/// A sprite of the panorama: its layer, place (y from the screen's middle) and size in pixels.
struct Sprite {
    layer: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    face: Face,
}

/// A vertical gradient: its first line, height, and colours.
struct Band {
    top: i32,
    h: i32,
    from: [u8; 4],
    to: [u8; 4],
}

pub struct Stage {
    vram: Vram,
    /// The plan's tiles by rows, a tile's four corners in the GPU's order; and a tile's side in texels, less one.
    tiles: Vec<Face>,
    side: u8,
    horizon: i32,
    bands: [Band; 2],
    pub layers: usize,
    sprites: Vec<Sprite>,
}

impl Stage {
    /// The file: u32 offsets of its parts, 0 the floor's tiles, 1 its size, 2 the sprites' textures, 3 the layers' maps,
    /// 8 the layers, 9 the background's record, 10 the TIMs.
    pub fn parse(d: &[u8]) -> Result<Stage> {
        let sec = |i: usize| at_(d, i * 4);
        let mut vram = Vram::default();
        vram.load(&tims(tail(d, sec(10)?)?));

        let side = u8_(d, sec(1)? + 4)?.checked_sub(1).context("a floor tile without a size")?;
        // a tile's top two bits turn it: which corner of its texture each of its corners shows
        let turns = [[0, 1, 2, 3], [2, 0, 3, 1], [3, 2, 1, 0], [1, 3, 0, 2]];
        let plan = sec(0)?;
        let tile = |i: usize| -> Result<Face> {
            let (w, clut) = (u32_(d, plan + i * 8)?, u16_(d, plan + i * 8 + 6)?);
            let [u, v, ..] = w.to_le_bytes();
            let (u1, v1) = (u.checked_add(side), v.checked_add(side));
            let (u1, v1) = u1.zip(v1).context("a floor tile past its texture page")?;
            let at = [[u, v], [u1, v], [u, v1], [u1, v1]];
            let uv = turns[(w >> 30) as usize].iter().map(|&c: &usize| at[c]).collect();
            Ok(Face { idx: vec![0, 1, 2, 3], uv, clut, tpage: (w >> 16 & 0x1ff) as u16 })
        };
        let tiles = (0..PLAN * PLAN).map(tile).collect::<Result<_>>()?;

        let p = cut(d, sec(9)?, 40)?;
        let s = |i: usize| Ok::<i32, anyhow::Error>(i16_(p, i * 2)? as i32);
        let rgb = |o: usize| [p[o], p[o + 1], p[o + 2], 255];
        let band = |k: usize| Ok::<_, anyhow::Error>((s(k)? / 2, s(k + 1)? / 2));
        let ((t0, h0), (t1, h1)) = (band(6)?, band(12)?);
        let bands =
            [Band { top: t0, h: h0, from: rgb(16), to: rgb(20) }, Band { top: t1, h: h1, from: rgb(32), to: rgb(36) }];
        let (scroll, horizon) = (s(4)?, s(5)? / 2);
        let (first, maps, textures) = (sec(8)?, sec(3)?, sec(2)?);
        let layers = (s(0)?.max(0) as usize).min(sec(9)?.saturating_sub(first) / 48);
        let mut sprites = Vec::new();
        for layer in 0..layers {
            let l = cut(d, first + layer * 48, 48)?;
            let n = |o: usize| Ok::<i32, anyhow::Error>(i16_(l, o)? as i32);
            let (x0, y0, w, h) = (n(4)? + scroll, n(12)? + horizon, n(14)?, n(16)?);
            let (table, map) = (at_(l, 24)?, at_(l, 28)?);
            for i in 0..n(18)?.max(0) {
                // which texture the map puts in this cell; negative: none
                let cell = u8_(d, maps + map + i as usize)?;
                if cell > 0x7f {
                    continue;
                }
                let e = cut(d, textures + (table + cell as usize) * 6, 6)?;
                let (u, v) = (e[0], e[1]);
                let end = |a: u8, n: i32| (a as i32 + n - 1).clamp(0, 255) as u8;
                let (u1, v1) = (end(u, w), end(v, h));
                let face = Face {
                    idx: vec![0; 4],
                    uv: vec![[u, v], [u1, v], [u, v1], [u1, v1]],
                    clut: u16_(e, 2)?,
                    tpage: u16_(e, 4)? & 0x1ff,
                };
                sprites.push(Sprite { layer, x: i * w - x0, y: y0 - h, w, h, face });
            }
        }
        Ok(Stage { vram, tiles, side, horizon, bands, layers, sprites })
    }

    /// The colour behind the sprites on a line from the screen's middle.
    fn sky(&self, y: i32) -> [u8; 4] {
        let y = y - self.horizon;
        let band = self.bands.iter().rev().find(|b| b.h > 0 && y >= b.top);
        band.map_or(self.bands[0].from, |b| {
            let mix = |k: usize| b.from[k] as i32 + (b.to[k] as i32 - b.from[k] as i32) * (y - b.top).min(b.h) / b.h;
            [0, 1, 2, 3].map(|k| mix(k) as u8)
        })
    }

    /// The plan of the floor as one picture.
    pub fn floor(&self) -> Image {
        let side = self.side as usize;
        let mut im = Image::new((side + 1) * PLAN, (side + 1) * PLAN);
        for (i, f) in self.tiles.iter().enumerate() {
            let [a, b, c] = [0, 1, 2].map(|k| f.uv[k].map(|v| v as usize));
            for y in 0..=side {
                for x in 0..=side {
                    // from corner 0 along the edges to corners 1 and 2, each `side` texels long
                    let at = |k: usize| (a[k] * side + b[k] * x + c[k] * y - a[k] * x - a[k] * y) / side.max(1);
                    let texel = self.vram.texel(f.tpage, f.clut, at(0), at(1));
                    im.put(i % PLAN * (side + 1) + x, i / PLAN * (side + 1) + y, texel);
                }
            }
        }
        im
    }

    /// The whole turn as one picture, down to the lowest sprite (the floor hides the rest).
    pub fn panorama(&self) -> Image {
        let bottom = self.sprites.iter().map(|s| s.y + s.h + HALF).max().unwrap_or(ROWS as i32).clamp(1, ROWS as i32);
        let mut im = Image::new(TURN, bottom as usize);
        for y in 0..im.h {
            let c = self.sky(y as i32 - HALF);
            for x in 0..TURN {
                im.put(x, y, c);
            }
        }
        for s in &self.sprites {
            for (y, x) in (0..s.h).flat_map(|y| (0..s.w).map(move |x| (y, x))) {
                let [u, v] = s.face.uv[0].map(usize::from);
                let c = self.vram.texel(s.face.tpage, s.face.clut, u + x as usize, v + y as usize);
                let row = s.y + y + HALF;
                if c[3] != 0 && (0..im.h as i32).contains(&row) {
                    im.put((s.x + x).rem_euclid(TURN as i32) as usize, row as usize, c);
                }
            }
        }
        im
    }

    pub fn glb(&self) -> Result<Glb> {
        let mut g = Glb::default();
        let atlas = Atlas::new(&self.vram, self.tiles.iter());
        let floor = g.material("floor", Some(&atlas.image))?;
        let (mut pos, mut uv) = (Vec::new(), Vec::new());
        let n = PLAN as i32;
        for r in -REACH..REACH {
            for c in -REACH..REACH {
                // the plan's middle is the arena's, its rows going away from the viewer
                let (row, column) = (n - 1 - (r + n / 2).rem_euclid(n), (c + n / 2).rem_euclid(n));
                let f = &self.tiles[(row * n + column) as usize];
                for &k in corners(f) {
                    let (x, z) = (c + (k & 1) as i32, r + 1 - (k >> 1) as i32);
                    pos.push([x as f32 * TILE * SCALE, 0.0, -z as f32 * TILE * SCALE]);
                    uv.push(atlas.uv(f, k));
                }
            }
        }
        add_mesh(&mut g, "floor", &pos, &uv, &[], floor);
        self.add_sky(&mut g)?;

        let atlas = Atlas::new(&self.vram, self.sprites.iter().map(|s| &s.face));
        let material = g.material("panorama", Some(&atlas.image))?;
        for l in 0..self.layers {
            // the layers are drawn in their order: each nearer than the one before
            let r = FAR * (1.0 + 0.02 * (1.0 - l as f32 / self.layers as f32));
            let (mut pos, mut uv) = (Vec::new(), Vec::new());
            for s in self.sprites.iter().filter(|s| s.layer == l) {
                for &k in corners(&s.face) {
                    let [x, z] = around((s.x + if k & 1 == 1 { s.w } else { 0 }) as f32, r);
                    pos.push([x, height(s.y + if k & 2 == 2 { s.h } else { 0 }, r), z]);
                    uv.push(atlas.uv(&s.face, k));
                }
            }
            if !pos.is_empty() {
                add_mesh(&mut g, &format!("layer {l:02}"), &pos, &uv, &[], material);
            }
        }
        Ok(g)
    }

    /// The gradients as a drum of vertex colours behind the sprites, closed at the top.
    fn add_sky(&self, g: &mut Glb) -> Result<()> {
        const STEPS: usize = 64;
        let r = FAR * 1.03;
        let mut cuts = vec![-HALF, HALF];
        cuts.extend(self.bands.iter().flat_map(|b| [b.top, b.top + b.h]).map(|y| y + self.horizon));
        cuts.retain(|c| c.abs() <= HALF);
        cuts.sort();
        cuts.dedup();
        let colour = |y: i32| linear(self.sky(y.clamp(-HALF, HALF - 1)));
        let (mut pos, mut col) = (Vec::new(), Vec::new());
        for i in 0..STEPS {
            let [a, b] = [i, i + 1].map(|k| around((k * TURN / STEPS) as f32, r));
            for w in cuts.windows(2) {
                let (top, low) = ((height(w[0], r), colour(w[0])), (height(w[1], r), colour(w[1] - 1)));
                for (q, (y, c)) in [(a, top), (b, top), (a, low), (b, top), (b, low), (a, low)] {
                    pos.push([q[0], y, q[1]]);
                    col.push(c);
                }
            }
            let top = height(-HALF, r);
            for q in [a, [0.0, 0.0], b] {
                pos.push([q[0], top, q[1]]);
                col.push(colour(-HALF));
            }
        }
        let material = g.material("sky", None)?;
        g.materials[material]["doubleSided"] = json!(true);
        add_mesh(g, "sky", &pos, &[], &col, material);
        Ok(())
    }
}

/// The height of a line of the screen (from its middle, down) on the panorama of radius `r`.
fn height(y: i32, r: f32) -> f32 {
    (EYE - y as f32 * TALL * r * TAU / TURN as f32) * SCALE
}

/// Where a column of the panorama is, seen from above: x and z.
fn around(x: f32, r: f32) -> [f32; 2] {
    let (s, c) = sin_cos(x * TAU / TURN as f32);
    [s * r * SCALE, -c * r * SCALE]
}

/// An sRGB colour as glTF's linear vertex colour.
fn linear(c: [u8; 4]) -> [u8; 4] {
    let f = |v: u8| {
        let v = v as f32 / 255.0;
        let l = if v <= 0.04045 { v / 12.92 } else { libm::powf((v + 0.055) / 1.055, 2.4) };
        (l * 255.0).round() as u8
    };
    [f(c[0]), f(c[1]), f(c[2]), 255]
}

/// A node of its own mesh in the scene; `uv` and `colours` may be empty.
fn add_mesh(g: &mut Glb, name: &str, pos: &[[f32; 3]], uv: &[[f32; 2]], colours: &[[u8; 4]], material: usize) {
    let mut attributes = json!({"POSITION": g.floats(pos)});
    if !uv.is_empty() {
        attributes["TEXCOORD_0"] = json!(g.floats(uv));
    }
    if !colours.is_empty() {
        attributes["COLOR_0"] = json!(g.bytes4(colours, true));
    }
    let primitives = json!([{"attributes": attributes, "material": material}]);
    let mesh = glb::add(&mut g.meshes, json!({"name": name, "primitives": primitives}));
    let node = glb::add(&mut g.nodes, json!({"name": name, "mesh": mesh}));
    g.roots.push(node);
}

/// The arenas' files, by number.
pub fn read_all(files: &mut Files) -> Result<Vec<(usize, String, Vec<u8>)>> {
    let names = files.list("BG/");
    if names.len() != STAGES.len() {
        bail!("{} arenas in BG, not {} (is it Tekken USA, SLUS-00006?)", names.len(), STAGES.len());
    }
    names.into_iter().enumerate().map(|(k, f)| files.read(&f).map(|d| (k, f, d))).collect()
}

pub fn main(args: &[String]) -> Result<()> {
    let (jobs, src, out, only) = module_args(args, "export_stages DISC OUTDIR [stage,...] [--jobs N]")?;
    run(&Ctx { out: &out, log: &print_line, jobs }, &src, "", only.as_deref())
}

/// The arenas (`only` those numbers) as t1_stage_NN.glb in `dir` of the output, with index.json.
pub fn run(ctx: &Ctx, src: &Source, dir: &str, only: Option<&[usize]>) -> Result<()> {
    let mut stages = read_all(&mut src.files()?)?;
    if let Some(only) = only {
        if let Some(k) = only.iter().find(|k| **k >= STAGES.len()) {
            bail!("no arena {k}: they are 0 to {}", STAGES.len() - 1);
        }
        stages.retain(|s| only.contains(&s.0));
    }
    let index = parallel(ctx.jobs, &stages, |(k, source, data)| -> Result<Value> {
        let file = format!("t1_stage_{k:02}.glb");
        let s = Stage::parse(data).with_context(|| format!("arena {k}, {source}"))?;
        s.glb()?.write(ctx.out, &join(dir, &file))?;
        ctx.log(&format!("{file} {} layers {} sprites {}", STAGES[*k], s.layers, s.sprites.len()));
        Ok(json!({"id": k, "name": STAGES[*k], "file": file, "source": source, "layers": s.layers,
                  "sprites": s.sprites.len()}))
    })?;
    merge_index(ctx.out, &join(dir, "index.json"), index)
}
