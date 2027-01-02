//! An arena's file (`STAGE/STAGE<number>.DAT`) as one model: the ring, the props with their animation, the backdrop.

use crate::archive::{Table, lz};
use crate::disc::Game;
use crate::gltf::{Animation, Glb, position, seconds};
use crate::pack::{Writer, model};
use crate::skeleton::{euler, rotation, same_side};
use crate::texture::{Tim, Vram};
use crate::tmd::{Morph, Part, Scene, parse};
use crate::{i32_at, u32_at, vec3_at, zip3};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::f32::consts::TAU;

pub const COUNT: usize = 10;

/// 4096 ticks bring every whole rotation speed back to its start.
const LOOP: i32 = 4096;

/// `system` are the pictures the game keeps in video memory during a fight.
pub fn convert(game: &mut Game, system: &[Tim], out: &mut Writer, number: usize) -> Result<Value> {
    let file = game.read(&format!("STAGE/STAGE{number:02}.DAT"))?;
    let s = Table::parse(&file)?;
    let own: Vec<Tim> = (19..25).filter_map(|i| s.used(i)).filter_map(|b| Tim::packed(b).ok()).collect();
    let mut vram = Vram::with(system.iter().chain(&own));
    if number == 10 {
        // the game copies this sheet of 4x4 video tiles onto the cubes' page, then shuffles the tiles as it runs
        let tiles = Tim::packed(s.get(23)?)?;
        vram.put(640, 256, tiles.words, &tiles.data);
        vram.put(0, 490, 256, &tiles.clut.context("the tiles have no palette")?.colours);
    }
    let mut scene = Scene::new(&vram);
    let mut motion = Animation::default();

    if let Some(ring) = s.used(6) {
        let ring = parse(ring)?;
        let mesh = scene.mesh("ring", &[Part::from(ring.first().context("an empty ring")?)], &[])?;
        scene.glb.root(json!({"name": "ring", "mesh": mesh}));
    }
    let mut props = s.get(11)?.to_vec();
    // vertices and their animation for the first prop
    let morphs = s.used(14).map(|b| read_morphs(&Table::parse(b)?, 0, 2, &mut props)).transpose()?.unwrap_or_default();
    let props = parse(&props)?;
    let mut meshes = HashMap::new();
    let places = s.get(10)?;
    for i in 0..u32_at(places, 4)? {
        let at = 8 + i * 84;
        let object = u32_at(places, at + 4)?;
        let three = |field: usize| -> Result<[i32; 3]> {
            let v = |k: usize| i32_at(places, at + (field + k) * 4);
            Ok([v(0)?, v(1)?, v(2)?])
        };
        let (flags, place, turn, speed) = (i32_at(places, at)?, three(3)?, three(6)?, three(18)?);
        let morphs = if object == 0 { morphs.as_slice() } else { &[] };
        let mesh = match meshes.get(&object) {
            Some(&m) => m,
            None => {
                let part = Part::from(props.get(object).with_context(|| format!("no prop {object}"))?);
                let m = scene.mesh(&format!("prop_{object}"), &[part], morphs)?;
                meshes.insert(object, m);
                m
            }
        };
        let node = scene.glb.root(json!({
            "name": format!("prop_{i}"),
            "mesh": mesh,
            "translation": position(place.map(|c| c as f32)),
            "rotation": rotation(euler(turn)),
        }));
        morph(&mut scene.glb, &mut motion, node, morphs.len());
        spin(&mut scene.glb, &mut motion, node, flags, turn, speed);
    }
    match number {
        2 => flyer(&mut scene, &mut motion, s.get(15)?)?,
        6 => secret(&mut scene, s.get(17)?)?,
        10 => grid(&mut scene.glb),
        _ => {}
    }
    if let Some(sky) = s.used(0) {
        backdrop(&mut scene.glb, &vram, sky)?;
    }
    scene.glb.animation("arena_loop", motion);
    model(out, "arenas", &format!("arena_{number:02}"), &format!("Arena {number:02}"), scene.glb)
}

