//! glTF 2.0 binary files.

use crate::texture::png;
use anyhow::{Context, Result};
use serde_json::{Value, json};

/// PS1 units to glTF's: a fighter is about 3 units tall.
const SCALE: f32 = 1.0 / 256.0;

/// A PS1 position in glTF's axes: the console's Y points down and its Z away, a half turn around X.
pub fn position([x, y, z]: [f32; 3]) -> [f32; 3] {
    [x * SCALE, -y * SCALE, -z * SCALE]
}

/// The console runs a fight at 30 ticks a second.
pub fn seconds(tick: usize) -> f32 {
    tick as f32 / 30.0
}

#[derive(Default)]
pub struct Glb {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    images: Vec<Value>,
    textures: Vec<Value>,
    materials: Vec<Value>,
    meshes: Vec<Value>,
    nodes: Vec<Value>,
    skins: Vec<Value>,
    animations: Vec<Value>,
    roots: Vec<usize>,
    pub triangles: usize,
}

/// Appends and returns the new item's index.
fn push(list: &mut Vec<Value>, v: Value) -> usize {
    list.push(v);
    list.len() - 1
}

/// Sets a field of a JSON object.
pub(crate) fn set(object: &mut Value, key: &str, v: Value) {
    if let Some(o) = object.as_object_mut() {
        o.insert(key.into(), v);
    }
}

fn le<const N: usize>(v: &[[f32; N]]) -> Vec<u8> {
    v.as_flattened().iter().flat_map(|f| f.to_le_bytes()).collect()
}

