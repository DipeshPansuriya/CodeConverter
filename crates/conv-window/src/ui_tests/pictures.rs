//! Pictures of the screens, drawn by a small painter from egui's own triangles,
//! so that no window is opened. Not the GPU's work, but close to it. Run with
//! `CONV_PICTURES=<folder> cargo test -p conv-window pictures -- --ignored`.

use std::collections::HashMap;
use std::path::Path;

use egui::epaint::{ImageData, Primitive, Vertex};
use egui::{Color32, ColorImage, TextureId, pos2};

#[derive(Default)]
pub struct Textures(HashMap<TextureId, ColorImage>);

impl Textures {
    pub fn take(&mut self, out: &mut egui::FullOutput) {
        let mut delta = std::mem::take(&mut out.textures_delta);
        for (id, changes) in &delta.set {
            for change in changes {
                let ImageData::Color(image) = &change.image;
                match change.pos {
                    None => {
                        self.0.insert(*id, image.as_ref().clone());
                    }
                    Some([x, y]) => {
                        let Some(whole) = self.0.get_mut(id) else {
                            continue;
                        };
                        let [w, h] = image.resolution();
                        for row in 0..h {
                            let to = (y + row) * whole.resolution()[0] + x;
                            whole.pixels_mut()[to..to + w]
                                .copy_from_slice(&image.pixels()[row * w..(row + 1) * w]);
                        }
                    }
                }
            }
        }
        delta.clear();
    }

    fn sample(&self, id: TextureId, u: f32, v: f32) -> [f32; 4] {
        let Some(image) = self.0.get(&id) else {
            return [1.0; 4];
        };
        let [w, h] = image.resolution();
        let x = ((u * w as f32) as usize).min(w - 1);
        let y = ((v * h as f32) as usize).min(h - 1);
        channels(image.pixels()[y * w + x])
    }

    fn triangle(&self, canvas: &mut Canvas, clip: egui::Rect, id: TextureId, v: [Vertex; 3]) {
        let edge = |a: egui::Pos2, b: egui::Pos2, p: egui::Pos2| {
            (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
        };
        let area = edge(v[0].pos, v[1].pos, v[2].pos);
        if area == 0.0 {
            return;
        }
        let bounds = egui::Rect::from_points(&[v[0].pos, v[1].pos, v[2].pos]).intersect(clip);
        for y in bounds.min.y.max(0.0) as usize..(bounds.max.y.ceil() as usize).min(canvas.size[1])
        {
            for x in
                bounds.min.x.max(0.0) as usize..(bounds.max.x.ceil() as usize).min(canvas.size[0])
            {
                let p = pos2(x as f32 + 0.5, y as f32 + 0.5);
                if !clip.contains(p) {
                    continue;
                }
                let w = [
                    edge(v[1].pos, v[2].pos, p) / area,
                    edge(v[2].pos, v[0].pos, p) / area,
                    edge(v[0].pos, v[1].pos, p) / area,
                ];
                if w.iter().any(|w| *w < -1e-4) {
                    continue;
                }
                let mix = |get: &dyn Fn(&Vertex) -> f32| {
                    w[0] * get(&v[0]) + w[1] * get(&v[1]) + w[2] * get(&v[2])
                };
                let tex = self.sample(id, mix(&|v| v.uv.x), mix(&|v| v.uv.y));
                let mut src = [0.0; 4];
                for (c, src) in src.iter_mut().enumerate() {
                    *src = mix(&|v| channels(v.color)[c]) * tex[c];
                }
                let pixel = &mut canvas.pixels[y * canvas.size[0] + x];
                for c in 0..3 {
                    pixel[c] = src[c] + pixel[c] * (1.0 - src[3]);
                }
            }
        }
    }
}

fn channels(c: Color32) -> [f32; 4] {
    c.to_array().map(|c| f32::from(c) / 255.0)
}

struct Canvas {
    size: [usize; 2],
    pixels: Vec<[f32; 3]>,
}

impl Canvas {
    /// A 24-bit bitmap.
    fn bmp(&self) -> Vec<u8> {
        let [width, height] = self.size;
        let row = (width * 3).div_ceil(4) * 4;
        let size = 54 + row * height;
        let mut out = Vec::with_capacity(size);
        out.extend(b"BM");
        let word = |out: &mut Vec<u8>, v: usize| out.extend((v as u32).to_le_bytes());
        for v in [size, 0, 54, 40, width, height] {
            word(&mut out, v);
        }
        out.extend([1, 0, 24, 0]);
        for v in [0, row * height, 2835, 2835, 0, 0] {
            word(&mut out, v);
        }
        for line in (0..height).rev() {
            let start = out.len();
            for p in &self.pixels[line * width..(line + 1) * width] {
                out.extend([p[2], p[1], p[0]].map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8));
            }
            out.resize(start + row, 0);
        }
        out
    }
}

impl super::Seen {
    /// Saves what the last frame drew, at twice the size for sharp text.
    fn save(&mut self, to: &Path) {
        let out = self.last.take().expect("a frame");
        let size = [self.size[0] as usize, self.size[1] as usize];
        let mut canvas = Canvas {
            size,
            pixels: vec![[0.0; 3]; size[0] * size[1]],
        };
        for shape in self.context.tessellate(out.shapes, out.pixels_per_point) {
            let Primitive::Mesh(mesh) = shape.primitive else {
                continue;
            };
            for t in mesh.indices.as_chunks::<3>().0 {
                let v = [0, 1, 2].map(|i| mesh.vertices[t[i] as usize]);
                self.textures
                    .triangle(&mut canvas, shape.clip_rect, mesh.texture_id, v);
            }
        }
        std::fs::write(to, canvas.bmp()).expect("the picture is written");
    }
}

mod screens;