/// A vertex animation: section `vertices` replaces those of the model's first object, the sections from `first` are
/// its steps. A step adds to the ones before it, and all of them add up to nothing: the cycle closes.
fn read_morphs(t: &Table, vertices: usize, first: usize, model: &mut [u8]) -> Result<Vec<Morph>> {
    let v = lz(t.get(vertices)?)?;
    let at = 12 + u32_at(model, 12)?;
    let to = model.get_mut(at..).and_then(|m| m.get_mut(..v.len())).context("more vertices than the model has")?;
    to.copy_from_slice(&v);
    let step = |b: &[u8]| {
        let (from, count) = (u32_at(b, 8)?, u32_at(b, 12)?);
        (0..count).map(|i| Ok((from + i, vec3_at(b, 16 + i * 8)?))).collect()
    };
    t.iter().skip(first).map(step).collect()
}

/// Each morph fades in over 32 ticks and stays until the cycle starts again.
fn morph(g: &mut Glb, motion: &mut Animation, node: usize, count: usize) {
    if count == 0 {
        return;
    }
    let ticks = (0..=LOOP as usize).step_by(4);
    let weight = |tick: usize, k: usize| {
        let x = ((tick % (count * 32)) as f32 / 32.0 - k as f32).clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    let weights: Vec<f32> = ticks.clone().flat_map(|t| (0..count).map(move |k| weight(t, k))).collect();
    let times = g.times(&ticks.map(seconds).collect::<Vec<_>>());
    let weights = g.scalars(&weights);
    motion.track(times, weights, node, "weights");
}

/// A prop's turning, stepped as the game does it: `speed` a tick, and a sway by a sine every fourth tick on the axes
/// of bits 4 to 6 (its pace in the bits above).
fn spin(g: &mut Glb, motion: &mut Animation, node: usize, flags: i32, start: [i32; 3], speed: [i32; 3]) {
    if flags & 1 == 0 || (speed == [0; 3] && flags & 0x70 == 0) {
        return;
    }
    let sway = |tick: i32, [bit, shift]: [i32; 2]| {
        if flags & bit == 0 || tick & 3 != 0 {
            return 0;
        }
        let angle = f64::from((flags >> shift & 0x78) * tick) * std::f64::consts::TAU / 4096.0;
        (libm::sin(angle) * 4096.0) as i32 / 2048
    };
    // a key at least every sixteenth of a turn
    let fastest = speed.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0).max(8);
    let step = (256 / fastest).max(1) as usize;
    let (mut turn, mut turns, mut times) = (start, Vec::new(), Vec::new());
    for tick in 0..=LOOP {
        if (tick as usize).is_multiple_of(step) {
            turns.push(rotation(euler(turn)));
            times.push(seconds(tick as usize));
        }
        turn = zip3(turn, speed, i32::wrapping_add);
        turn = zip3(turn, [[16, 5], [32, 9], [64, 13]], |t, axis| t.wrapping_add(sway(tick, axis)));
    }
    same_side(&mut turns);
    let (times, turns) = (g.times(&times), g.rotations(&turns));
    motion.track(times, turns, node, "rotation");
}

/// The creature that circles arena 2: a flapping body with a second model turning in it. Placed by eye.
fn flyer(scene: &mut Scene, motion: &mut Animation, b: &[u8]) -> Result<()> {
    let t = Table::parse(b)?;
    let mut body = t.get(0)?.to_vec();
    let morphs = read_morphs(&t, 2, 4, &mut body)?;
    let (body, core) = (parse(&body)?, parse(t.get(1)?)?);
    let body = scene.mesh("flyer", &[Part::from(body.first().context("no body")?)], &morphs)?;
    let core = scene.mesh("flyer_core", &[Part::from(core.first().context("no core")?)], &[])?;
    let core = scene.glb.node(json!({"name": "flyer_core", "mesh": core, "translation": position([0.0, -256.0, 0.0])}));
    let place = position([0.0, -2500.0, 8000.0]);
    let node = scene.glb.root(json!({"name": "flyer", "mesh": body, "translation": place, "children": [core]}));
    morph(&mut scene.glb, motion, node, morphs.len());
    spin(&mut scene.glb, motion, core, 1, [0; 3], [-11, -22, -11]);
    Ok(())
}

/// The object the game shows high above arena 6 once everything is unlocked. Placed by eye.
fn secret(scene: &mut Scene, b: &[u8]) -> Result<()> {
    let objects = parse(b)?;
    let mesh = scene.mesh("secret", &[Part::from(objects.first().context("no object")?)], &[])?;
    scene.glb.root(json!({
        "name": "secret",
        "mesh": mesh,
        "translation": position([0.0, -7500.0, 0.0]),
        "rotation": rotation(euler([1024, 0, 0])),
    }));
    Ok(())
}

