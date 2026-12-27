//! Characters (CHAR_CD/OMOTE and URA/*.ARC) as glTF: the skinned model with its cords, and every motion as a clip.
//!
//! usage: t1_convert export_characters DISC OUTDIR [id,...] [--jobs N]

use crate::anim::{self, Pose};
use crate::convert_all::{merge_index, module_args, parallel};
use crate::cords::Cords;
use crate::exe::{CHARACTERS, Exe, character_file, character_name};
use crate::glb::{self, Glb};
use crate::kmd::{self, Atlas, corners};
use crate::math::{V3, Xf, add, euler, gl_inverse, gl_q, gl_v, sin_cos};
use crate::ps1::{Source, Vram, arc, at_, cut, lz, part, tail, tims, u32_};
use anyhow::{Context, Result, bail};
use ok_converter_common::io::{Ctx, Vfs, join, print_line};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const JOINTS: usize = 18;
/// The parent of each joint but the root (s16 [18] at 0x8009E8D8).
const PARENT: [usize; JOINTS] = [0, 0, 1, 1, 3, 4, 5, 1, 7, 8, 9, 0, 11, 12, 13, 11, 15, 16];
const JOINT_NAMES: [&str; JOINTS] = [
    "root",
    "torso",
    "head",
    "r_shoulder",
    "r_upper_arm",
    "r_forearm",
    "r_hand",
    "l_shoulder",
    "l_upper_arm",
    "l_forearm",
    "l_hand",
    "pelvis",
    "r_thigh",
    "r_shin",
    "r_foot",
    "l_thigh",
    "l_shin",
    "l_foot",
];
const SKELETON: u32 = 0x8009_e0f4; // per character 0x34 bytes: u32 joint offsets (s16 [18][3]), +6 s16 [18] < 0: no mesh
const JOINT_OBJECT: u32 = 0x8009_e0a4; // u32 [18]: the model's object on each joint
const LINK_OBJECT: usize = 15; // the model's object of a cord's link
const SHARED_MOVES: u32 = 0x8009_afe0; // the moves all characters have: 0xA7 records of 0x2C bytes
const SHARED_COUNT: u32 = 0xa7;
const SHARED_MOTIONS: u32 = 0x8001_e4dc; // u32 offsets, from here, of those moves' motions
const MOVE: usize = 0x2c;
const FPS: f32 = 60.0;

/// The parts of a character's file: u32 [0, 4, model, VAB header, VAB body, moves, -1] sizes in sectors, then the parts.
pub struct Archive<'a> {
    /// An arc: 0 the shadow's model, 1 the model, 2 the textures, 3 the hit spark's frames.
    pub model: Vec<&'a [u8]>,
    pub vh: &'a [u8],
    pub vb: &'a [u8],
    pub moves: &'a [u8],
}

impl<'a> Archive<'a> {
    pub fn parse(d: &'a [u8]) -> Result<Archive<'a>> {
        let mut o = 2048;
        let mut next = |k: usize| -> Result<&'a [u8]> {
            let size = at_(d, k * 4)? * 2048;
            let p = cut(d, o, size)?;
            o += size;
            Ok(p)
        };
        let (model, vh, vb) = (next(2)?, next(3)?, next(4)?);
        Ok(Archive { model: arc(model)?, vh, vb, moves: tail(d, o)? })
    }
}

/// A motion and the numbers of the moves that play it.
struct Motion<'a> {
    name: String,
    data: &'a [u8],
    moves: Vec<u32>,
}

/// Every motion once: the archive's, in the order its moves first play them, then the shared ones.
fn motions<'a>(bank: &'a [u8], exe: &'a Exe) -> Result<Vec<Motion<'a>>> {
    let records = tail(bank, at_(bank, 8)?)?;
    let mut own: BTreeMap<usize, (Vec<u32>, Option<u8>)> = BTreeMap::new();
    for i in 0..u32_(bank, 20)? {
        let r = cut(records, i as usize * MOVE, MOVE)?;
        let e = own.entry(at_(r, 0)?).or_default();
        e.0.push(i);
        // +0x20 the first frame that hits, +0x22 the joint that does; both 0 when nothing does
        if r[0x20] != 0 && r[0x22] != 0 {
            e.1.get_or_insert(r[0x22]);
        }
    }
    let table = exe.at(SHARED_MOTIONS)?;
    let mut shared: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
    for i in 0..SHARED_COUNT {
        let motion = exe.u32(SHARED_MOVES + i * MOVE as u32)? as usize;
        shared.entry(at_(table, motion * 4)?).or_default().push(i);
    }
    let mut out = Vec::new();
    for (o, (moves, limb)) in own {
        let kind = match (moves[0], limb) {
            (0, _) => "idle",
            (_, Some(4..=6)) => "right-arm",
            (_, Some(8..=10)) => "left-arm",
            (_, Some(12..=14)) => "right-leg",
            (_, Some(15..=17)) => "left-leg",
            (_, Some(_)) => "body-strike",
            _ => "move",
        };
        out.push(Motion { name: format!("{:03} {kind}", moves[0]), data: tail(bank, o)?, moves });
    }
    out.sort_by_key(|m| m.moves[0]);
    let own = out.len();
    for (o, moves) in shared {
        out.push(Motion { name: format!("shared {:03}", moves[0]), data: tail(table, o)?, moves });
    }
    out[own..].sort_by_key(|m| m.moves[0]);
    Ok(out)
}

