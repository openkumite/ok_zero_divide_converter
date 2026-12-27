//! Sony TMD models, made into glTF meshes with the textures they find in video memory.

use crate::gltf::{Glb, position, set};
use crate::texture::Vram;
use crate::{bytes, u16_at, u32_at, vec3_at, zip3};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

pub struct Object {
    pub vertices: Vec<[i16; 3]>,
    normals: Vec<[i16; 3]>,
    faces: Vec<Face>,
}

struct Face {
    look: Look,
    /// three or four, in the console's Z order
    corners: Vec<Corner>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Corner {
    vertex: usize,
    normal: Option<usize>,
    uv: [u8; 2],
    rgb: [u8; 3],
}

/// What makes a material of its own.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Look {
    /// the texture page and the palette
    texture: Option<(u16, u16)>,
    blend: bool,
    double: bool,
    lit: bool,
}

/// The model's objects.
pub fn parse(b: &[u8]) -> Result<Vec<Object>> {
    ensure!(u32_at(b, 0)? == 0x41, "not a TMD model");
    (0..u32_at(b, 8)?).map(|i| object(b, 12 + i * 28).with_context(|| format!("object {i}"))).collect()
}

fn object(b: &[u8], at: usize) -> Result<Object> {
    let field = |i: usize| u32_at(b, at + i * 4);
    let vectors = |from: usize, n: usize| (0..n).map(|i| vec3_at(b, 12 + from + i * 8)).collect::<Result<_>>();
    let mut packet = 12 + field(4)?;
    let mut faces = Vec::new();
    for _ in 0..field(5)? {
        let [_, words, flag, mode] = crate::array(b, packet)?;
        let body = bytes(b, packet + 4, usize::from(words) * 4)?;
        // (lines and sprites, other modes, do not occur on this disc)
        if mode >> 5 == 1 {
            faces.push(face(body, flag, mode)?);
        }
        packet += 4 + body.len();
    }
    Ok(Object { vertices: vectors(field(0)?, field(1)?)?, normals: vectors(field(2)?, field(3)?)?, faces })
}

fn face(b: &[u8], flag: u8, mode: u8) -> Result<Face> {
    let [gouraud, quad, textured, blend] = [16, 8, 4, 2].map(|bit| mode & bit != 0);
    let lit = flag & 1 == 0;
    let n = if quad { 4 } else { 3 };
    let mut at = 0;
    let mut uvs = Vec::new();
    let mut texture = None;
    if textured {
        texture = Some((u16_at(b, 6)? & 0x1ff, u16_at(b, 2)?));
        uvs = (0..n).map(|i| crate::array(b, i * 4)).collect::<Result<Vec<[u8; 2]>>>()?;
        at += n * 4;
    }
    let mut colours = vec![[128; 3]];
    if !textured || !lit {
        // unlit smooth faces (or flag bit 2) have a colour a corner, the others one
        let count = if (gouraud && !lit) || flag & 4 != 0 { n } else { 1 };
        colours = (0..count).map(|i| crate::array(b, at + i * 4)).collect::<Result<_>>()?;
        at += count * 4;
    }
    let mut next = || {
        at += 2;
        u16_at(b, at - 2).map(usize::from)
    };
    let mut normal = None;
    let mut corners = Vec::with_capacity(n);
    for i in 0..n {
        if lit && (gouraud || i == 0) {
            normal = Some(next()?);
        }
        let rgb = colours.get(i).or(colours.first()).copied().unwrap_or_default();
        corners.push(Corner { vertex: next()?, normal, uv: uvs.get(i).copied().unwrap_or_default(), rgb });
    }
    Ok(Face { look: Look { texture, blend, double: flag & 2 != 0, lit }, corners })
}

/// An object placed in a mesh: its offset in PS1 units, and the joint it follows.
pub struct Part<'a> {
    pub object: &'a Object,
    pub offset: [i32; 3],
    pub joint: Option<u8>,
}

impl<'a> From<&'a Object> for Part<'a> {
    fn from(object: &'a Object) -> Part<'a> {
        Part { object, offset: [0; 3], joint: None }
    }
}

/// A step of a vertex animation: the vertices it moves, and how far.
pub type Morph = HashMap<usize, [i16; 3]>;

/// The vertices and indices of one material.
#[derive(Default)]
struct Primitive {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    colours: Vec<[u8; 4]>,
    joints: Vec<[u8; 4]>,
    /// the TMD's vertex each one came from, for the morphs
    sources: Vec<usize>,
    indices: Vec<u16>,
    known: HashMap<(usize, Corner), u16>,
}

