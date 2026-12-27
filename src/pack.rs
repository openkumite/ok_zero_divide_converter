//! The pack made from the player's disc:
//!
//! ```text
//! manifest.json      {"pack": "zd", "format", "source", "fingerprint", and a list for each part}, written last
//! fighters/<id>.glb  a costume's models: the body with its skeleton and motions, the translucent and shadow bodies,
//!                    the parts no skeleton uses
//! arenas/<id>.glb    an arena with its props' animation
//! models/<id>.glb    models of the menus and the bonus game
//! images/<name>.png  a picture, one file for each of its palettes
//! sounds/<name>.flac
//! music/<name>.flac
//! ```
//!
//! The manifest's lists: `fighters` [{name, costume, models}], `arenas` and `models` [model], `images` [{name, group,
//! files, width, height}], `sounds` and `music` [{file, group, seconds}]; a model is {id, label, file, bytes,
//! triangles, clips}. The fingerprint (FNV-1a 64 of every file's path and bytes, in the manifest's order) names the
//! conversion.

use crate::disc::Game;
use crate::gltf::Glb;
use crate::motion::Curves;
use crate::texture::{Tim, find_tims};
use crate::{arena, extras, fighter};
use anyhow::{Context, Result, anyhow, ensure};
use ok_converter_common::io::{Ctx, DiscFile, Vfs};
use serde_json::{Map, Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};

pub const KIND: &str = "zd";
/// The pack's layout and content version: raised when a pack made before has to be made again.
pub const FORMAT: i64 = 1;
/// The parts of a pack, as the manifest and its folders name them.
pub const PARTS: [&str; 6] = ["fighters", "arenas", "models", "images", "sounds", "music"];

/// Whether `fs` holds a finished pack of this game (of any format).
pub fn is_pack(fs: &dyn Vfs) -> bool {
    let manifest = fs.read("manifest.json").ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    manifest.is_some_and(|m| m.get("pack").is_some_and(|p| p == KIND))
}

/// A piece of the conversion that needs no other.
enum Job {
    Music(usize, u8),
    Fighter(&'static str, u8),
    Arena(usize),
    Models,
    Sounds,
    Pictures(String),
}

impl Job {
    fn part(&self) -> &'static str {
        match self {
            Job::Music(..) => "music",
            Job::Fighter(..) => "fighters",
            Job::Arena(_) => "arenas",
            Job::Models => "models",
            Job::Sounds => "sounds",
            Job::Pictures(_) => "images",
        }
    }

    fn name(&self) -> String {
        match self {
            Job::Music(bank, channel) => format!("music {bank}, channel {channel}"),
            Job::Fighter(name, costume) => format!("{name} {costume}"),
            Job::Arena(n) => format!("arena {n}"),
            Job::Models | Job::Sounds => self.part().into(),
            Job::Pictures(path) => format!("pictures of {path}"),
        }
    }

    fn run(&self, game: &mut Game, shared: &Shared, out: &mut Writer) -> Result<Vec<Value>> {
        match self {
            Job::Music(bank, channel) => Ok(vec![extras::music(game, out, *bank, *channel)?]),
            Job::Fighter(name, costume) => Ok(vec![fighter::convert(game, &shared.curves, out, name, *costume)?]),
            Job::Arena(n) => Ok(vec![arena::convert(game, &shared.system, out, *n)?]),
            Job::Models => extras::models(game, out),
            Job::Sounds => extras::sounds(game, out),
            Job::Pictures(path) => extras::pictures(game, out, path),
        }
    }
}

/// What several jobs read.
struct Shared {
    curves: Curves,
    system: Vec<Tim>,
}

/// Writes a job's files.
pub struct Writer<'a> {
    out: &'a dyn Vfs,
    /// each file's hash, its path's first
    files: Vec<u64>,
}

impl Writer<'_> {
    pub fn save(&mut self, path: &str, data: &[u8]) -> Result<()> {
        self.files.push(fnv(fnv(FNV, path.as_bytes()), data));
        self.out.write(path, data)
    }
}

/// Writes a model; returns what the manifest says of it.
pub(crate) fn model(out: &mut Writer, folder: &str, id: &str, label: &str, glb: Glb) -> Result<Value> {
    let (triangles, clips, file) = (glb.triangles, glb.clips(), format!("{folder}/{id}.glb"));
    let data = glb.finish()?;
    out.save(&file, &data)?;
    Ok(json!({"id": id, "label": label, "file": file, "bytes": data.len(), "triangles": triangles, "clips": clips}))
}