impl Glb {
    fn view(&mut self, data: &[u8]) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let v = json!({"buffer": 0, "byteOffset": self.bin.len(), "byteLength": data.len()});
        self.bin.extend_from_slice(data);
        push(&mut self.views, v)
    }

    fn accessor(&mut self, data: &[u8], count: usize, component: u32, kind: &str) -> Value {
        json!({"bufferView": self.view(data), "componentType": component, "count": count, "type": kind})
    }

    fn vectors<const N: usize>(&mut self, v: &[[f32; N]], kind: &str) -> usize {
        let a = self.accessor(&le(v), v.len(), 5126, kind);
        push(&mut self.accessors, a)
    }

    pub fn vec2(&mut self, v: &[[f32; 2]]) -> usize {
        self.vectors(v, "VEC2")
    }

    pub fn vec3(&mut self, v: &[[f32; 3]]) -> usize {
        self.vectors(v, "VEC3")
    }

    pub fn mat4(&mut self, v: &[[f32; 16]]) -> usize {
        self.vectors(v, "MAT4")
    }

    pub fn scalars(&mut self, v: &[f32]) -> usize {
        self.vectors(v.as_chunks::<1>().0, "SCALAR")
    }

    fn bounded<const N: usize>(&mut self, v: &[[f32; N]], kind: &str) -> usize {
        let fold = |f: fn(f32, f32) -> f32| {
            v.iter().copied().reduce(|a, b| {
                let mut b = b.into_iter();
                a.map(|x| b.next().map_or(x, |y| f(x, y)))
            })
        };
        let mut a = self.accessor(&le(v), v.len(), 5126, kind);
        // Signed zeros compare equal with f32::min/max, so the chosen sign can depend
        // on the target. Use a total order to keep the JSON and pack fingerprint stable.
        let min = fold(|a, b| if a.total_cmp(&b).is_lt() { a } else { b });
        let max = fold(|a, b| if a.total_cmp(&b).is_gt() { a } else { b });
        if let (Some(min), Some(max)) = (min, max) {
            set(&mut a, "min", json!(min.as_slice()));
            set(&mut a, "max", json!(max.as_slice()));
        }
        push(&mut self.accessors, a)
    }

    /// Vertex positions, with the bounds glTF asks for.
    pub fn positions(&mut self, v: &[[f32; 3]]) -> usize {
        self.bounded(v, "VEC3")
    }

    /// The times of an animation's keys, in seconds.
    pub fn times(&mut self, v: &[f32]) -> usize {
        self.bounded(v.as_chunks::<1>().0, "SCALAR")
    }

    /// Rotations, as normalized 16-bit numbers.
    pub fn rotations(&mut self, v: &[[f32; 4]]) -> usize {
        let one = |f: &f32| ((f * 32767.0).round() as i16).to_le_bytes();
        let data: Vec<u8> = v.as_flattened().iter().flat_map(one).collect();
        let mut a = self.accessor(&data, v.len(), 5122, "VEC4");
        set(&mut a, "normalized", json!(true));
        push(&mut self.accessors, a)
    }

    /// Four bytes a vertex: joint numbers, or fractions (colours, weights) when `normalized`.
    pub fn bytes4(&mut self, v: &[[u8; 4]], normalized: bool) -> usize {
        let mut a = self.accessor(v.as_flattened(), v.len(), 5121, "VEC4");
        if normalized {
            set(&mut a, "normalized", json!(true));
        }
        push(&mut self.accessors, a)
    }

    pub fn indices(&mut self, v: &[u16]) -> usize {
        let data: Vec<u8> = v.iter().flat_map(|i| i.to_le_bytes()).collect();
        let a = self.accessor(&data, v.len(), 5123, "SCALAR");
        push(&mut self.accessors, a)
    }

    pub fn texture(&mut self, name: &str, width: usize, height: usize, rgba: &[u8]) -> Result<usize> {
        let view = self.view(&png(width, height, rgba)?);
        let source = push(&mut self.images, json!({"name": name, "mimeType": "image/png", "bufferView": view}));
        Ok(push(&mut self.textures, json!({"sampler": 0, "source": source})))
    }

    pub fn material(&mut self, v: Value) -> usize {
        push(&mut self.materials, v)
    }

    pub fn mesh(&mut self, v: Value) -> usize {
        push(&mut self.meshes, v)
    }

    pub fn skin(&mut self, v: Value) -> usize {
        push(&mut self.skins, v)
    }

    /// The index the next node will have.
    pub fn next_node(&self) -> usize {
        self.nodes.len()
    }

    pub fn node(&mut self, v: Value) -> usize {
        push(&mut self.nodes, v)
    }

    /// A node of the scene itself.
    pub fn root(&mut self, v: Value) -> usize {
        let i = self.node(v);
        self.roots.push(i);
        i
    }

    pub fn clips(&self) -> usize {
        self.animations.len()
    }

    /// Adds an animation, unless it moves nothing.
    pub fn animation(&mut self, name: &str, a: Animation) {
        if !a.channels.is_empty() {
            self.animations.push(json!({"name": name, "samplers": a.samplers, "channels": a.channels}));
        }
    }

    pub fn finish(mut self) -> Result<Vec<u8>> {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let mut doc = json!({
            "asset": {"version": "2.0", "generator": "ok_zero_divide_converter"},
            "extensionsUsed": ["KHR_materials_unlit"],
            "scene": 0,
            "scenes": [{"nodes": self.roots}],
            "buffers": [{"byteLength": self.bin.len()}],
        });
        if !self.textures.is_empty() {
            set(&mut doc, "samplers", json!([{"magFilter": 9728, "minFilter": 9728}])); // nearest, as the console draws
        }
        let lists = [
            ("bufferViews", self.views),
            ("accessors", self.accessors),
            ("images", self.images),
            ("textures", self.textures),
            ("materials", self.materials),
            ("meshes", self.meshes),
            ("nodes", self.nodes),
            ("skins", self.skins),
            ("animations", self.animations),
        ];
        // (glTF has no empty lists)
        for (key, list) in lists.into_iter().filter(|(_, l)| !l.is_empty()) {
            set(&mut doc, key, Value::Array(list));
        }
        let mut text = serde_json::to_vec(&doc)?;
        text.resize(text.len().next_multiple_of(4), b' ');
        let size = u32::try_from(12 + 8 + text.len() + 8 + self.bin.len()).context("a model over 4 GB")?;
        let mut out = Vec::with_capacity(size as usize);
        out.extend(b"glTF\x02\0\0\0");
        out.extend(size.to_le_bytes());
        for (kind, chunk) in [(b"JSON", &text), (b"BIN\0", &self.bin)] {
            out.extend((chunk.len() as u32).to_le_bytes());
            out.extend(kind);
            out.extend(chunk);
        }
        Ok(out)
    }
}

/// An animation being put together: which node's property follows which keys.
#[derive(Default)]
pub struct Animation {
    samplers: Vec<Value>,
    channels: Vec<Value>,
}

impl Animation {
    /// `times` and `values` are accessors; `path` is glTF's (`rotation`, `translation`, `weights`).
    pub fn track(&mut self, times: usize, values: usize, node: usize, path: &str) {
        let sampler = push(&mut self.samplers, json!({"input": times, "output": values}));
        self.channels.push(json!({"sampler": sampler, "target": {"node": node, "path": path}}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morph_bounds_order_signed_zeros() {
        let mut g = Glb::default();
        let i = g.positions(&[[0.0, -0.0, 1.0], [-0.0, 0.0, -1.0]]);
        let bounds = g.accessors.get(i).map(Value::to_string).unwrap_or_default();
        assert!(bounds.contains(r#""min":[-0.0,-0.0,-1.0]"#), "{bounds}");
        assert!(bounds.contains(r#""max":[0.0,0.0,1.0]"#), "{bounds}");
    }
}