impl Primitive {
    /// The index of a corner's vertex, added when it is new.
    fn vertex(&mut self, number: usize, part: &Part, c: Corner) -> Result<u16> {
        if let Some(&i) = self.known.get(&(number, c)) {
            return Ok(i);
        }
        let index = u16::try_from(self.positions.len()).context("over 65536 vertices of one material")?;
        let vertex = part.object.vertices.get(c.vertex).context("a face names a vertex outside its object")?;
        self.positions.push(position(zip3(*vertex, part.offset, |v, o| (f64::from(v) + f64::from(o)) as f32)));
        let normal = match c.normal {
            Some(n) => *part.object.normals.get(n).context("a face names a normal outside its object")?,
            None => [0, -1, 0],
        };
        let [x, y, z] = normal.map(f32::from);
        let length = (x * x + y * y + z * z).sqrt();
        self.normals.push(if length > 0.0 { [x / length, -y / length, -z / length] } else { [0.0, 1.0, 0.0] });
        self.uvs.push(c.uv.map(|c| (f32::from(c) + 0.5) / 256.0));
        self.colours.push([0, 0, 0, 255]); // (its colour depends on the material: `Scene::mesh`)
        self.joints.push([part.joint.unwrap_or(0), 0, 0, 0]);
        self.sources.push(c.vertex);
        self.known.insert((number, c), index);
        Ok(index)
    }
}

/// glTF's vertex colours are linear; the console multiplies in gamma space, 128 being 1 on a texture.
fn colour(rgb: [u8; 3], textured: bool) -> [u8; 4] {
    let full = if textured { 128.0 } else { 255.0 };
    let [r, g, b] = rgb.map(|v| (libm::powf((f32::from(v) / full).min(1.0), 2.2) * 255.0).round() as u8);
    [r, g, b, 255]
}

/// A glTF file whose meshes share the materials made from one video memory.
pub struct Scene<'a> {
    pub glb: Glb,
    vram: &'a Vram,
    materials: BTreeMap<Look, usize>,
}

