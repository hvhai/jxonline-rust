//! Generic loader for the original UI `.ini` files (`Ui/ui3/*.ini`).
//! Each section is an element: Left/Top/Width/Height, Image=*.spr, and for
//! buttons Up/Down/Over frame numbers (CheckBox=1 toggles).

use std::collections::HashMap;

use bevy::prelude::*;

use crate::files::{full_frame_image, Files};

pub const W: f32 = 800.0;
pub const H: f32 = 600.0;

#[derive(Clone, Copy, Default, Debug)]
pub struct Rect4 {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect4 {
    pub fn contains(&self, p: Vec2) -> bool {
        p.x >= self.x && p.x <= self.x + self.w && p.y >= self.y && p.y <= self.y + self.h
    }
}

pub struct Section {
    pub name: String,
    pub keys: HashMap<String, String>,
}

impl Section {
    pub fn num(&self, k: &str) -> Option<f32> {
        self.keys.get(&k.to_ascii_lowercase())?.split(',').next()?.trim().parse().ok()
    }
    pub fn str(&self, k: &str) -> Option<&str> {
        self.keys.get(&k.to_ascii_lowercase()).map(|s| s.as_str())
    }
    pub fn rect(&self) -> Rect4 {
        Rect4 {
            x: self.num("left").unwrap_or(0.0),
            y: self.num("top").unwrap_or(0.0),
            w: self.num("width").unwrap_or(0.0),
            h: self.num("height").unwrap_or(0.0),
        }
    }
    pub fn color(&self, k: &str) -> Option<Color> {
        let v: Vec<u8> = self.str(k)?.split(',').filter_map(|s| s.trim().parse().ok()).collect();
        (v.len() >= 3).then(|| Color::srgb_u8(v[0], v[1], v[2]))
    }
}

pub fn parse_ini(text: &str) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(n) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push(Section { name: n.to_string(), keys: HashMap::new() });
        } else if let (Some((k, v)), Some(s)) = (line.split_once('='), out.last_mut()) {
            s.keys.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    out
}

/// A layout file of `Ui/ui3`.
pub struct Ini(Vec<Section>);

impl Ini {
    pub fn load(files: &Files, name: &str) -> Self {
        let path = format!(r"\Ui\ui3\{name}.ini");
        let text = files.text(&path).unwrap_or_else(|| {
            warn!("missing layout {path}");
            String::new()
        });
        Self(parse_ini(&text))
    }

    fn find(&self, name: &str) -> Option<&Section> {
        self.0.iter().find(|s| s.name.eq_ignore_ascii_case(name))
    }

    pub fn rect(&self, name: &str) -> Rect4 {
        self.find(name).map(Section::rect).unwrap_or_default()
    }

    pub fn num(&self, name: &str, key: &str) -> f32 {
        self.find(name).and_then(|s| s.num(key)).unwrap_or(0.0)
    }

    pub fn color(&self, name: &str, key: &str) -> Color {
        self.find(name).and_then(|s| s.color(key)).unwrap_or(Color::WHITE)
    }
}

/// Load a single frame of a `.spr` file as a Bevy `Handle<Image>` for `ImageNode`.
pub fn load_spr_frame(
    files: &Files,
    images: &mut Assets<Image>,
    vpath: &str,
    frame: usize,
) -> Option<Handle<Image>> {
    let spr = files.spr(vpath)?;
    let img = full_frame_image(&spr, frame)?;
    Some(images.add(img))
}

/// Load all frames of a `.spr` file as Bevy `Handle<Image>`s.
pub fn load_spr_frames(
    files: &Files,
    images: &mut Assets<Image>,
    vpath: &str,
) -> Vec<Handle<Image>> {
    let Some(spr) = files.spr(vpath) else {
        return Vec::new();
    };
    (0..spr.frames.len())
        .filter_map(|f| full_frame_image(&spr, f))
        .map(|im| images.add(im))
        .collect()
}

/// Load a cropped sub-rectangle `(x, y, w, h)` of a `.spr` frame as a Bevy `Handle<Image>`.
pub fn load_spr_crop(
    files: &Files,
    images: &mut Assets<Image>,
    vpath: &str,
    frame: usize,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
) -> Option<Handle<Image>> {
    let spr = files.spr(vpath)?;
    let full = full_frame_image(&spr, frame)?;
    let full_w = full.width();
    let full_h = full.height();
    let src = full.data.as_ref()?;
    if x + w > full_w || y + h > full_h || w == 0 || h == 0 {
        return None;
    }
    let mut dst = Vec::with_capacity((w * h * 4) as usize);
    for row in y..(y + h) {
        let start = ((row * full_w + x) * 4) as usize;
        let end = start + (w * 4) as usize;
        dst.extend_from_slice(&src[start..end]);
    }
    let cropped = Image::new(
        bevy::render::render_resource::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        dst,
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    );
    Some(images.add(cropped))
}