/// A pose's joints, each in its parent's space.
fn local_pose(ch: &Pose, offsets: &[V3; JOINTS]) -> [Xf; JOINTS] {
    let angle = |v: i16| v as f32 * std::f32::consts::TAU / 65536.0;
    let mut out = std::array::from_fn(|j| {
        let [x, y, z] = [0, 1, 2].map(|k| angle(ch[3 + j * 3 + k]));
        Xf { m: euler(x, -y, -z), t: offsets[j] }
    });
    // The travel goes along the heading. The game turns the fighter half round here; without it they face +z.
    let (s, c) = sin_cos(angle(ch[0]));
    out[0].t = add(out[0].t, [ch[2] as f32 * s, -ch[1] as f32, -ch[2] as f32 * c]);
    out
}

fn world(local: &[Xf; JOINTS]) -> [Xf; JOINTS] {
    let mut w = *local;
    for j in 1..JOINTS {
        w[j] = w[PARENT[j]].then(&local[j]);
    }
    w
}

/// Neighbouring keys in one hemisphere, so that a player turns the short way between them.
fn continuous(q: impl Iterator<Item = [f32; 4]>) -> Vec<[f32; 4]> {
    let mut out: Vec<[f32; 4]> = Vec::new();
    for q in q {
        let flip = out.last().is_some_and(|p| (0..4).map(|i| p[i] * q[i]).sum::<f32>() < 0.0);
        out.push(if flip { q.map(|v| -v) } else { q });
    }
    out
}

struct Joint {
    name: String,
    local: Xf,
    world: Xf,
}