impl<'a> Scene<'a> {
    pub fn new(vram: &'a Vram) -> Scene<'a> {
        Scene { glb: Glb::default(), vram, materials: BTreeMap::new() }
    }

    fn material(&mut self, look: Look) -> Result<usize> {
        if let Some(&i) = self.materials.get(&look) {
            return Ok(i);
        }
        let mut alpha = if look.blend { "BLEND" } else { "OPAQUE" };
        let mut pbr = json!({"metallicFactor": 0.0, "roughnessFactor": 1.0});
        let mut name = "colour".to_string();
        if let Some((page, clut)) = look.texture {
            name = format!("page{:02}_{}bpp_clut{clut:04x}", page & 31, 4 << (page >> 7 & 3));
            let px = self.vram.page(page, clut, look.blend);
            let has = |a: u8| px.as_chunks().0.iter().any(|&[_, _, _, alpha]| alpha == a);
            if look.blend && !has(128) {
                alpha = "OPAQUE";
            }
            if alpha == "OPAQUE" && has(0) {
                alpha = "MASK";
            }
            set(&mut pbr, "baseColorTexture", json!({"index": self.glb.texture(&name, 256, 256, &px)?}));
        } else if look.blend {
            set(&mut pbr, "baseColorFactor", json!([1.0, 1.0, 1.0, 0.5]));
        }
        let mut m = json!({"name": name, "pbrMetallicRoughness": pbr, "alphaMode": alpha});
        if look.double {
            set(&mut m, "doubleSided", json!(true));
        }
        if !look.lit {
            set(&mut m, "extensions", json!({"KHR_materials_unlit": {}}));
        }
        let i = self.glb.material(m);
        self.materials.insert(look, i);
        Ok(i)
    }

    /// One mesh of all the parts; `morphs` move the first part's vertices. Returns its index.
    pub fn mesh(&mut self, name: &str, parts: &[Part], morphs: &[Morph]) -> Result<usize> {
        let mut primitives: BTreeMap<Look, Primitive> = BTreeMap::new();
        for (number, part) in parts.iter().enumerate() {
            for face in &part.object.faces {
                let p = primitives.entry(face.look).or_default();
                let mut index = |c: &Corner| {
                    let i = p.vertex(number, part, *c)?;
                    if let Some(to) = p.colours.get_mut(usize::from(i)) {
                        *to = colour(c.rgb, face.look.texture.is_some());
                    }
                    Ok(i)
                };
                let corners = face.corners.iter().map(&mut index).collect::<Result<Vec<u16>>>()?;
                // the console's front faces turn clockwise, glTF's counter-clockwise
                if let [a, b, c, rest @ ..] = corners.as_slice() {
                    p.indices.extend([a, c, b]);
                    rest.iter().for_each(|d| p.indices.extend([b, c, d]));
                }
            }
        }
        let skinned = parts.iter().any(|p| p.joint.is_some());
        let mut list = Vec::new();
        for (look, p) in primitives {
            self.glb.triangles += p.indices.len() / 3;
            let mut a = json!({
                "POSITION": self.glb.positions(&p.positions),
                "COLOR_0": self.glb.bytes4(&p.colours, true),
            });
            if look.lit {
                set(&mut a, "NORMAL", json!(self.glb.vec3(&p.normals)));
            }
            if look.texture.is_some() {
                set(&mut a, "TEXCOORD_0", json!(self.glb.vec2(&p.uvs)));
            }
            if skinned {
                set(&mut a, "JOINTS_0", json!(self.glb.bytes4(&p.joints, false)));
                set(&mut a, "WEIGHTS_0", json!(self.glb.bytes4(&vec![[255, 0, 0, 0]; p.positions.len()], true)));
            }
            let indices = self.glb.indices(&p.indices);
            let mut primitive = json!({"attributes": a, "indices": indices, "material": self.material(look)?});
            if !morphs.is_empty() {
                let moved = |m: &Morph, v: &usize| m.get(v).map_or([0.0; 3], |d| position(d.map(f32::from)));
                let targets = morphs.iter().map(|m| p.sources.iter().map(|v| moved(m, v)).collect::<Vec<_>>());
                let targets: Vec<Value> = targets.map(|t| json!({"POSITION": self.glb.positions(&t)})).collect();
                set(&mut primitive, "targets", json!(targets));
            }
            list.push(primitive);
        }
        let mut mesh = json!({"name": name, "primitives": list});
        if !morphs.is_empty() {
            set(&mut mesh, "weights", json!(vec![0.0; morphs.len()]));
        }
        Ok(self.glb.mesh(mesh))
    }

    /// Loose objects side by side on a grid.
    pub fn lay_out(&mut self, name: &str, objects: &[&Object]) -> Result<()> {
        let size = |o: &&Object| o.vertices.as_flattened().iter().map(|c| c.unsigned_abs()).max();
        let cell = f32::from(objects.iter().filter_map(size).max().unwrap_or(0)) * 2.2;
        let columns = (1..).find(|c| c * c >= objects.len()).unwrap_or(1);
        for (i, object) in objects.iter().enumerate() {
            let name = format!("{name}_{i}");
            let mesh = self.mesh(&name, &[Part::from(*object)], &[])?;
            let at = position([(i % columns) as f32 * cell, (i / columns) as f32 * cell, 0.0]);
            self.glb.root(json!({"name": name, "mesh": mesh, "translation": at}));
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    /// One object: a flat, lit, untextured quad.
    fn quad() -> Vec<u8> {
        let mut b = [0x41u32, 0, 1, 28 + 20, 4, 28 + 20 + 32, 1, 28, 1, 0].map(u32::to_le_bytes).concat();
        b.extend([5, 4, 0, 0x28, 255, 0, 0, 0x28]);
        b.extend([0u16, 0, 1, 2, 3, 0].iter().flat_map(|v| v.to_le_bytes()));
        for [x, y, z] in [[0i16, 0, 0], [256, 0, 0], [0, 256, 0], [256, 256, 0], [0, 0, -4096]] {
            b.extend([x, y, z, 0].iter().flat_map(|v| v.to_le_bytes()));
        }
        b
    }

    #[test]
    fn a_quad() {
        let b = quad();
        let o = parse(&b).unwrap();
        let vram = Vram::default();
        let mut s = Scene::new(&vram);
        s.mesh("quad", &[Part::from(&o[0])], &[]).unwrap();
        assert_eq!(s.glb.triangles, 2);
        let glb = s.glb.finish().unwrap();
        assert_eq!(glb.len(), u32_at(&glb, 8).unwrap());
        // (the last two bytes are a normal's padding)
        for n in 0..b.len() - 2 {
            assert!(parse(&b[..n]).is_err(), "{n}");
        }
    }

    #[test]
    fn a_face_outside_its_object_is_an_error() {
        let mut b = quad();
        b[12 + 28 + 8 + 2] = 9; // the first corner's vertex
        let vram = Vram::default();
        assert!(Scene::new(&vram).mesh("quad", &[Part::from(&parse(&b).unwrap()[0])], &[]).is_err());
    }
}
