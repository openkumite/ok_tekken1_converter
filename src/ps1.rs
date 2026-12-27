//! The PlayStation formats the disc uses: Namco's LZ and "arc" containers, TIM pictures and VRAM, VAB sound banks;
//! and the disc itself ([`Source`]).

use anyhow::{Context, Result, bail};
use ok_converter_common::disc::{Disc, Iso};
use ok_converter_common::io::DiscFile;

fn bytes<const N: usize>(d: &[u8], o: usize) -> Result<[u8; N]> {
    let b = d.get(o..).and_then(|d| d.first_chunk::<N>());
    b.copied().with_context(|| format!("the data ends at {:#x}, {N} bytes are read at {o:#x}", d.len()))
}
pub fn u8_(d: &[u8], o: usize) -> Result<u8> {
    Ok(bytes::<1>(d, o)?[0])
}
pub fn u16_(d: &[u8], o: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(bytes(d, o)?))
}
pub fn i16_(d: &[u8], o: usize) -> Result<i16> {
    Ok(i16::from_le_bytes(bytes(d, o)?))
}
pub fn u32_(d: &[u8], o: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(bytes(d, o)?))
}
/// A u32 as an offset or a count.
pub fn at_(d: &[u8], o: usize) -> Result<usize> {
    Ok(u32_(d, o)? as usize)
}
/// `n` bytes at `o`.
pub fn cut(d: &[u8], o: usize, n: usize) -> Result<&[u8]> {
    d.get(o..)
        .and_then(|d| d.get(..n))
        .with_context(|| format!("the data ends at {:#x}: no {n:#x} bytes at {o:#x}", d.len()))
}
/// Everything from `o` on.
pub fn tail(d: &[u8], o: usize) -> Result<&[u8]> {
    d.get(o..).with_context(|| format!("the data ends at {:#x}, before {o:#x}", d.len()))
}

// ---- the disc --------------------------------------------------------------------------------------------------------
/// The disc a conversion reads: track 1 and the CD-audio tracks (number, track) the image keeps.
pub struct Source {
    pub data: Box<dyn DiscFile>,
    pub cdda: Vec<(u8, Box<dyn DiscFile>)>,
}

impl Source {
    /// The disc image at `path`, in any format ok_converter_common reads (an archive too).
    pub fn open(path: impl AsRef<std::path::Path>) -> Result<Source> {
        let disc = Disc::open_path(path.as_ref())?;
        let audio = disc.tracks.iter().filter(|t| t.audio && !t.is_empty());
        let cdda = audio.map(|t| (t.number, Box::new(t.clone()) as Box<dyn DiscFile>)).collect();
        Ok(Source { data: Box::new(disc.data()?.clone()), cdda })
    }

    pub fn files(&self) -> Result<Files> {
        Ok(Files(Iso::open(self.data.as_ref())?))
    }
}

/// Track 1's files.
pub struct Files(pub Iso);

impl Files {
    pub fn read(&mut self, name: &str) -> Result<Vec<u8>> {
        let (lba, size) = self.find(name)?;
        self.0.read_file(lba, size)
    }
    pub fn find(&self, name: &str) -> Result<(u32, u32)> {
        self.0.find(name).with_context(|| format!("{name} is not on the disc (is it Tekken USA, SLUS-00006?)"))
    }
    /// The files of a folder, in the disc's order.
    pub fn list(&self, dir: &str) -> Vec<String> {
        self.0.files.iter().filter(|f| f.0.starts_with(dir)).map(|f| f.0.clone()).collect()
    }
}

// ---- containers ------------------------------------------------------------------------------------------------------
/// The most an LZ stream may unpack to (the disc's largest is about 130 KB).
const LZ_MAX: usize = 4 << 20;

