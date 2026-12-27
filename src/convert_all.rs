//! Convert a Tekken disc (USA, SLUS-00006) for the viewer.
//!
//! usage: t1_convert "Tekken (USA).cue" [OUTDIR] [characters,stages,media] [--jobs N]
//!
//!   OUTDIR/characters/  the 35 character archives as glTF (export_characters)
//!   OUTDIR/stages/      the 11 arenas as glTF (export_stages)
//!   OUTDIR/media/       sounds, music, movies, pictures, hit effects, letters (export_media)
//! OUTDIR defaults to assets_t1/ in the current folder (viewer/ links to it).

use crate::ps1::Source;
use crate::{export_characters, export_media, export_stages};
use anyhow::{Context, Result, anyhow, bail};
use ok_converter_common::io::{Ctx, StdFs, Vfs, jobs_from, print_line};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The parts of a conversion, each a folder of the output.
pub const PARTS: [&str; 3] = ["characters", "stages", "media"];

pub fn main(args: &[String]) -> Result<()> {
    let (jobs, args) = take_jobs(args);
    let Some(src) = args.first() else { bail!("usage: t1_convert DISC [OUTDIR] [characters,stages,media] [--jobs N]") };
    let out = args.get(1).map_or("assets_t1", String::as_str);
    let what: Vec<&str> = args.get(2).map_or(PARTS.to_vec(), |s| s.split(',').collect());
    if let Some(w) = what.iter().find(|w| !PARTS.contains(w)) {
        bail!("no part {w:?}: the parts are {}", PARTS.join(", "));
    }
    let ctx = Ctx { out: &StdFs(out.into()), log: &print_line, jobs };
    run(&ctx, &Source::open(src)?, &what)
}

/// The parts `what` (of [`PARTS`]) in their folders of the output.
pub fn run(ctx: &Ctx, src: &Source, what: &[&str]) -> Result<()> {
    for part in PARTS.into_iter().filter(|p| what.contains(p)) {
        ctx.log(&format!("== {part}"));
        match part {
            "characters" => export_characters::run(ctx, src, part, None)?,
            "stages" => export_stages::run(ctx, src, part, None)?,
            _ => export_media::run(ctx, src, part, &export_media::PARTS)?,
        }
    }
    Ok(())
}

/// `f` of every item on `jobs` threads (1: inline), the results in the items' order; an error ends it.
pub fn parallel<T: Sync, R: Send>(jobs: usize, items: &[T], f: impl Fn(&T) -> Result<R> + Sync) -> Result<Vec<R>> {
    if jobs <= 1 {
        return items.iter().map(f).collect();
    }
    let (next, done) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let work = || {
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(i) else { break };
            let r = f(item);
            if r.is_err() {
                next.store(items.len(), Ordering::Relaxed);
            }
            if let Ok(mut d) = done.lock() {
                d.push((i, r));
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 0..jobs.min(items.len()) {
            s.spawn(work);
        }
    });
    let mut done = done.into_inner().map_err(|_| anyhow!("a worker failed"))?;
    done.sort_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

/// `entries` into the list at `path`, over those of the same `id` an earlier run left there.
pub fn merge_index(out: &dyn Vfs, path: &str, entries: Vec<Value>) -> Result<()> {
    let mut all: BTreeMap<u64, Value> = BTreeMap::new();
    let old = if out.exists(path) { read_json(out, path)? } else { Value::Null };
    for e in old.as_array().cloned().unwrap_or_default().into_iter().chain(entries) {
        all.insert(e["id"].as_u64().with_context(|| format!("an entry of {path} without an id"))?, e);
    }
    write_json(out, path, &all.into_values().collect())
}

pub fn read_json(out: &dyn Vfs, path: &str) -> Result<Value> {
    serde_json::from_slice(&out.read(path)?).with_context(|| format!("{path} is not the JSON expected"))
}

pub fn write_json(out: &dyn Vfs, path: &str, v: &Value) -> Result<()> {
    out.write(path, &serde_json::to_vec_pretty(v)?)
}

/// `--jobs N` of a command line (ok_converter_common::io::jobs_from) and the arguments without it.
pub fn take_jobs(args: &[String]) -> (usize, Vec<String>) {
    let mut rest = args.to_vec();
    if let Some(k) = rest.iter().position(|a| a == "--jobs") {
        rest.drain(k..(k + 2).min(rest.len()));
    }
    (jobs_from(args), rest)
}

/// The command line `DISC OUTDIR [number,...] [--jobs N]` of one module.
pub fn module_args(args: &[String], usage: &str) -> Result<(usize, Source, StdFs, Option<Vec<usize>>)> {
    let (jobs, args) = take_jobs(args);
    let [src, out, rest @ ..] = &args[..] else { bail!("usage: t1_convert {usage}") };
    let number = |v: &str| v.trim().parse().with_context(|| format!("bad number {v}"));
    let only = rest.first().map(|s| s.split(',').map(number).collect::<Result<_>>()).transpose()?;
    Ok((jobs, Source::open(src)?, StdFs(out.into()), only))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The results keep the items' order whatever the number of threads; one error is the whole's.
    #[test]
    fn parallel_keeps_the_order() {
        let items: Vec<usize> = (0..100).collect();
        for jobs in [1, 7] {
            assert_eq!(parallel(jobs, &items, |i| Ok(i * 2)).unwrap()[..3], [0, 2, 4]);
            assert!(parallel(jobs, &items, |&i| if i == 50 { bail!("no") } else { Ok(i) }).is_err());
        }
    }
}
