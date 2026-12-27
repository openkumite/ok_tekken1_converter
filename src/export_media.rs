//! Sounds (VAB), music (CD audio), movies (STR), pictures (TIM, the arenas' flat pictures, the hit effects) and the
//! name entry's letters.
//!
//! usage: t1_convert export_media DISC OUTDIR [sfx,music,video,pictures,models] [--jobs N]
//!
//!   OUTDIR/sfx/BANK/NN.wav, music/trackNN.flac, video/NAME.avi (Motion-JPEG) with NAME.flac, pictures/SET/*.png,
//!   models/letters.glb, index.json

use crate::convert_all::{parallel, read_json, take_jobs, write_json};
use crate::exe::{CHARACTERS, Exe, FIGHTERS, STAGES, character_file, character_name, track_name};
use crate::export_characters::Archive;
use crate::export_stages::{Stage, read_all};
use crate::glb::{self, Glb};
use crate::kmd::{self, Atlas, corners};
use crate::math::gl_v;
use crate::ps1::{Files, Image, Source, Tim, Vram, arc, lz, part, tims, u32_, vab, wav};
use anyhow::{Context, Result, bail};
use ok_converter_common::io::{Ctx, StdFs, Vfs, join, print_line};
use ok_converter_common::psx::{Pcm, decode_xa, flac, str_to_avi};
use serde_json::{Value, json};
use std::io::{Read, Seek, SeekFrom};

/// What it exports, each a folder and a key of the index.
pub const PARTS: [&str; 5] = ["sfx", "music", "video", "pictures", "models"];

const RAW: usize = 2352;
const PREGAP: usize = 150; // sectors (two seconds) of silence before an audio track's INDEX 01
const SECTORS: usize = 150; // sectors a second at the double speed movies are read at
const JPEG_QUALITY: u8 = 95;

// ---- sounds ------------------------------------------------------------------------------------------------------
/// The three banks of the system: their files in SNDDAT and what they hold.
const SYSTEM_BANKS: [(&str, &str); 3] =
    [("COMMON", "Hits and system"), ("SYSVOICE", "Announcer"), ("END_SML", "Ending")];

fn export_bank(out: &dyn Vfs, dir: &str, key: &str, name: &str, vh: &[u8], vb: &[u8]) -> Result<Value> {
    let mut samples = Vec::new();
    for (i, (rate, pcm)) in vab(vh, vb).with_context(|| format!("the sounds of {name}"))?.iter().enumerate() {
        let file = format!("{key}/{i:02}.wav");
        out.write(&join(dir, &file), &wav(*rate, pcm))?;
        samples.push(json!({"file": file, "rate": rate, "seconds": hundredths(pcm.len() as f64 / *rate as f64)}));
    }
    Ok(json!({"name": name, "samples": samples}))
}