/// Namco's LZ: control bytes read from bit 0, each ending at its top set bit; 1 a literal, 0 a copy (big-endian word:
/// 5 bits of length, 0 as 32; 11 bits of distance, 0 as 2048); a zero control byte ends the stream.
pub fn lz(d: &[u8]) -> Result<Vec<u8>> {
    let (mut out, mut i) = (Vec::new(), 0);
    loop {
        let mut flags = u8_(d, i)?;
        i += 1;
        if flags == 0 {
            return Ok(out);
        }
        while flags > 1 {
            if flags & 1 == 1 {
                out.push(u8_(d, i)?);
                i += 1;
            } else {
                let v = u16::from_be_bytes(bytes(d, i)?) as usize;
                i += 2;
                let from = |v: usize, zero: usize| if v == 0 { zero } else { v };
                let start =
                    out.len().checked_sub(from(v & 0x7ff, 0x800)).context("an LZ copy from before its start")?;
                for k in start..start + from(v >> 11, 32) {
                    out.push(out[k]);
                }
            }
            flags >>= 1;
        }
        if out.len() > LZ_MAX {
            bail!("an LZ stream without its end");
        }
    }
}

/// The parts of an "arc": u32 n; n x {u32 offset, u32 size}.
pub fn arc(d: &[u8]) -> Result<Vec<&[u8]>> {
    (0..at_(d, 0)?).map(|k| cut(d, at_(d, 4 + 8 * k)?, at_(d, 8 + 8 * k)?)).collect()
}

/// Part `k` of an arc.
pub fn part<'a>(parts: &[&'a [u8]], k: usize) -> Result<&'a [u8]> {
    parts.get(k).copied().with_context(|| format!("the archive has no part {k}"))
}

// ---- pictures --------------------------------------------------------------------------------------------------------
/// A TIM's CLUT or image: its place in VRAM and its words.
#[derive(Clone)]
pub struct Block {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub px: Vec<u16>,
}

#[derive(Clone)]
pub struct Tim {
    pub bpp: usize,
    pub clut: Option<Block>,
    pub img: Option<Block>,
}

/// A block and where the next one starts; None when it runs past the data.
fn block(d: &[u8], p: usize) -> Option<(Block, usize)> {
    let [x, y, w, h] = [4, 6, 8, 10].map(|o| u16_(d, p + o).map_or(0, usize::from));
    let px = cut(d, p + 12, w * h * 2).ok()?.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
    let len = at_(d, p).ok()?;
    (len >= 12 + w * h * 2).then_some((Block { x, y, w, h, px }, p + len))
}

/// The TIMs that follow each other in `d` (one cut short at its picture: its palette alone).
pub fn tims(d: &[u8]) -> Vec<Tim> {
    let (mut out, mut p) = (Vec::new(), 0);
    while u32_(d, p).is_ok_and(|v| v == 0x10) {
        let Ok(flags) = u32_(d, p + 4) else { break };
        p += 8;
        let mut t = Tim { bpp: [4, 8, 16, 24][(flags & 3) as usize], clut: None, img: None };
        if flags & 8 != 0 {
            let Some((b, next)) = block(d, p) else { break };
            (t.clut, p) = (Some(b), next);
        }
        let img = block(d, p);
        if let Some((_, next)) = &img {
            p = *next;
        }
        let last = img.is_none();
        t.img = img.map(|b| b.0);
        out.push(t);
        if last {
            break;
        }
    }
    out
}

/// A 15-bit colour as RGBA (0: see-through).
pub fn rgba(c: u16) -> [u8; 4] {
    let e = |v: u16| ((v & 31) << 3 | (v & 31) >> 2) as u8;
    if c == 0 { [0; 4] } else { [e(c), e(c >> 5), e(c >> 10), 255] }
}

pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl Image {
    pub fn new(w: usize, h: usize) -> Image {
        Image { w, h, px: vec![0; w * h * 4] }
    }
    pub fn put(&mut self, x: usize, y: usize, c: [u8; 4]) {
        let o = (y * self.w + x) * 4;
        self.px[o..o + 4].copy_from_slice(&c);
    }
    pub fn get(&self, x: usize, y: usize) -> [u8; 4] {
        std::array::from_fn(|k| self.px[(y * self.w + x) * 4 + k])
    }
    /// `src` over it at (x, y), its see-through texels left out.
    pub fn blit(&mut self, src: &Image, x: usize, y: usize) {
        for sy in 0..src.h.min(self.h.saturating_sub(y)) {
            for sx in 0..src.w.min(self.w.saturating_sub(x)) {
                let c = src.get(sx, sy);
                if c[3] != 0 {
                    self.put(x + sx, y + sy, c);
                }
            }
        }
    }
    pub fn png(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, self.w as u32, self.h as u32);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()?.write_image_data(&self.px)?;
        Ok(out)
    }
}

impl Tim {
    /// Its picture in the colours of `palette`; None without one, or when it uses colours the palette lacks.
    pub fn image(&self, palette: &[u16]) -> Option<Image> {
        let b = self.img.as_ref()?;
        let per = 16 / self.bpp.min(16);
        let mut im = Image::new(b.w * per, b.h);
        for y in 0..b.h {
            for x in 0..b.w * per {
                let v = b.px[y * b.w + x / per];
                let k = (v >> (x % per * self.bpp)) as usize & ((1 << self.bpp.min(8)) - 1);
                im.put(x, y, rgba(if per == 1 { v } else { *palette.get(k)? }));
            }
        }
        Some(im)
    }
}

pub struct Vram(Vec<u16>);

impl Default for Vram {
    fn default() -> Self {
        Vram(vec![0; 1024 * 512])
    }
}

impl Vram {
    pub fn load(&mut self, tims: &[Tim]) {
        for b in tims.iter().flat_map(|t| [&t.clut, &t.img]).flatten() {
            for y in 0..b.h {
                for x in 0..b.w {
                    self.0[(b.y + y) % 512 * 1024 + (b.x + x) % 1024] = b.px[y * b.w + x];
                }
            }
        }
    }
    /// The texel (u, v) of a texture page through a CLUT, both as in a GPU packet.
    pub fn texel(&self, tpage: u16, clut: u16, u: usize, v: usize) -> [u8; 4] {
        let (px, py) = ((tpage & 15) as usize * 64, (tpage >> 4 & 1) as usize * 256);
        let (cx, cy) = ((clut & 63) as usize * 16, (clut >> 6 & 511) as usize);
        let at = |x: usize, y: usize| self.0[y % 512 * 1024 + x % 1024];
        rgba(match tpage >> 7 & 3 {
            0 => at(cx + (at(px + u / 4, py + v) >> (u % 4 * 4)) as usize % 16, cy),
            1 => at(cx + (at(px + u / 2, py + v) >> (u % 2 * 8)) as usize % 256, cy),
            _ => at(px + u, py + v),
        })
    }
}

// ---- sound -----------------------------------------------------------------------------------------------------------
const ADPCM_K: [(i32, i32); 5] = [(0, 0), (60, 0), (115, -52), (98, -55), (122, -60)];

/// SPU ADPCM (16-byte blocks: shift and filter, flags, 28 samples of 4 bits) up to its end flag.
pub fn spu_adpcm(d: &[u8]) -> Vec<i16> {
    let (mut s1, mut s2, mut out) = (0i32, 0i32, Vec::with_capacity(d.len() / 16 * 28));
    for b in d.as_chunks::<16>().0 {
        let (shift, (k0, k1)) = ((b[0] & 15).min(12), ADPCM_K[(b[0] >> 4).min(4) as usize]);
        for nibble in b[2..].iter().flat_map(|x| [x & 15, x >> 4]) {
            let v = ((i32::from(nibble) << 28 >> 16) >> shift) + ((s1 * k0 + s2 * k1 + 32) >> 6);
            (s2, s1) = (s1, v.clamp(-32768, 32767));
            out.push(s1 as i16);
        }
        if b[1] & 1 != 0 {
            break;
        }
    }
    out
}

