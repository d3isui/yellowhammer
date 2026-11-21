//! Background loading of thumbnails, materials and models.
//!
//! Worker threads do all file reading, decoding and thumbnail rendering so the
//! editor never stalls. Viewport requests (materials/models in the map) are
//! served before explorer thumbnails, and thumbnails are served newest-first so
//! whatever you just scrolled to appears first.

use crate::state::Library;
use bevy::prelude::*;
use image::RgbaImage;
use yellowhammer_assets::{thumbs, Assets, GameFs, LoadedMaterial, ModelData, ThumbDisk};
use yellowhammer_core::catalog;
use yellowhammer_core::shapes::Shape;
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};

pub const THUMB_SIZE: u32 = 160;
/// Largest texture side uploaded to the GPU for the viewport.
pub const VIEW_TEX: u32 = 512;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ThumbKey {
    Shape(&'static str),
    Entity(&'static str),
    Prop(String),
    Material(String),
}

impl ThumbKey {
    fn cache_key(&self) -> String {
        match self {
            ThumbKey::Shape(k) => format!("v2|shape|{k}|{THUMB_SIZE}"),
            ThumbKey::Entity(k) => format!("v4|entity|{k}|{THUMB_SIZE}"),
            ThumbKey::Prop(p) => format!("v2|prop|{p}|{THUMB_SIZE}"),
            ThumbKey::Material(m) => format!("v2|mat|{m}|{THUMB_SIZE}"),
        }
    }
}

enum Job {
    Thumb(ThumbKey),
    Material(String),
    Model(String),
}

pub enum Done {
    Thumb(ThumbKey, Option<RgbaImage>),
    Material(String, Option<LoadedMaterial>),
    Model(String, Option<ModelData>),
}

#[derive(Default)]
struct Queue {
    high: VecDeque<Job>,
    low: VecDeque<Job>,
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
    stop: AtomicBool,
}

#[derive(Resource)]
pub struct AssetService {
    shared: Arc<Shared>,
    rx: Mutex<mpsc::Receiver<Done>>,
    requested: HashSet<String>,
    disk: Arc<ThumbDisk>,
    pub generation: u64,
}

impl Drop for AssetService {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.wake.notify_all();
    }
}

fn marker_color(classname: &str, kvs: &[(&str, &str)]) -> [u8; 4] {
    match kvs.iter().find(|(k, _)| *k == "TeamNum").map(|(_, v)| *v) {
        Some("2") => [210, 60, 50, 255],
        Some("3") => [60, 110, 220, 255],
        _ => match classname {
            "light" | "light_spot" => [255, 225, 120, 255],
            "env_cubemap" => [175, 190, 205, 255],
            catalog::OBSERVER_CLASS if kvs.contains(&("defaultwelcome", "1")) => [255, 200, 60, 255],
            catalog::OBSERVER_CLASS => [170, 185, 210, 255],
            _ => [200, 140, 210, 255],
        },
    }
}

fn render_thumb(a: &Assets, key: &ThumbKey) -> Option<RgbaImage> {
    match key {
        ThumbKey::Material(m) => thumbs::material_thumbnail(a, m, THUMB_SIZE),
        ThumbKey::Prop(p) => thumbs::model_thumbnail(a, p, THUMB_SIZE),
        ThumbKey::Shape(k) => {
            let preset = catalog::shape_presets().into_iter().find(|s| s.key == *k)?;
            Some(thumbs::shape_thumbnail(a, &preset.shape.solids(), &preset.materials, THUMB_SIZE))
        }
        ThumbKey::Entity(k) => {
            let preset = catalog::entity_presets().into_iter().find(|s| s.key == *k)?;
            let kvs: Vec<(String, String)> = preset.keyvalues.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
            if let Some(model) = yellowhammer_assets::entity_model(preset.classname, &kvs) {
                if let Some(img) = thumbs::model_thumbnail(a, &model, THUMB_SIZE) {
                    return Some(img);
                }
            }
            let s = preset.preview_size;
            let shape = if preset.classname == "info_player_teamspawn" {
                Shape::Block { size: s }
            } else {
                Shape::Cylinder {
                    radius: s.x / 2.0,
                    height: s.z.max(s.x),
                    sides: 16,
                }
            };
            Some(thumbs::solid_color_thumbnail(
                &shape.solids(),
                marker_color(preset.classname, preset.keyvalues),
                THUMB_SIZE,
            ))
        }
    }
}

fn worker(shared: Arc<Shared>, assets: Arc<Assets>, disk: Arc<ThumbDisk>, tx: mpsc::Sender<Done>) {
    loop {
        let job = {
            let mut q = shared.queue.lock().unwrap();
            loop {
                if shared.stop.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(j) = q.high.pop_front() {
                    break j;
                }
                if let Some(j) = q.low.pop_back() {
                    break j;
                }
                q = shared.wake.wait(q).unwrap();
            }
        };
        let done = match job {
            Job::Thumb(key) => {
                let ck = key.cache_key();
                let img = disk.get(&ck).or_else(|| {
                    let img = render_thumb(&assets, &key);
                    if let Some(i) = &img {
                        disk.put(&ck, i);
                    }
                    img
                });
                Done::Thumb(key, img)
            }
            Job::Material(name) => {
                let m = yellowhammer_assets::load_material_with_texture(&assets.fs, &name, VIEW_TEX);
                Done::Material(name, m)
            }
            Job::Model(path) => {
                let m = yellowhammer_assets::load_model(&assets.fs, &path);
                Done::Model(path, m)
            }
        };
        if tx.send(done).is_err() {
            return;
        }
    }
}

impl AssetService {
    pub fn new(lib: &Library) -> AssetService {
        let fs = GameFs::new(lib.install.as_ref(), std::slice::from_ref(&lib.custom_dir));
        let assets = Arc::new(Assets::new(fs));
        let disk = Arc::new(ThumbDisk::new(yellowhammer_core::install::data_dir().join("thumbs")));
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue::default()),
            wake: Condvar::new(),
            stop: AtomicBool::new(false),
        });
        let (tx, rx) = mpsc::channel();
        let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 6) - 1;
        for _ in 0..workers.max(2) {
            let (s, a, d, t) = (shared.clone(), assets.clone(), disk.clone(), tx.clone());
            std::thread::spawn(move || worker(s, a, d, t));
        }
        AssetService {
            shared,
            rx: Mutex::new(rx),
            requested: HashSet::new(),
            disk,
            generation: lib.generation,
        }
    }

    fn push(&mut self, id: String, job: Job, high: bool) {
        if !self.requested.insert(id) {
            return;
        }
        let mut q = self.shared.queue.lock().unwrap();
        if high {
            q.high.push_back(job);
        } else {
            q.low.push_back(job);
        }
        drop(q);
        self.shared.wake.notify_one();
    }

    pub fn request_thumb(&mut self, key: ThumbKey) {
        self.push(format!("t:{}", key.cache_key()), Job::Thumb(key), false);
    }
    pub fn request_material(&mut self, name: &str) {
        self.push(format!("m:{name}"), Job::Material(name.to_string()), true);
    }
    pub fn request_model(&mut self, path: &str) {
        self.push(format!("d:{path}"), Job::Model(path.to_string()), true);
    }

    /// Everything finished since last call.
    pub fn drain(&mut self) -> Vec<Done> {
        self.rx.lock().map(|r| r.try_iter().collect()).unwrap_or_default()
    }

    pub fn clear_disk_cache(&self) {
        self.disk.clear();
    }
}

/// Rebuild the service when the library changes (TF2 folder set, rescan).
pub fn refresh_service(
    lib: Res<Library>,
    mut service: ResMut<AssetService>,
    mut caches: ResMut<crate::scene::AssetCaches>,
    mut editor: ResMut<crate::state::Editor>,
    mut thumbs: ResMut<crate::ui::ThumbTextures>,
) {
    if service.generation != lib.generation {
        *service = AssetService::new(&lib);
        caches.clear();
        thumbs.clear();
        editor.structure_version += 1;
    }
}
