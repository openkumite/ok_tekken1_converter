//! Motions: 57 channels as keys every 16 frames and packed steps of two frames between them (the game's decoder,
//! 0x800504C8, gives the same poses bit for bit).

use crate::ps1::u16_;

/// Heading, height, travel; then 18 joints' three angles (65536 a turn).
pub const CHANNELS: usize = 57;
pub type Pose = [i16; CHANNELS];

/// Halfword `i`; 0 past the end, where the decoder's refill may look one word ahead.
fn half(d: &[u8], i: usize) -> u16 {
    u16_(d, i * 2).unwrap_or(0)
}

struct Bits<'a> {
    d: &'a [u8],
    at: usize,
    acc: u32,
    n: u32,
}

impl Bits<'_> {
    fn new(d: &[u8], at: usize) -> Bits<'_> {
        Bits { d, at, acc: 0, n: 0 }
    }
    fn read(&mut self, bits: u32) -> i32 {
        if self.n < 16 {
            self.acc = self.acc.wrapping_add((half(self.d, self.at) as u32) << self.n);
            self.at += 1;
            self.n += 16;
        }
        let v = self.acc & ((1 << bits) - 1);
        self.acc >>= bits;
        self.n -= bits;
        v as i32
    }
}

/// How many frames a motion has.
pub fn frames(d: &[u8]) -> usize {
    half(d, 0) as usize
}

/// Channels 1 and 2 are distances, the rest angles: how far their stored values are shifted.
fn shift(ch: usize) -> u32 {
    if ch == 1 || ch == 2 { 2 } else { 5 }
}

/// One frame of a motion. An odd frame is halfway between the stored ones around it.
pub fn pose(d: &[u8], frame: usize) -> Pose {
    let n = frames(d) as i32;
    let mut f = frame as i32;
    if f == n - 2 && f & 1 == 1 {
        f = n - 3;
    } else if f >= n - 1 {
        f = ((n - 2) & !15) + 16;
    }
    let base = half(d, 1) as usize;
    let mut b = Bits::new(d, base);
    let mut next = base + b.read(7) as usize;
    let mut out: Pose = std::array::from_fn(|ch| (b.read(12) << shift(ch)) as i16);
    let mut left = if f & 15 == 15 { 16 } else { f & 15 };
    if f >> 4 != 0 {
        next = half(d, 1 + (f >> 4) as usize) as usize;
        left += 2;
    }
    let (mut code, mut skip, mut first) = ([0; CHANNELS], [0; CHANNELS], true);
    while left > 0 {
        b = Bits::new(d, next);
        next += b.read(7) as usize;
        for ch in 0..CHANNELS {
            if skip[ch] == 0 {
                code[ch] = b.read(4);
                if code[ch] > 7 {
                    skip[ch] = b.read(3) + 1;
                    code[ch] -= 8;
                }
            } else {
                skip[ch] -= 1;
            }
            step(&mut b, &mut out[ch], code[ch], shift(ch), left == 1, first && f > 15);
        }
        left -= 2;
        first = false;
    }
    out
}

/// One channel's next step. `code`: 0 none, 1..=6 a difference of 2, 4 or 6 bits up or down, 7 a whole value.
/// `half_way`: only half of it, for an odd frame. `key`: the block is a key's, its whole values full ones.
fn step(b: &mut Bits, p: &mut i16, code: i32, sh: u32, half_way: bool, key: bool) {
    if code == 0 {
        return;
    }
    if code < 7 {
        let bits = [2, 2, 4, 4, 6, 6][code as usize - 1];
        let mut v = (b.read(bits) + if code & 1 == 1 { 1 } else { -(1 << bits) }) * (1 << sh);
        if half_way {
            v /= 2;
        }
        *p = p.wrapping_add(v as i16);
        return;
    }
    let v = b.read(12);
    if key {
        *p = (v << sh) as i16;
        return;
    }
    let whole = if sh == 2 { (v & 0x3ff) << 4 } else { v << 7 } as i16;
    match (half_way, v >> 10) {
        (false, kind) => {
            if kind == 3 {
                b.read(10); // the halfway value, for odd frames
            }
            *p = whole;
        }
        (true, 0) => {}
        (true, 1) => *p = p.wrapping_add(whole.wrapping_sub(*p) / 2),
        (true, 2) => *p = whole,
        (true, _) => {
            let w = b.read(10) << 2;
            *p = match (sh, w & 0x800) {
                (5, _) => w << 5,
                (_, 0) => w << 2,
                _ => (w + 0x800) * 4 + 0x8000,
            } as i16;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::ps1::{cut, i16_, u32_};

    /// Every frame of every motion against poses the game's own decoder made. `T1_ORACLE`: files of them (separated
    /// by commas), each a list of {u32 length, a motion, its frames x 57 s16}.
    #[test]
    fn the_games_poses() {
        let Ok(files) = std::env::var("T1_ORACLE") else { return };
        let mut poses = 0;
        for d in files.split(',').map(|f| std::fs::read(f).unwrap()) {
            let mut o = 0;
            while o < d.len() {
                let len = u32_(&d, o).unwrap() as usize;
                let m = cut(&d, o + 4, len).unwrap();
                o += 4 + len;
                for f in 0..frames(m) {
                    let want: Pose = std::array::from_fn(|c| i16_(&d, o + c * 2).unwrap());
                    assert_eq!(pose(m, f), want, "frame {f} of {}", frames(m));
                    (o, poses) = (o + CHANNELS * 2, poses + 1);
                }
            }
        }
        println!("{poses} poses identical");
    }

    /// A one-frame motion is its key: 12-bit values, distances shifted by 2 and angles by 5.
    #[test]
    fn a_key() {
        let mut bits = vec![(0u32, 7)];
        bits.extend((0..CHANNELS as u32).map(|c| (c, 12)));
        let mut d = vec![1, 0, 2, 0];
        let (mut acc, mut n) = (0u64, 0);
        for (v, k) in bits {
            (acc, n) = (acc | (v as u64) << n, n + k);
            while n >= 8 {
                d.push(acc as u8);
                (acc, n) = (acc >> 8, n - 8);
            }
        }
        d.push(acc as u8);
        let p = pose(&d, 0);
        assert_eq!(p[..4], [0, 4, 8, 96]);
        assert_eq!(p[56], 56 << 5);
    }
}
