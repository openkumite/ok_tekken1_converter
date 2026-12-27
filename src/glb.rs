//! A minimal glTF 2.0 binary writer: unlit materials, nearest-neighbour textures.

use crate::ps1::Image;
use anyhow::Result;
use ok_converter_common::io::Vfs;
use serde_json::{Value, json};

/// The document's lists; `add` into them gives the index the others refer to.
#[derive(Default)]
pub struct Glb {
    pub nodes: Vec<Value>,
    pub meshes: Vec<Value>,
    pub skins: Vec<Value>,
    pub materials: Vec<Value>,
    pub animations: Vec<Value>,
    /// The scene's nodes.
    pub roots: Vec<usize>,
    images: Vec<Value>,
    textures: Vec<Value>,
    accessors: Vec<Value>,
    views: Vec<Value>,
    bin: Vec<u8>,
}

pub fn add(list: &mut Vec<Value>, v: Value) -> usize {
    list.push(v);
    list.len() - 1
}

impl Glb {
    fn view(&mut self, bytes: &[u8]) -> usize {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let v = json!({"buffer": 0, "byteOffset": self.bin.len(), "byteLength": bytes.len()});
        self.bin.extend_from_slice(bytes);
        add(&mut self.views, v)
    }

    pub fn floats<const N: usize>(&mut self, d: &[[f32; N]]) -> usize {
        let view = self.view(&d.iter().flatten().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>());
        let fold = |f: fn(f32, f32) -> f32| -> Vec<f32> {
            (0..N).map(|c| d.iter().map(|v| v[c]).reduce(f).unwrap_or(0.0)).collect()
        };
        let typ = ["SCALAR", "VEC2", "VEC3", "VEC4", "MAT4"][N.min(5) - 1];
        let a = json!({"bufferView": view, "componentType": 5126, "count": d.len(), "type": typ,
                       "min": fold(f32::min), "max": fold(f32::max)});
        add(&mut self.accessors, a)
    }

    /// Quaternions as normalized s16.
    pub fn quats(&mut self, d: &[[f32; 4]]) -> usize {
        let s16 = |v: &f32| ((v * 32767.0).round() as i16).to_le_bytes();
        let view = self.view(&d.iter().flatten().flat_map(s16).collect::<Vec<_>>());
        let a =
            json!({"bufferView": view, "componentType": 5122, "normalized": true, "count": d.len(), "type": "VEC4"});
        add(&mut self.accessors, a)
    }

    pub fn bytes4(&mut self, d: &[[u8; 4]], normalized: bool) -> usize {
        let view = self.view(d.as_flattened());
        let a = json!({"bufferView": view, "componentType": 5121, "normalized": normalized, "count": d.len(),
                       "type": "VEC4"});
        add(&mut self.accessors, a)
    }

    pub fn material(&mut self, name: &str, image: Option<&Image>) -> Result<usize> {
        let mut pbr = json!({"metallicFactor": 0, "roughnessFactor": 1});
        if let Some(im) = image {
            let view = self.view(&im.png()?);
            let img = add(&mut self.images, json!({"name": name, "mimeType": "image/png", "bufferView": view}));
            pbr["baseColorTexture"] = json!({"index": add(&mut self.textures, json!({"sampler": 0, "source": img}))});
        }
        let mode = if image.is_some() { "MASK" } else { "OPAQUE" };
        let m = json!({"name": name, "pbrMetallicRoughness": pbr, "alphaMode": mode,
                       "extensions": {"KHR_materials_unlit": {}}});
        Ok(add(&mut self.materials, m))
    }

    pub fn write(mut self, out: &dyn Vfs, path: &str) -> Result<()> {
        self.bin.resize(self.bin.len().next_multiple_of(4), 0);
        let mut doc = json!({
            "asset": {"version": "2.0", "generator": "ok_tekken1_converter"},
            "extensionsUsed": ["KHR_materials_unlit"],
            "scene": 0,
            "scenes": [{"nodes": self.roots}],
            "samplers": [{"magFilter": 9728, "minFilter": 9728, "wrapS": 33071, "wrapT": 33071}],
            "buffers": [{"byteLength": self.bin.len()}],
        });
        // glTF has no empty lists
        for (key, list) in [
            ("nodes", self.nodes),
            ("meshes", self.meshes),
            ("skins", self.skins),
            ("materials", self.materials),
            ("animations", self.animations),
            ("images", self.images),
            ("textures", self.textures),
            ("accessors", self.accessors),
            ("bufferViews", self.views),
        ] {
            if !list.is_empty() {
                doc[key] = Value::Array(list);
            }
        }
        let mut js = serde_json::to_vec(&doc)?;
        js.resize(js.len().next_multiple_of(4), b' ');
        let mut file = b"glTF\x02\0\0\0".to_vec();
        file.extend((28 + js.len() as u32 + self.bin.len() as u32).to_le_bytes());
        for (tag, chunk) in [(b"JSON", &js), (b"BIN\0", &self.bin)] {
            file.extend((chunk.len() as u32).to_le_bytes());
            file.extend(tag);
            file.extend(chunk);
        }
        out.write(path, &file)
    }
}
