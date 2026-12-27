//! A fighter's file (`UNIT/<NAME><costume>.DAT`) as models.

use crate::archive::{Table, lz};
use crate::disc::Game;
use crate::motion::{Curves, Rig};
use crate::pack::{Writer, model};
use crate::skeleton::Skeleton;
use crate::texture::{Tim, Vram, words};
use crate::tmd::{Object, Part, Scene, parse};
use anyhow::{Context, Result};
use serde_json::{Value, json};

/// In the game's order.
pub const NAMES: [&str; 11] =
    ["ZERO", "TAU", "WILD3", "IO", "EOS", "CYGNUS", "DRACO", "NEREID", "ZULU", "XTAL", "NECO"];

pub fn convert(game: &mut Game, curves: &Curves, out: &mut Writer, name: &str, costume: u8) -> Result<Value> {
    let file = game.read(&format!("UNIT/{name}{costume}.DAT"))?;
    let s = Table::parse(&file)?;
    let mut vram = Vram::with([&Tim::packed(s.get(16)?).context("the texture")?]);
    // eight sets of colours, 256 each: the first is the costume's own
    let colours = words(&lz(s.get(19)?).context("the colours")?);
    vram.put(0, 480, 256, colours.get(..256).context("the colours are cut short")?);
    let skeleton = |i: usize| Skeleton::parse(s.get(i)?).with_context(|| format!("skeleton {i}"));
    let rig = Rig { skeletons: [skeleton(4)?, skeleton(5)?, skeleton(6)?], curves };
    let [main, ..] = &rig.skeletons;
    let id = format!("{}_{costume}", name.to_lowercase());

    let objects = parse(s.get(7)?)?;
    let mut models = vec![body(out, &vram, main, &objects, &id, "Model + motions", Some((&rig, s.get(3)?)))?];
    let used = |i: usize| rig.skeletons.iter().flat_map(|s| s.bones()).any(|b| b.object == i);
    let spare = objects.iter().enumerate().filter(|(i, o)| !used(*i) && !o.vertices.is_empty());
    let spare: Vec<&Object> = spare.map(|(_, o)| o).collect();
    if !spare.is_empty() {
        let mut scene = Scene::new(&vram);
        scene.lay_out("part", &spare)?;
        models.push(model(out, "fighters", &format!("{id}_parts"), "Spare parts", scene.glb)?);
    }
    for (section, suffix, label) in [(15, "translucent", "Translucent model"), (8, "shadow", "Shadow model")] {
        models.push(body(out, &vram, main, &parse(s.get(section)?)?, &format!("{id}_{suffix}"), label, None)?);
    }
    Ok(json!({"name": name, "costume": costume, "models": models}))
}

/// The objects its bones carry as one skinned mesh, with the motions of a bank.
fn body(
    out: &mut Writer,
    vram: &Vram,
    skeleton: &Skeleton,
    objects: &[Object],
    id: &str,
    label: &str,
    motions: Option<(&Rig, &[u8])>,
) -> Result<Value> {
    let mut scene = Scene::new(vram);
    let (skin, first) = skeleton.skin(&mut scene.glb)?;
    let mut parts = Vec::new();
    for (i, b) in skeleton.bones().iter().enumerate() {
        if let Some(object) = objects.get(b.object) {
            parts.push(Part { object, offset: b.rest.map(|c| c as i32), joint: Some(u8::try_from(i)?) });
        }
    }
    let mesh = scene.mesh(id, &parts, &[])?;
    scene.glb.root(json!({"name": id, "mesh": mesh, "skin": skin}));
    if let Some((rig, bank)) = motions {
        rig.animate(&mut scene.glb, bank, first)?;
    }
    model(out, "fighters", id, label, scene.glb)
}