/// Converts the disc (its data track `src`) into a pack in `ctx.out`, emptied first: all of its parts, or those named
/// in `only` (of [`PARTS`]). Returns the manifest. The output does not depend on `ctx.jobs`; with 1 no thread is
/// started.
pub fn convert(ctx: &Ctx, src: &dyn DiscFile, only: &[&str]) -> Result<Value> {
    if let Some(name) = only.iter().find(|n| !PARTS.contains(n)) {
        return Err(anyhow!("a pack has no part {name:?} (it has {})", PARTS.join(", ")));
    }
    let mut game = Game::open(src)?;
    let shared = Shared {
        curves: Curves::parse(&game.read("ZERO.EXE")?)?,
        system: find_tims(&game.read("SYS/SYSTIM.DAT")?, "").into_iter().map(|(_, t)| t).collect(),
    };
    let wanted = |part: &str| only.is_empty() || only.contains(&part);
    let mut todo = Vec::new();
    // the music first: its jobs are the longest
    if wanted("music") && src.whole_sectors() {
        for (bank, stream) in extras::STREAMS.iter().enumerate() {
            todo.extend(game.channels(stream)?.into_iter().map(|c| Job::Music(bank, c)));
        }
    } else if wanted("music") {
        ctx.log("warning: this image keeps no XA sound (an .iso): the pack will have no music");
    }
    todo.extend(fighter::NAMES.iter().flat_map(|n| [Job::Fighter(n, 1), Job::Fighter(n, 2)]));
    todo.extend((1..=arena::COUNT).map(Job::Arena));
    todo.extend([Job::Models, Job::Sounds]);
    let mut paths: Vec<&str> = game.files().filter(|p| extras::has_pictures(p)).collect();
    paths.sort();
    todo.extend(paths.into_iter().map(|p| Job::Pictures(p.into())));
    todo.retain(|j| wanted(j.part()));
    ctx.log(&format!("[zd] {}: {} jobs", src.name(), todo.len()));
    ctx.out.remove_all("")?;

    let next = AtomicUsize::new(0);
    let work = || -> Result<Vec<Done>> {
        let mut game = Game::open(src)?;
        let mut done = Vec::new();
        loop {
            let number = next.fetch_add(1, Ordering::Relaxed);
            let Some(job) = todo.get(number) else { return Ok(done) };
            let mut out = Writer { out: ctx.out, files: Vec::new() };
            let items = job.run(&mut game, &shared, &mut out).with_context(|| job.name())?;
            done.push(Done { number, part: job.part(), items, files: out.files });
            ctx.log(&format!("[zd] {} ({} of {})", job.name(), number + 1, todo.len()));
        }
    };
    let mut done = if ctx.jobs <= 1 {
        work()?
    } else {
        std::thread::scope(|s| {
            let jobs: Vec<_> = (0..ctx.jobs.min(todo.len())).map(|_| s.spawn(work)).collect();
            let joined = jobs.into_iter().map(|j| j.join().map_err(|_| anyhow!("a conversion thread panicked"))?);
            joined.collect::<Result<Vec<_>>>()
        })?
        .into_iter()
        .flatten()
        .collect()
    };
    done.sort_by_key(|d| d.number);
    ensure!(done.len() == todo.len(), "some of the conversion was not done");

    let hash = done.iter().flat_map(|d| &d.files).fold(FNV, |h, f| fnv(h, &f.to_le_bytes()));
    let mut manifest = Map::new();
    manifest.insert("pack".into(), json!(KIND));
    manifest.insert("format".into(), json!(FORMAT));
    manifest.insert("source".into(), json!("SLUS-00183"));
    manifest.insert("fingerprint".into(), json!(format!("{hash:016x}")));
    for part in PARTS {
        let items = done.iter().filter(|d| d.part == part).flat_map(|d| d.items.iter().cloned());
        let items: Vec<Value> = items.collect();
        ctx.log(&format!("[zd] {part}: {}", items.len()));
        manifest.insert(part.into(), items.into());
    }
    let manifest = Value::Object(manifest);
    ctx.out.write("manifest.json", &serde_json::to_vec(&manifest)?)?;
    Ok(manifest)
}

/// What a job became.
struct Done {
    number: usize,
    part: &'static str,
    items: Vec<Value>,
    files: Vec<u64>,
}

const FNV: u64 = 0xcbf2_9ce4_8422_2325;

fn fnv(hash: u64, b: &[u8]) -> u64 {
    b.iter().fold(hash, |h, &c| (h ^ u64::from(c)).wrapping_mul(0x0100_0000_01b3))
}
