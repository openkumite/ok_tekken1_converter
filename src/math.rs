//! Rigid transforms in the game's axes and units, and their way into glTF's.
//!
//! The sines and the rest come from the `libm` crate, so that every platform writes the same bits.

pub type V3 = [f32; 3];
pub type M3 = [V3; 3];

/// Metres of a game unit (about a millimetre).
pub const SCALE: f32 = 0.001;

pub fn sin_cos(a: f32) -> (f32, f32) {
    (libm::sinf(a), libm::cosf(a))
}
pub fn mul(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}
pub fn rot(m: &M3, v: V3) -> V3 {
    std::array::from_fn(|i| dot(m[i], v))
}
pub fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] + b[i])
}
pub fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
pub fn scale(a: V3, s: f32) -> V3 {
    a.map(|v| v * s)
}
pub fn dot(a: V3, b: V3) -> f32 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

/// A rotation, then a translation.
#[derive(Clone, Copy)]
pub struct Xf {
    pub m: M3,
    pub t: V3,
}

impl Xf {
    pub fn then(&self, c: &Xf) -> Xf {
        Xf { m: mul(&self.m, &c.m), t: self.apply(c.t) }
    }
    pub fn apply(&self, v: V3) -> V3 {
        add(rot(&self.m, v), self.t)
    }
}

/// Rz * Ry * Rx.
pub fn euler(rx: f32, ry: f32, rz: f32) -> M3 {
    let ((sx, cx), (sy, cy), (sz, cz)) = (sin_cos(rx), sin_cos(ry), sin_cos(rz));
    [
        [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx],
        [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx],
        [-sy, cy * sx, cy * cx],
    ]
}

/// A point of the game (y down, z into the screen) in glTF (y up, z towards the viewer): half a turn about x.
pub fn gl_v(v: V3) -> V3 {
    [v[0] * SCALE, -v[1] * SCALE, -v[2] * SCALE]
}

/// A rotation of the game as a glTF quaternion.
pub fn gl_q(m: &M3) -> [f32; 4] {
    let [x, y, z, w] = quat(m);
    [x, -y, -z, w]
}

/// The inverse of a transform of the game as a glTF matrix (column-major).
pub fn gl_inverse(x: &Xf) -> [f32; 16] {
    let s = [1.0, -1.0, -1.0];
    let m: M3 = std::array::from_fn(|i| std::array::from_fn(|k| x.m[i][k] * s[i] * s[k]));
    let t = gl_v(x.t);
    let mut o = [0.0; 16];
    for c in 0..3 {
        for r in 0..3 {
            o[c * 4 + r] = m[c][r];
        }
        o[12 + c] = -(0..3).map(|k| m[k][c] * t[k]).sum::<f32>();
    }
    o[15] = 1.0;
    o
}

fn quat(m: &M3) -> [f32; 4] {
    let (t, q) = if m[2][2] < 0.0 {
        if m[0][0] > m[1][1] {
            let t = 1.0 + m[0][0] - m[1][1] - m[2][2];
            (t, [t, m[1][0] + m[0][1], m[0][2] + m[2][0], m[2][1] - m[1][2]])
        } else {
            let t = 1.0 - m[0][0] + m[1][1] - m[2][2];
            (t, [m[1][0] + m[0][1], t, m[2][1] + m[1][2], m[0][2] - m[2][0]])
        }
    } else if m[0][0] < -m[1][1] {
        let t = 1.0 - m[0][0] - m[1][1] + m[2][2];
        (t, [m[0][2] + m[2][0], m[2][1] + m[1][2], t, m[1][0] - m[0][1]])
    } else {
        let t = 1.0 + m[0][0] + m[1][1] + m[2][2];
        (t, [m[2][1] - m[1][2], m[0][2] - m[2][0], m[1][0] - m[0][1], t])
    };
    q.map(|v| v * 0.5 / t.sqrt())
}