/// Character `id` from its archive `file` into `path`; its numbers for the index.
pub fn convert(exe: &Exe, id: usize, file: &[u8], out: &dyn Vfs, path: &str) -> Result<Value> {
    let ar = Archive::parse(file)?;
    let objects = kmd::parse(&lz(part(&ar.model, 1)?)?)?;
    let mut vram = Vram::default();
    for t in arc(part(&ar.model, 2)?)? {
        vram.load(&tims(t));
    }

    let row = SKELETON + id as u32 * 0x34;
    let table = exe.u32(row)?;
    let mut offsets = [[0.0; 3]; JOINTS];
    let mut parts: Vec<(usize, usize)> = Vec::new(); // (joint, object)
    for j in 0..JOINTS {
        let [x, y, z] = exe.v3(table + j as u32 * 6)?;
        offsets[j] = [x, y, -z];
        let object = exe.u32(JOINT_OBJECT + j as u32 * 4)? as usize;
        if exe.i16(row + 6 + j as u32 * 2)? >= 0 && object < objects.len() {
            parts.push((j, object));
        }
    }

    let motions = motions(ar.moves, exe)?;
    let mut clips = Vec::with_capacity(motions.len());
    for m in &motions {
        let local: Vec<_> = (0..anim::frames(m.data)).map(|f| local_pose(&anim::pose(m.data, f), &offsets)).collect();
        if local.is_empty() {
            bail!("the motion {} has no frames", m.name);
        }
        let world: Vec<_> = local.iter().map(world).collect();
        clips.push((m, local, world));
    }

    // The bind pose is the first frame of the idle stance.
    let (_, local, stance) = clips.first().context("the character has no motions")?;
    let mut joints: Vec<Joint> =
        (0..JOINTS).map(|j| Joint { name: JOINT_NAMES[j].into(), local: local[0][j], world: stance[0][j] }).collect();
    let mut cords = Cords::of(exe, id, JOINTS)?;
    if objects.len() <= LINK_OBJECT {
        cords.strands.clear();
    }
    for (i, c) in cords.strands.iter().enumerate() {
        for (k, &x) in cords.swing(c, &stance[..1]).iter().flatten().enumerate() {
            parts.push((joints.len(), LINK_OBJECT));
            joints.push(Joint { name: format!("cord{i}_{k}"), local: x, world: x });
        }
    }

    let name = character_name(id);
    let mut g = Glb::default();
    let atlas = Atlas::new(&vram, objects.iter().flat_map(|o| &o.faces));
    let material = g.material(&name, Some(&atlas.image))?;
    let (mut pos, mut uv, mut joint_of) = (Vec::new(), Vec::new(), Vec::new());
    for &(j, o) in &parts {
        for f in &objects[o].faces {
            for &c in corners(f) {
                pos.push(gl_v(joints[j].world.apply(objects[o].verts[f.idx[c]])));
                uv.push(atlas.uv(f, c));
                joint_of.push([j as u8, 0, 0, 0]);
            }
        }
    }
    let attributes = json!({
        "POSITION": g.floats(&pos),
        "TEXCOORD_0": g.floats(&uv),
        "JOINTS_0": g.bytes4(&joint_of, false),
        "WEIGHTS_0": g.bytes4(&vec![[255, 0, 0, 0]; pos.len()], true),
    });
    let primitives = json!([{"attributes": attributes, "material": material}]);
    let mesh = glb::add(&mut g.meshes, json!({"name": name, "primitives": primitives}));
    let bind = g.floats(&joints.iter().map(|j| gl_inverse(&j.world)).collect::<Vec<_>>());
    for (j, joint) in joints.iter().enumerate() {
        let mut node =
            json!({"name": joint.name, "translation": gl_v(joint.local.t), "rotation": gl_q(&joint.local.m)});
        let children: Vec<usize> = (1..JOINTS).filter(|&k| PARENT[k] == j).collect();
        if !children.is_empty() {
            node["children"] = json!(children);
        }
        g.nodes.push(node);
    }
    let body = glb::add(&mut g.nodes, json!({"name": format!("{name} mesh"), "mesh": mesh, "skin": 0}));
    // the cords' links are placed in the world, beside the root
    let children: Vec<usize> = std::iter::once(0).chain(JOINTS..joints.len()).chain([body]).collect();
    let top = glb::add(&mut g.nodes, json!({"name": name, "children": children}));
    let all: Vec<usize> = (0..joints.len()).collect();
    g.skins.push(json!({"joints": all, "inverseBindMatrices": bind, "skeleton": top}));
    g.roots.push(top);

    let mut times: BTreeMap<usize, usize> = BTreeMap::new();
    for (m, local, world) in &clips {
        let frames = local.len();
        // A motion stores every other frame and halves the way between: linear playback of those is exact.
        let keys: Vec<usize> = (0..frames).filter(|f| f % 2 == 0 || f + 1 == frames).collect();
        let time = *times
            .entry(frames)
            .or_insert_with(|| g.floats(&keys.iter().map(|&f| [f as f32 / FPS]).collect::<Vec<_>>()));
        let (mut samplers, mut channels) = (Vec::new(), Vec::new());
        let mut track = |node: usize, path: &str, values: usize| {
            channels.push(json!({"sampler": samplers.len(), "target": {"node": node, "path": path}}));
            samplers.push(json!({"input": time, "output": values}));
        };
        for j in 0..JOINTS {
            track(j, "rotation", g.quats(&continuous(keys.iter().map(|&f| gl_q(&local[f][j].m)))));
        }
        track(0, "translation", g.floats(&keys.iter().map(|&f| gl_v(local[f][0].t)).collect::<Vec<_>>()));
        let mut node = JOINTS;
        for c in &cords.strands {
            let links = cords.swing(c, world);
            for k in 0..c.links {
                track(node, "rotation", g.quats(&continuous(keys.iter().map(|&f| gl_q(&links[f][k].m)))));
                track(node, "translation", g.floats(&keys.iter().map(|&f| gl_v(links[f][k].t)).collect::<Vec<_>>()));
                node += 1;
            }
        }
        g.animations.push(json!({"name": m.name, "samplers": samplers, "channels": channels,
                                 "extras": {"frames": frames, "moves": m.moves}}));
    }
    g.write(out, path)?;
    Ok(json!({"motions": clips.len(), "triangles": pos.len() / 3, "joints": joints.len()}))
}

pub fn main(args: &[String]) -> Result<()> {
    let (jobs, src, out, only) = module_args(args, "export_characters DISC OUTDIR [id,...] [--jobs N]")?;
    run(&Ctx { out: &out, log: &print_line, jobs }, &src, "", only.as_deref())
}

/// The characters (`only` those ids) as t1_char_NN.glb in `dir` of the output, with index.json.
pub fn run(ctx: &Ctx, src: &Source, dir: &str, only: Option<&[usize]>) -> Result<()> {
    let mut files = src.files()?;
    let exe = Exe::read(&mut files)?;
    let mut archives = Vec::new();
    for id in only.map_or((0..CHARACTERS).collect(), <[usize]>::to_vec) {
        if id >= CHARACTERS {
            bail!("no character {id}: they are 0 to {}", CHARACTERS - 1);
        }
        archives.push((id, files.read(&character_file(id))?));
    }
    let index = parallel(ctx.jobs, &archives, |(id, data)| {
        let (file, name) = (format!("t1_char_{id:02}.glb"), character_name(*id));
        let n =
            convert(&exe, *id, data, ctx.out, &join(dir, &file)).with_context(|| format!("character {id}, {name}"))?;
        ctx.log(&format!("{file} {name} triangles {} motions {}", n["triangles"], n["motions"]));
        Ok(json!({"id": id, "name": name, "file": file, "motions": n["motions"], "triangles": n["triangles"],
                  "joints": n["joints"]}))
    })?;
    merge_index(ctx.out, &join(dir, "index.json"), index)
}