fn hundredths(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn export_sfx(ctx: &Ctx, files: &mut Files, dir: &str) -> Result<Vec<Value>> {
    let mut banks = Vec::new();
    for (key, name) in SYSTEM_BANKS {
        let (vh, vb) = (files.read(&format!("SNDDAT/{key}.VH"))?, files.read(&format!("SNDDAT/{key}.VB"))?);
        banks.push(export_bank(ctx.out, dir, &key.to_lowercase(), name, &vh, &vb)?);
    }
    for id in 0..CHARACTERS {
        let data = files.read(&character_file(id))?;
        let ar = Archive::parse(&data)?;
        banks.push(export_bank(ctx.out, dir, &format!("char_{id:02}"), &character_name(id), ar.vh, ar.vb)?);
    }
    let n: usize = banks.iter().map(|b| b["samples"].as_array().map_or(0, Vec::len)).sum();
    ctx.log(&format!("sfx banks {} samples {n}", banks.len()));
    Ok(banks)
}

// ---- music -------------------------------------------------------------------------------------------------------
fn export_music(ctx: &Ctx, src: &Source, exe: &Exe, dir: &str) -> Result<Vec<Value>> {
    if src.cdda.is_empty() {
        ctx.log("the image keeps no CD audio tracks (a .bin without its .cue, or an .iso): no music");
    }
    parallel(ctx.jobs, &src.cdda, |(n, track)| {
        let mut bytes = Vec::new();
        let mut f = track.open()?;
        f.seek(SeekFrom::Start((PREGAP * RAW) as u64))?;
        f.read_to_end(&mut bytes).with_context(|| format!("cannot read {}", track.name()))?;
        let samples: Vec<i16> = bytes.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
        let seconds = hundredths(samples.len() as f64 / 2.0 / 44100.0);
        let mut name = track_name(exe, *n)?;
        if samples.iter().all(|s| *s == 0) {
            name += ", silent";
        }
        let file = format!("track{n:02}.flac");
        ctx.out.write(&join(dir, &file), &flac(&Pcm { rate: 44100, channels: 2, samples })?)?;
        ctx.log(&format!("music track {n} {name}"));
        Ok(json!({"name": format!("{name} · CD track {n}"), "file": file, "track": n, "seconds": seconds}))
    })
}

// ---- movies ------------------------------------------------------------------------------------------------------
fn export_video(ctx: &Ctx, src: &Source, dir: &str) -> Result<Vec<Value>> {
    if !src.data.whole_sectors() {
        ctx.log("an image of the data alone (no Mode 2 Form 2 sectors): no movies");
        return Ok(Vec::new());
    }
    parallel(ctx.jobs, &src.files()?.list("MOVIE/"), |path| {
        let stem = path.trim_start_matches("MOVIE/").trim_end_matches(".STR").to_lowercase();
        let mut files = src.files()?;
        let (lba, size) = files.find(path)?;
        let raw = files.0.raw(lba as u64, size.div_ceil(2048) as u64)?;
        let sectors: Vec<Vec<u8>> = raw.as_chunks::<RAW>().0.iter().map(|s| s.to_vec()).collect();
        // a picture starts at each video sector whose chunk number is 0
        let first = |s: &&Vec<u8>| s[24..30] == [0x60, 1, 1, 0x80, 0, 0];
        let frames = sectors.iter().filter(first).count();
        let fps = movie_fps(frames, sectors.len());
        let (avi, sound) = (format!("{stem}.avi"), format!("{stem}.flac"));
        let pictures = str_to_avi(&sectors, fps, JPEG_QUALITY).with_context(|| path.clone())?;
        ctx.out.write(&join(dir, &avi), &pictures)?;
        let pcm = decode_xa(&sectors).with_context(|| path.clone())?;
        let silent = pcm.samples.is_empty();
        if !silent {
            ctx.out.write(&join(dir, &sound), &flac(&pcm)?)?;
        }
        let seconds = hundredths(frames as f64 / fps as f64);
        ctx.log(&format!(
            "video {stem} frames {frames} fps {fps} {seconds:.1}s{}",
            if silent { " no sound" } else { "" }
        ));
        Ok(json!({"name": stem, "file": avi, "audio_file": (!silent).then_some(sound), "fps": fps, "frames": frames,
                  "seconds": seconds}))
    })
}

/// A movie plays as fast as it is read: 15 pictures a second at 10 sectors each, 30 at 5.
fn movie_fps(frames: usize, sectors: usize) -> u32 {
    (frames as f64 * SECTORS as f64 / sectors.max(1) as f64).round().max(1.0) as u32
}

// ---- pictures ----------------------------------------------------------------------------------------------------
fn picture(ctx: &Ctx, dir: &str, file: String, name: &str, im: &Image) -> Result<Value> {
    ctx.out.write(&join(dir, &file), &im.png()?)?;
    Ok(json!({"name": name, "file": file, "w": im.w, "h": im.h}))
}

/// Pictures side by side.
fn row(parts: &[Image]) -> Image {
    let mut im = Image::new(parts.iter().map(|p| p.w).sum(), parts.iter().map(|p| p.h).max().unwrap_or(0));
    let mut x = 0;
    for p in parts {
        im.blit(p, x, 0);
        x += p.w;
    }
    im
}

/// The menus' pictures (TIZ/*.TIA: an arc of TIMs, LZ-packed but in JYOCHU).
fn interface(d: &[u8]) -> Result<Vec<Image>> {
    let mut list: Vec<Tim> = Vec::new();
    for e in arc(d)? {
        list.extend(if u32_(e, 0)? == 0x10 { tims(e) } else { tims(&lz(e)?) });
    }
    let mut groups: Vec<Vec<Tim>> = Vec::new();
    for t in list.into_iter().filter(|t| t.img.is_some()) {
        // A wide picture is cut into 8-bit strips; the ones after the first have an empty CLUT at (0, 0).
        let strip = t.bpp == 8 && t.clut.as_ref().is_some_and(|c| c.x == 0 && c.y == 0);
        match groups.last_mut() {
            Some(g) if strip && g[0].bpp == 8 => g.push(t),
            _ => groups.push(vec![t]),
        }
    }
    let whole = |g: &Vec<Tim>| {
        let palette = g[0].clut.as_ref().map_or(&[][..], |c| &c.px);
        row(&g.iter().filter_map(|t| t.image(palette)).collect::<Vec<_>>())
    };
    Ok(groups.iter().map(whole).filter(|im| im.w > 0).collect())
}

const CHARACTER_SPARKS: u32 = 0x800a_0808; // 17 records of 0x14 bytes: +0xA s16 1 = added to the screen, +0xC u16 [3]
// the tint (128 the whole), +0x12 u16 its red and green exchanged
const COMMON_SPARKS: u32 = 0x800a_095c; // the same, +0 u32 the frames (LZ) in the EXE
const COMMON_NAMES: [&str; 5] = ["Hit spark A", "Hit spark B", "Hit spark C", "Dust", "Jack hit spark"];

/// A spark's CLUT colour as its record tints it: each channel times its own over 128, one gone black made 0x0400
/// (black is see-through).
fn tinted(c: u16, tint: [u32; 3], swap: bool) -> u16 {
    if c == 0 {
        return 0;
    }
    let ch = |i: usize| (((c as u32 >> (5 * i) & 31) * tint[i]) >> 7).min(31);
    let (r, g, b) = (ch(0), ch(1), ch(2));
    let (r, g) = if swap { (((g * 0xc0) >> 7) & 31, (r + 24) & 31) } else { (r, g) };
    let v = (r | g << 5 | b << 10) as u16;
    c & 0x8000 | if v == 0 { 0x400 } else { v }
}

/// A hit effect's frames side by side (one a game frame), and its index entry.
fn export_spark(ctx: &Ctx, exe: &Exe, dir: &str, k: usize, name: &str, data: &[u8], record: u32) -> Result<Value> {
    let list = tims(data);
    let tint = [exe.u16(record + 12)? as u32, exe.u16(record + 14)? as u32, exe.u16(record + 16)? as u32];
    let swap = exe.u16(record + 18)? != 0;
    // the first frame's palette serves them all
    let palette = list.first().and_then(|t| t.clut.as_ref()).with_context(|| format!("{name} has no palette"))?;
    let palette: Vec<u16> = palette.px.iter().map(|&c| tinted(c, tint, swap)).collect();
    let frames: Vec<Image> = list.iter().filter_map(|t| t.image(&palette)).collect();
    let mut e = picture(ctx, dir, format!("sparks/{k:02}.png"), name, &row(&frames))?;
    e["frames"] = json!(frames.len());
    e["additive"] = json!(exe.u16(record + 10)? == 1);
    Ok(e)
}

fn export_pictures(ctx: &Ctx, files: &mut Files, exe: &Exe, dir: &str) -> Result<Vec<Value>> {
    let mut sets = Vec::new();
    for path in files.list("TIZ/") {
        let set = path.trim_start_matches("TIZ/").trim_end_matches(".TIA").to_lowercase();
        let images = interface(&files.read(&path)?).with_context(|| path.clone())?;
        let save =
            |(i, im): (usize, &Image)| picture(ctx, dir, format!("{set}/{i:02}.png"), &format!("{set} {i:02}"), im);
        sets.push(json!({"name": path, "images": images.iter().enumerate().map(save).collect::<Result<Vec<_>>>()?}));
    }
    let stages = parallel(ctx.jobs, &read_all(files)?, |(k, _, d)| {
        let (s, name) = (Stage::parse(d)?, STAGES[*k]);
        let panorama =
            picture(ctx, dir, format!("stages/stage_{k:02}.png"), &format!("{name}, panorama"), &s.panorama())?;
        Ok([panorama, picture(ctx, dir, format!("stages/floor_{k:02}.png"), &format!("{name}, floor"), &s.floor())?])
    })?;
    sets.push(json!({"name": "Arenas", "images": stages.concat()}));
    let mut sparks = Vec::new();
    for (i, (_, name)) in FIGHTERS.iter().enumerate() {
        let data = files.read(&character_file(i))?;
        let data = lz(part(&Archive::parse(&data)?.model, 3)?)?;
        let record = CHARACTER_SPARKS + i as u32 * 0x14;
        sparks.push(export_spark(ctx, exe, dir, i, &format!("{name} hit spark"), &data, record)?);
    }
    for (i, name) in COMMON_NAMES.iter().enumerate() {
        let record = COMMON_SPARKS + i as u32 * 0x14;
        let data = lz(exe.at(exe.u32(record)?)?)?;
        sparks.push(export_spark(ctx, exe, dir, FIGHTERS.len() + i, name, &data, record)?);
    }
    sets.push(json!({"name": "Hit effects", "images": sparks}));
    let n: usize = sets.iter().map(|s| s["images"].as_array().map_or(0, Vec::len)).sum();
    ctx.log(&format!("pictures sets {} images {n}", sets.len()));
    Ok(sets)
}

// ---- models ------------------------------------------------------------------------------------------------------
/// The name entry's 40 letters (ETC/ALPH.KMZ), laid out ten a row, in the stone texture of NAME0.TIA (its entry 2:
/// the model leaves the page and the CLUT to the game).
fn export_letters(ctx: &Ctx, files: &mut Files, dir: &str) -> Result<Vec<Value>> {
    let mut objects = kmd::parse(&lz(&files.read("ETC/ALPH.KMZ")?)?)?;
    let stone = tims(&lz(part(&arc(&files.read("TIZ/NAME0.TIA")?)?, 2)?)?);
    let mut vram = Vram::default();
    vram.load(&stone);
    let blocks = stone.first().and_then(|t| t.clut.as_ref().zip(t.img.as_ref()));
    let (clut, img) = blocks.context("the letters' texture is no TIM with a CLUT")?;
    for f in objects.iter_mut().flat_map(|o| &mut o.faces) {
        f.clut = ((clut.y << 6) | (clut.x / 16)) as u16;
        f.tpage = ((img.x / 64) | ((img.y / 256) << 4)) as u16;
    }
    let mut g = Glb::default();
    let atlas = Atlas::new(&vram, objects.iter().flat_map(|o| &o.faces));
    let material = g.material("stone", Some(&atlas.image))?;
    let mut triangles = 0;
    for (n, o) in objects.iter().enumerate() {
        let (mut pos, mut uv) = (Vec::new(), Vec::new());
        for f in &o.faces {
            for &c in corners(f) {
                pos.push(gl_v(o.verts[f.idx[c]]));
                uv.push(atlas.uv(f, c));
            }
        }
        triangles += pos.len() / 3;
        let attributes = json!({"POSITION": g.floats(&pos), "TEXCOORD_0": g.floats(&uv)});
        let primitives = json!([{"attributes": attributes, "material": material}]);
        let name = format!("glyph {n:02}");
        let mesh = glb::add(&mut g.meshes, json!({"name": name, "primitives": primitives}));
        let at = [(n % 10) as f32 * 0.35 - 1.6, 1.5 - (n / 10) as f32 * 0.4, 0.0];
        // one-sided plates that face away: turned half round
        let node = json!({"name": name, "mesh": mesh, "translation": at, "rotation": [0, 1, 0, 0]});
        let node = glb::add(&mut g.nodes, node);
        g.roots.push(node);
    }
    g.write(ctx.out, &join(dir, "letters.glb"))?;
    ctx.log(&format!("letters.glb triangles {triangles}"));
    Ok(vec![json!({"name": "Name entry letters", "file": "letters.glb", "triangles": triangles})])
}

pub fn main(args: &[String]) -> Result<()> {
    let (jobs, args) = take_jobs(args);
    let [src, out, rest @ ..] = &args[..] else {
        bail!("usage: t1_convert export_media DISC OUTDIR [{}] [--jobs N]", PARTS.join(","))
    };
    let what: Vec<&str> = rest.first().map_or(PARTS.to_vec(), |s| s.split(',').collect());
    if let Some(w) = what.iter().find(|w| !PARTS.contains(w)) {
        bail!("no part {w:?}: the parts are {}", PARTS.join(", "));
    }
    run(&Ctx { out: &StdFs(out.into()), log: &print_line, jobs }, &Source::open(src)?, "", &what)
}

/// The parts `what` (of [`PARTS`]) in `dir` of the output, with index.json (an earlier run's other parts stay in it).
pub fn run(ctx: &Ctx, src: &Source, dir: &str, what: &[&str]) -> Result<()> {
    let ipath = join(dir, "index.json");
    let mut index = if ctx.out.exists(&ipath) { read_json(ctx.out, &ipath)? } else { json!({}) };
    if !index.is_object() {
        bail!("{ipath} is not an object");
    }
    let mut files = src.files()?;
    let exe = Exe::read(&mut files)?;
    for part in PARTS.into_iter().filter(|p| what.contains(p)) {
        let dir = join(dir, part);
        index[part] = json!(match part {
            "sfx" => export_sfx(ctx, &mut files, &dir)?,
            "music" => export_music(ctx, src, &exe, &dir)?,
            "video" => export_video(ctx, src, &dir)?,
            "pictures" => export_pictures(ctx, &mut files, &exe, &dir)?,
            _ => export_letters(ctx, &mut files, &dir)?,
        });
    }
    write_json(ctx.out, &ipath, &index)
}

#[cfg(test)]
mod tests {
    use super::{movie_fps, tinted};

    /// OPENING.STR, LOGO.STR (its pictures 4 to 6 sectors long) and NAMCO.STR.
    #[test]
    fn movie_rates() {
        assert_eq!([(800, 8000), (155, 776), (170, 850)].map(|(f, s)| movie_fps(f, s)), [15, 30, 30]);
    }

    /// 128 keeps a colour; channels scale and clamp at 31; the transparency bit stays; black made by a tint is 0x0400,
    /// black itself stays see-through.
    #[test]
    fn spark_tint() {
        assert_eq!(tinted(0x7fff, [128; 3], false), 0x7fff);
        assert_eq!(tinted(0x8000 | 16 << 10 | 10 << 5 | 20, [128, 64, 255], false), 0x8000 | 31 << 10 | 5 << 5 | 20);
        assert_eq!(tinted(1, [64, 128, 128], false), 0x0400);
        assert_eq!(tinted(0, [255; 3], true), 0);
        assert_eq!(tinted(8 << 5 | 2, [128; 3], true), 26 << 5 | 12);
    }
}