/// Arena 10's ring: 13x13 cells of green lines, which the game draws without a model.
fn grid(g: &mut Glb) {
    /// Measured in the running game: less than half of any other ring.
    const HALF: f32 = 1365.0;
    let spot = |i: u8| HALF - f32::from(i) * (HALF * 2.0 / 13.0);
    // a piece for each cell, as each end has its own brightness
    let lines = (0..14)
        .flat_map(|i| (0..13).map(move |k| [i, k, k + 1].map(spot)))
        .flat_map(|[at, from, to]| [[at, 0.0, from], [at, 0.0, to], [from, 0.0, at], [to, 0.0, at]].map(position));
    let lines: Vec<[f32; 3]> = lines.collect();
    let indices: Vec<u16> = (0..).take(lines.len()).collect();
    let material = g.material(json!({
        "name": "grid",
        "extensions": {"KHR_materials_unlit": {}},
        "pbrMetallicRoughness": {"metallicFactor": 0.0, "baseColorFactor": [0.0, 0.745, 0.014, 1.0]},
    }));
    let (lines, indices) = (g.positions(&lines), g.indices(&indices));
    let primitive = json!({"mode": 1, "attributes": {"POSITION": lines}, "indices": indices, "material": material});
    let mesh = g.mesh(json!({"name": "grid", "primitives": [primitive]}));
    g.root(json!({"name": "grid", "mesh": mesh}));
}

/// The picture the game scrolls behind the arena, on a cylinder. Seen from the ring through the game's lens, 240 lines
/// from 256 lines away, a pixel is as large as the screen's, and the heights fit the game's in arenas 1, 6 and 8.
fn backdrop(g: &mut Glb, vram: &Vram, b: &[u8]) -> Result<()> {
    const RADIUS: f32 = 200.0;
    const PIXEL: f32 = RADIUS / 256.0;
    /// Around: the nearest to the screen's pixels that closes.
    const TURN: f32 = 3072.0;
    const SIDES: u16 = 64;
    let kind = u32_at(b, 0)?;
    let [offset, rows]: [f32; 2] = [i32_at(b, 4)? as f32, i32_at(b, 8)? as f32];
    let page = vram.page(0x1a | (kind as u16 & 1) << 7, 0x7a80, false);
    let (width, height, px, rows) = match kind & 0xf0 {
        // a panorama of 512x128 kept as two halves, one above the other
        0x20 => {
            let (left, right) = page.split_at(page.len() / 2);
            let rows = left.chunks(1024).zip(right.chunks(1024));
            (512, 128, rows.flat_map(|(l, r)| [l, r].concat()).collect(), 128.0)
        }
        0x40 => (256, 256, page, rows),
        _ => (256, 256, page, 256.0),
    };
    let top = (offset - 31.0) * PIXEL;
    let (mut positions, mut uvs, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..=SIDES {
        let part = f32::from(i) / f32::from(SIDES);
        let (sin, cos) = libm::sincosf(part * TAU);
        for (y, v) in [(top, 0.0), (top - rows * PIXEL, 1.0)] {
            positions.push([sin * RADIUS, y, -cos * RADIUS]);
            uvs.push([part * TURN / width as f32, v]);
        }
        if i < SIDES {
            indices.extend([0, 1, 2, 2, 1, 3].map(|k| i * 2 + k));
        }
    }
    let texture = g.texture("sky", width, height, &px)?;
    let material = g.material(json!({
        "name": "sky",
        "doubleSided": true,
        "alphaMode": "MASK",
        "extensions": {"KHR_materials_unlit": {}},
        "pbrMetallicRoughness": {"metallicFactor": 0.0, "baseColorTexture": {"index": texture}},
    }));
    let attributes = json!({"POSITION": g.positions(&positions), "TEXCOORD_0": g.vec2(&uvs)});
    g.triangles += indices.len() / 3;
    let primitive = json!({"attributes": attributes, "indices": g.indices(&indices), "material": material});
    let mesh = g.mesh(json!({"name": "sky", "primitives": [primitive]}));
    g.root(json!({"name": "sky", "mesh": mesh}));
    Ok(())
}
