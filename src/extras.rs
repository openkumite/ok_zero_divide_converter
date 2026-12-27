//! The rest of the disc: the models of the menus and the bonus game, the pictures and the sounds.

use crate::archive::{Table, lz};
use crate::audio;
use crate::disc::Game;
use crate::pack::{Writer, model};
use crate::skeleton::Skeleton;
use crate::texture::{Tim, Vram, find_tims, png};
use crate::tmd::{Object, Part, Scene, parse};
use anyhow::{Context, Result};
use ok_converter_common::psx;
use serde_json::{Value, json};

/// The fighters of the select screen, in its file's order.
const SELECT: [&str; 8] = ["ZERO", "TAU", "WILD3", "NEREID", "IO", "EOS", "CYGNUS", "DRACO"];

fn textures(packed: &[&[u8]]) -> Result<Vram> {
    Ok(Vram::with(&packed.iter().map(|b| Tim::packed(b)).collect::<Result<Vec<_>>>()?))
}

/// Objects where they stand: at their bones, or all at the origin.
fn assemble(vram: &Vram, objects: &[Object], skeleton: Option<&Skeleton>) -> Result<crate::gltf::Glb> {
    let mut scene = Scene::new(vram);
    for (i, o) in objects.iter().enumerate() {
        let bone = skeleton.and_then(|s| s.bones().iter().find(|b| b.object == i));
        let name = format!("object_{i}");
        let mesh = scene.mesh(&name, &[Part::from(o)], &[])?;
        let at = crate::gltf::position(bone.map_or([0.0; 3], |b| b.rest.map(|c| c as f32)));
        scene.glb.root(json!({"name": name, "mesh": mesh, "translation": at}));
    }
    Ok(scene.glb)
}

fn spread(vram: &Vram, objects: &[Object]) -> Result<crate::gltf::Glb> {
    let mut scene = Scene::new(vram);
    scene.lay_out("object", &objects.iter().collect::<Vec<_>>())?;
    Ok(scene.glb)
}

pub fn models(game: &mut Game, out: &mut Writer) -> Result<Vec<Value>> {
    let mut list = Vec::new();
    let mut save = |id: &str, label: &str, glb| -> Result<()> {
        list.push(model(out, "models", id, label, glb)?);
        Ok(())
    };
    let file = game.read("SYS/SELECT.DAT")?;
    let s = Table::parse(Table::parse(&file)?.get(10)?)?;
    for (i, name) in SELECT.iter().enumerate() {
        let (skeleton, vram) = (Skeleton::parse(s.get(i * 3)?)?, textures(&[s.get(i * 3 + 1)?])?);
        let glb = assemble(&vram, &parse(&lz(s.get(i * 3 + 2)?)?)?, Some(&skeleton))?;
        save(&format!("select_{}", name.to_lowercase()), &format!("{name} select-screen bust"), glb)?;
    }
    let file = game.read("SYS/POINT.DAT")?;
    let s = Table::parse(&file)?;
    save("bonus_logo", "Bonus game logo", assemble(&textures(&[s.get(2)?])?, &parse(s.get(3)?)?, None)?)?;
    let s = Table::parse(s.get(7)?)?;
    save("bonus_ships", "Bonus game models", spread(&textures(&[s.get(2)?])?, &parse(s.get(0)?)?)?)?;
    let file = game.read("SYS/ENTRY.DAT")?;
    let s = Table::parse(&file)?;
    let vram = textures(&[s.get(1)?, s.get(7)?, s.get(9)?])?;
    save("name_entry_letters", "Name entry letters", spread(&vram, &parse(&lz(s.get(0)?)?)?)?)?;
    save("name_entry_panel", "Name entry panel", assemble(&vram, &parse(s.get(8)?)?, None)?)?;
    let file = game.read("SYS/SYSALL.DAT")?;
    for (i, b) in Table::parse(Table::parse(&file)?.get(1)?)?.iter().enumerate() {
        save(&format!("system_{i}"), &format!("System model {i}"), assemble(&Vram::default(), &parse(b)?, None)?)?;
    }
    Ok(list)
}