/// Every tone of a VAB bank (`vh` its header, `vb` its body): the rate it plays at and its samples. The game always
/// plays note 60, so the rate is 44100 Hz moved by the tone's centre note and fine shift.
pub fn vab(vh: &[u8], vb: &[u8]) -> Result<Vec<(u32, Vec<i16>)>> {
    if !vh.starts_with(b"pBAV") {
        bail!("not a VAB sound bank");
    }
    let (programs, vags) = (u16_(vh, 18)? as usize, u16_(vh, 22)? as usize);
    let sizes = 2080 + programs * 512;
    let mut ends = vec![0];
    for i in 0..=vags {
        ends.push(ends[i] + u16_(vh, sizes + 2 * i)? as usize * 8);
    }
    let (mut out, mut table) = (Vec::new(), 0);
    for p in 0..128 {
        let tones = u8_(vh, 32 + p * 16)? as usize;
        for t in 0..tones {
            let e = cut(vh, 2080 + table * 512 + t * 32, 32)?;
            let vag = u16_(e, 22)? as usize;
            if vag == 0 || vag > vags {
                continue;
            }
            let rate = 44100.0 * libm::pow(2.0, (60.0 - e[4] as f64 + e[5] as f64 / 128.0) / 12.0);
            let body = tail(vb, ends[vag])?;
            out.push((rate.round() as u32, spu_adpcm(&body[..(ends[vag + 1] - ends[vag]).min(body.len())])));
        }
        table += (tones > 0) as usize;
    }
    Ok(out)
}

/// Mono 16-bit samples as a WAV file.
pub fn wav(rate: u32, pcm: &[i16]) -> Vec<u8> {
    let n = pcm.len() as u32 * 2;
    let le = |v: &[u32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let head = [
        b"RIFF",
        &le(&[36 + n])[..],
        b"WAVEfmt ",
        &le(&[16, 1 | 1 << 16, rate, rate * 2, 2 | 16 << 16]),
        b"data",
        &le(&[n]),
    ];
    head.into_iter().flatten().copied().chain(pcm.iter().flat_map(|s| s.to_le_bytes())).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Two literals and a copy of three bytes from two back; a stream cut short or copying from nowhere is an error.
    #[test]
    fn lz_literals_and_copies() {
        let d = [0b1011, b'a', b'b', 3 << 3, 2, 0];
        assert_eq!(lz(&d).unwrap(), b"ababa");
        assert!(lz(&d[..5]).is_err());
        assert!(lz(&[0b10, 1 << 3, 1, 0]).is_err());
    }

    /// A 4-bit TIM through its CLUT, by itself and from VRAM.
    #[test]
    fn a_tim_and_its_texels() {
        let half = |v: &[u16]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let mut clut = [0u16; 16];
        clut[2] = 31;
        let mut d = half(&[0x10, 0, 8, 0, 12 + 32, 0, 0, 480, 16, 1]);
        d.extend(half(&clut));
        d.extend(half(&[12 + 2, 0, 64, 0, 1, 1, 0x0020]));
        let t = tims(&d);
        let im = t[0].image(&t[0].clut.as_ref().unwrap().px).unwrap();
        assert_eq!((im.w, im.h, im.get(0, 0)[3], im.get(1, 0)), (4, 1, 0, [255, 0, 0, 255]));
        let mut v = Vram::default();
        v.load(&t);
        assert_eq!(v.texel(1, 480 << 6, 1, 0), [255, 0, 0, 255]);
    }

    /// Samples are signed, the low nibble first; the end flag stops them.
    #[test]
    fn adpcm_nibbles() {
        let mut b = [0u8; 32];
        (b[1], b[2]) = (1, 0x8f);
        let pcm = spu_adpcm(&b);
        assert_eq!((pcm.len(), &pcm[..2]), (28, &[-4096, -32768][..]));
        assert_eq!(wav(22050, &pcm).len(), 44 + 56);
    }
}