/// Whether a file of the disc may hold pictures.
pub fn has_pictures(path: &str) -> bool {
    [".DAT", ".CMP", ".TIM"].iter().any(|e| path.ends_with(e))
}

/// The pictures of a file of the disc.
pub fn pictures(game: &mut Game, out: &mut Writer, path: &str) -> Result<Vec<Value>> {
    let file = game.read(path)?;
    let (folder, name) = path.split_once('/').unwrap_or(("", path));
    let stem = name.split('.').next().unwrap_or(name).to_lowercase();
    let group = match folder {
        "DNM" => "Artwork",
        "UNIT" => "Fighter textures",
        "STAGE" => "Arena textures",
        _ => "Interface and menus",
    };
    let mut list = Vec::new();
    for (name, t) in find_tims(&file, &stem) {
        list.push(picture(out, group, &name, t.width(), t.height, &t.pictures())?);
    }
    if stem == "xtaled" || stem == "zulued" {
        // the endings' text: LZ streams of 4-bit grey pixels, 256 to a row, with no header
        let texts = Table::parse(Table::parse(&file)?.get(0)?)?;
        for (i, d) in texts.iter().enumerate().filter_map(|(i, b)| Some((i, lz(b).ok()?))) {
            if matches!(d.len(), 4096 | 16384) {
                let grey = |v: u8| [v * 17, v * 17, v * 17, 255];
                let px: Vec<u8> = d.iter().flat_map(|b| [b & 15, b >> 4]).flat_map(grey).collect();
                list.push(picture(out, "Ending credits", &format!("{stem}_text_{i:02}"), 256, d.len() / 128, &[px])?);
            }
        }
    }
    Ok(list)
}

/// Writes a picture, one file for each of its palettes.
fn picture(out: &mut Writer, group: &str, name: &str, width: usize, height: usize, all: &[Vec<u8>]) -> Result<Value> {
    let mut files = Vec::new();
    for (i, px) in all.iter().enumerate() {
        let palette = if all.len() > 1 { format!("_pal{i:02}") } else { String::new() };
        let file = format!("images/{name}{palette}.png");
        out.save(&file, &png(width, height, px).with_context(|| name.to_string())?)?;
        files.push(file);
    }
    Ok(json!({"name": name, "group": group, "files": files, "width": width, "height": height}))
}

fn sound(out: &mut Writer, file: String, group: &str, pcm: &psx::Pcm) -> Result<Value> {
    out.save(&file, &psx::flac(pcm).with_context(|| file.clone())?)?;
    let seconds = pcm.samples.len() as f64 / f64::from(pcm.channels) / f64::from(pcm.rate);
    Ok(json!({"file": file, "group": group, "seconds": (seconds * 100.0).round() / 100.0}))
}

pub fn sounds(game: &mut Game, out: &mut Writer) -> Result<Vec<Value>> {
    let mut list = Vec::new();
    for (path, name, group) in [("SYS/SYS_SE.DAT", "effect", "Effects"), ("SYS/DJ2000.DAT", "voice", "Announcer")] {
        let file = game.read(path)?;
        let s = Table::parse(&file)?;
        for (i, pcm) in audio::vab(s.get(2)?, s.get(3)?).context(path)?.iter().enumerate() {
            list.push(sound(out, format!("sounds/{name}_{i:02}.flac"), group, pcm)?);
        }
    }
    Ok(list)
}

/// The music streams, each of several tracks.
pub const STREAMS: [&str; 4] = ["ZEROBGM0.STR", "ZEROBGM1.STR", "ZEROBGM2.STR", "ZEROBGM3.STR"];

/// A track: one channel of the stream `ZEROBGM<bank>.STR`.
pub fn music(game: &mut Game, out: &mut Writer, bank: usize, channel: u8) -> Result<Value> {
    let stream = STREAMS.get(bank).context("no such stream")?;
    let pcm = psx::decode_xa(&game.stream(stream, channel)?)?;
    sound(out, format!("music/bgm{bank}_{channel:02}.flac"), "Music", &pcm)
}
