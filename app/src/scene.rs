//! Turns the MapDocument into Bevy meshes and keeps them in sync.
//!
//! Coordinates: the document uses Source/Hammer conventions (Z up, Hammer
//! units). Bevy is Y up. We keep 1 Bevy unit = 1 Hammer unit and convert axes:
//! Source (x, y, z) -> Bevy (x, z, -y).

use crate::assets::{AssetService, Done};
use crate::state::Editor;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssetUsages;
use bevy::render::render_resource::{Extent3d, Face, PrimitiveTopology, TextureDimension, TextureFormat};
use yellowhammer_assets::{LoadedMaterial, ModelData};
use yellowhammer_core::catalog::mat;
use yellowhammer_core::document::{MapObject, ObjectKind, Transform as MTransform};
use yellowhammer_core::geom::{Aabb, Angles, Vec3 as SVec3};
use yellowhammer_core::ObjectId;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, RwLock};

pub fn to_bevy(v: SVec3) -> Vec3 {
    Vec3::new(v.x as f32, v.z as f32, -v.y as f32)
}

pub fn to_src(v: Vec3) -> SVec3 {
    SVec3::new(v.x as f64, -v.z as f64, v.y as f64)
}

/// Source angles -> Bevy rotation (same rotation, expressed in Bevy's axes).
pub fn rotation(a: Angles) -> Quat {
    let c = |v: SVec3| to_bevy(a.rotate(v));
    Quat::from_mat3(&Mat3::from_cols(
        c(SVec3::new(1.0, 0.0, 0.0)),
        c(SVec3::new(0.0, 0.0, 1.0)),
        c(SVec3::new(0.0, -1.0, 0.0)),
    ))
}

pub fn bevy_transform(o: &MapObject) -> Transform {
    // brush meshes are built in world space (holes cut them where they stand)
    if matches!(o.kind, ObjectKind::Brush(_)) {
        return Transform::IDENTITY;
    }
    Transform {
        translation: to_bevy(o.transform.origin),
        rotation: rotation(o.transform.angles),
        scale: if matches!(o.kind, ObjectKind::Prop(_)) {
            Vec3::splat(o.transform.scale as f32)
        } else {
            Vec3::ONE
        },
    }
}

/// Marks a viewport entity and records which document object it shows.
#[derive(Component)]
#[allow(dead_code)]
pub struct SceneObject(pub ObjectId);

/// What the viewport last drew for one object.
pub struct Drawn {
    /// `None`: nothing visible (all faces hidden, or cut away completely).
    pub entity: Option<Entity>,
    pub transform: MTransform,
    /// Bounds of the brush before any cutting.
    pub bounds: Aabb,
    /// See [`crate::geometry::outside_stamp`].
    pub stamp: u64,
}

#[derive(Resource, Default)]
pub struct SceneIndex {
    built: Option<u64>,
    pub entities: HashMap<ObjectId, Drawn>,
}

#[derive(Resource)]
pub struct SceneMaterials {
    pub opaque: Handle<StandardMaterial>,
    pub trigger: Handle<StandardMaterial>,
    /// Holes: a see-through volume showing what will be cut away.
    pub hole: Handle<StandardMaterial>,
    /// Faces sliced open by the cutaway.
    pub section: Handle<StandardMaterial>,
}

pub fn setup_scene(mut commands: Commands, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.insert_resource(SceneMaterials {
        opaque: materials.add(StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.9,
            ..default()
        }),
        trigger: materials.add(StandardMaterial {
            base_color: Color::srgba(1.0, 1.0, 1.0, 0.28),
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            cull_mode: None,
            ..default()
        }),
        hole: materials.add(StandardMaterial {
            base_color: Color::srgba(0.35, 0.75, 1.0, 0.22),
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            cull_mode: None,
            ..default()
        }),
        section: materials.add(StandardMaterial {
            base_color: Color::srgb(0.16, 0.17, 0.2),
            unlit: true,
            ..default()
        }),
    });
    commands.spawn((
        DirectionalLight {
            illuminance: 3000.0,
            shadows_enabled: false,
            ..default()
        },
        Transform::from_xyz(0.3, 1.0, 0.5).looking_at(Vec3::ZERO, Vec3::Y),
        bevy::render::view::RenderLayers::from_layers(&[0, crate::viewport::EDITOR_LAYER]),
    ));
    commands.insert_resource(AmbientLight {
        color: Color::WHITE,
        brightness: 520.0,
        ..default()
    });
}

/// Flat viewport colour for a material while its texture loads (or if it has none).
pub fn material_color(m: &str) -> [f32; 4] {
    let m = m.to_lowercase();
    match m.as_str() {
        x if x == mat::DEV_ORANGE => [0.85, 0.45, 0.15, 1.0],
        x if x == mat::DEV_GREY => [0.55, 0.55, 0.58, 1.0],
        x if x == mat::TRIGGER => [0.95, 0.55, 0.1, 1.0],
        x if x == mat::NO_ENTRY => [0.9, 0.15, 0.15, 1.0],
        x if x == mat::PLAYER_CLIP => [0.7, 0.3, 0.9, 1.0],
        x if x == mat::CLIP => [0.6, 0.3, 0.8, 1.0],
        _ => {
            // stable pastel per material name
            let h = m.bytes().fold(2166136261u32, |a, b| (a ^ b as u32).wrapping_mul(16777619));
            let f = |s: u32| 0.35 + ((h >> s) & 0xff) as f32 / 255.0 * 0.5;
            [f(0), f(8), f(16), 1.0]
        }
    }
}

fn hidden_material(m: &str) -> bool {
    let m = m.to_lowercase();
    m == mat::NODRAW || m == mat::SKYBOX
}

pub fn is_translucent_class(class: Option<&str>) -> bool {
    matches!(class, Some(c) if c.starts_with("trigger_") || c.starts_with("func_respawnroom") || c == "func_regenerate" || c == "func_capturezone")
}

/// Placeholder size (Source X, Y, Z) and colour for props, until real model
/// rendering lands. Guessed from the model name.
pub fn prop_preview(model: &str) -> (SVec3, Color, bool) {
    let m = model.to_lowercase();
    let has = |k: &str| m.contains(k);
    if has("resupply_locker") {
        (SVec3::new(40.0, 56.0, 100.0), Color::srgb(0.6, 0.55, 0.45), false)
    } else if has("cap_point_base") {
        (SVec3::new(192.0, 192.0, 16.0), Color::srgb(0.75, 0.75, 0.7), true)
    } else if has("tree") || has("pine") {
        (SVec3::new(96.0, 96.0, 384.0), Color::srgb(0.2, 0.5, 0.25), true)
    } else if has("bush") || has("shrub") || has("foliage") || has("grass") {
        (SVec3::new(64.0, 64.0, 48.0), Color::srgb(0.3, 0.6, 0.25), true)
    } else if has("rock") || has("cliff") || has("boulder") {
        (SVec3::new(128.0, 128.0, 96.0), Color::srgb(0.5, 0.48, 0.45), false)
    } else if has("barrel") {
        (SVec3::new(32.0, 32.0, 48.0), Color::srgb(0.55, 0.35, 0.2), true)
    } else if has("crate") || has("box") {
        (SVec3::new(64.0, 64.0, 64.0), Color::srgb(0.6, 0.45, 0.25), false)
    } else if has("fence") || has("railing") {
        (SVec3::new(128.0, 8.0, 64.0), Color::srgb(0.5, 0.4, 0.3), false)
    } else if has("lamp") || has("light") {
        (SVec3::new(16.0, 16.0, 128.0), Color::srgb(0.9, 0.85, 0.5), true)
    } else {
        (SVec3::new(48.0, 48.0, 48.0), Color::srgb(0.75, 0.5, 0.8), false)
    }
}

/// Placeholder size and colour for point entities.
pub fn entity_preview(o: &MapObject) -> (SVec3, Color) {
    let class = o.classname();
    let team = o.team();
    let team_color = match team {
        Some(yellowhammer_core::Team::Red) => Color::srgb(0.85, 0.2, 0.2),
        Some(yellowhammer_core::Team::Blu) => Color::srgb(0.2, 0.4, 0.9),
        _ => Color::srgb(0.8, 0.8, 0.8),
    };
    match class.as_str() {
        "info_player_teamspawn" => (SVec3::new(32.0, 32.0, 72.0), team_color),
        "item_teamflag" => (SVec3::new(24.0, 32.0, 16.0), team_color),
        c if c.starts_with("item_healthkit") => (SVec3::new(24.0, 24.0, 16.0), Color::srgb(0.95, 0.95, 0.95)),
        c if c.starts_with("item_ammopack") => (SVec3::new(24.0, 24.0, 16.0), Color::srgb(0.55, 0.6, 0.3)),
        "light" | "light_spot" => (SVec3::new(12.0, 12.0, 12.0), Color::srgb(1.0, 0.95, 0.4)),
        "path_track" => (SVec3::new(24.0, 24.0, 12.0), Color::srgb(0.95, 0.6, 0.15)),
        "team_control_point" => (SVec3::new(48.0, 48.0, 64.0), team_color),
        "mapobj_cart_dispenser" => (SVec3::new(24.0, 24.0, 24.0), Color::srgb(0.3, 0.5, 0.95)),
        yellowhammer_core::catalog::OBSERVER_CLASS if o.is_intro_camera() => (SVec3::new(40.0, 40.0, 40.0), Color::srgb(1.0, 0.8, 0.2)),
        yellowhammer_core::catalog::OBSERVER_CLASS => (SVec3::new(40.0, 40.0, 40.0), Color::srgb(0.7, 0.76, 0.85)),
        "light_environment" | "shadow_control" => (SVec3::new(24.0, 24.0, 24.0), Color::srgb(1.0, 0.85, 0.2)),
        _ => (SVec3::new(16.0, 16.0, 16.0), Color::srgb(0.85, 0.3, 0.85)),
    }
}

/// World-space bounds used for picking, selection boxes and drop previews.
pub fn object_bounds(o: &MapObject) -> Aabb {
    match &o.kind {
        ObjectKind::Brush(_) => {
            let s = o.world_solids();
            Aabb::from_points(s.iter().flat_map(|p| p.vertices.iter().copied()))
                .unwrap_or(Aabb::new(o.transform.origin, o.transform.origin))
        }
        _ if model_bounds(o).is_some() => model_bounds(o).unwrap(),
        ObjectKind::Prop(p) => {
            let (size, _, _) = prop_preview(&p.model);
            let s = size * o.transform.scale;
            let h = SVec3::new(s.x / 2.0, s.y / 2.0, 0.0);
            Aabb::new(o.transform.origin - h, o.transform.origin + h + SVec3::new(0.0, 0.0, s.z))
        }
        ObjectKind::Entity(_) => {
            let (s, _) = entity_preview(o);
            let h = SVec3::new(s.x / 2.0, s.y / 2.0, 0.0);
            Aabb::new(o.transform.origin - h, o.transform.origin + h + SVec3::new(0.0, 0.0, s.z))
        }
    }
}

fn placeholder_mesh(size: SVec3, round: bool) -> Mesh {
    // Bevy: width = X, height = Y (Source Z), depth = Z (Source Y)
    let (w, h, d) = (size.x as f32, size.z as f32, size.y as f32);
    let mesh = if round {
        Mesh::from(Cylinder::new(w.min(d) / 2.0, h))
    } else {
        Mesh::from(Cuboid::new(w, h, d))
    };
    mesh.translated_by(Vec3::new(0.0, h / 2.0, 0.0))
}

// ------------------------------------------------------------ asset caches

pub enum MatEntry {
    Loading,
    Ready {
        handle: Handle<StandardMaterial>,
        size: (u32, u32),
        invisible: bool,
    },
    Missing,
}

pub struct GpuModel {
    pub parts: Vec<(Handle<Mesh>, String)>,
}

pub enum ModelEntry {
    Loading,
    Ready(Arc<GpuModel>),
    Missing,
}

/// GPU-side materials and models, keyed by lowercase game path.
#[derive(Resource, Default)]
pub struct AssetCaches {
    pub materials: HashMap<String, MatEntry>,
    pub models: HashMap<String, ModelEntry>,
    /// Material names used by each loaded model.
    model_materials: HashMap<String, Vec<String>>,
}

impl AssetCaches {
    pub fn clear(&mut self) {
        self.materials.clear();
        self.models.clear();
        self.model_materials.clear();
        MODEL_BOUNDS.write().unwrap().clear();
        crate::picking::clear_models();
    }
    fn material(&mut self, name: &str, service: &mut AssetService) -> &MatEntry {
        let key = name.to_lowercase();
        if !self.materials.contains_key(&key) {
            service.request_material(&key);
            self.materials.insert(key.clone(), MatEntry::Loading);
        }
        &self.materials[&key]
    }
    fn model(&mut self, path: &str, service: &mut AssetService) -> &ModelEntry {
        let key = path.to_lowercase();
        if !self.models.contains_key(&key) {
            service.request_model(&key);
            self.models.insert(key.clone(), ModelEntry::Loading);
        }
        &self.models[&key]
    }
}

/// Model bounding boxes (Source space), for picking and selection boxes.
static MODEL_BOUNDS: LazyLock<RwLock<HashMap<String, (SVec3, SVec3)>>> = LazyLock::new(|| RwLock::new(HashMap::new()));

/// The model drawn for an object: props, and entities such as health kits.
pub fn object_model(o: &MapObject) -> Option<String> {
    match &o.kind {
        ObjectKind::Prop(p) => Some(yellowhammer_core::vpk::normalize(&p.model)),
        ObjectKind::Entity(e) => yellowhammer_assets::entity_model(&e.classname, &e.keyvalues).map(|m| yellowhammer_core::vpk::normalize(&m)),
        ObjectKind::Brush(_) => None,
    }
}

fn model_bounds(o: &MapObject) -> Option<Aabb> {
    let (min, max) = *MODEL_BOUNDS.read().ok()?.get(&object_model(o)?)?;
    let s = if matches!(o.kind, ObjectKind::Prop(_)) {
        o.transform.scale
    } else {
        1.0
    };
    let corners = (0..8).map(|i| {
        let c = SVec3::new(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        );
        o.transform.angles.rotate(c * s) + o.transform.origin
    });
    Aabb::from_points(corners)
}

/// RGBA image -> mipmapped, repeating GPU texture.
fn make_image(img: &image::RgbaImage) -> Image {
    let (w, h) = img.dimensions();
    let mut data = img.as_raw().clone();
    let mut level = img.clone();
    let mut levels = 1;
    while level.width() > 1 || level.height() > 1 {
        let (nw, nh) = ((level.width() / 2).max(1), (level.height() / 2).max(1));
        level = image::imageops::resize(&level, nw, nh, image::imageops::FilterType::Triangle);
        data.extend_from_slice(level.as_raw());
        levels += 1;
    }
    let mut image = Image::new(
        Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        img.as_raw().clone(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = levels;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 8,
        ..default()
    });
    image
}

fn make_material(m: &LoadedMaterial, images: &mut Assets<Image>) -> StandardMaterial {
    let i = &m.info;
    let alpha_mode = if i.translucent {
        AlphaMode::Blend
    } else if i.alpha_test {
        AlphaMode::Mask(0.5)
    } else {
        AlphaMode::Opaque
    };
    let two_sided = i.alpha_test || i.translucent || i.no_cull;
    StandardMaterial {
        base_color_texture: m.texture.as_ref().map(|t| images.add(make_image(t))),
        base_color: if m.texture.is_some() {
            Color::WHITE
        } else {
            Color::srgb(0.7, 0.7, 0.7)
        },
        perceptual_roughness: 0.92,
        reflectance: 0.25,
        alpha_mode,
        cull_mode: if two_sided { None } else { Some(Face::Back) },
        double_sided: two_sided,
        unlit: i.shader == "unlitgeneric",
        ..default()
    }
}

fn model_mesh(p: &yellowhammer_assets::SubMesh) -> Mesh {
    let pos: Vec<[f32; 3]> = p.positions.iter().map(|v| [v[0], v[2], -v[1]]).collect();
    let nrm: Vec<[f32; 3]> = p.normals.iter().map(|v| [v[0], v[2], -v[1]]).collect();
    let col = vec![[1.0f32; 4]; pos.len()];
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nrm)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, p.uvs.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, col)
}

fn upload_model(m: &ModelData, meshes: &mut Assets<Mesh>) -> GpuModel {
    GpuModel {
        parts: m
            .parts
            .iter()
            .map(|p| (meshes.add(model_mesh(p)), p.material.to_lowercase()))
            .collect(),
    }
}

/// Take finished background work: thumbnails go to the explorer, materials
/// and models to the GPU. Objects using anything new are rebuilt.
#[allow(clippy::too_many_arguments)]
pub fn upload_assets(
    mut service: ResMut<AssetService>,
    mut caches: ResMut<AssetCaches>,
    mut thumbs: ResMut<crate::ui::ThumbTextures>,
    mut editor: ResMut<Editor>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let done = service.drain();
    if done.is_empty() {
        return;
    }
    let mut changed: HashSet<String> = HashSet::new();
    for d in done {
        match d {
            Done::Thumb(k, img) => thumbs.pending.push((k, img)),
            Done::Material(name, m) => {
                let entry = match m {
                    Some(m) => MatEntry::Ready {
                        size: m.texture_size,
                        invisible: m.info.invisible,
                        handle: materials.add(make_material(&m, &mut images)),
                    },
                    None => MatEntry::Missing,
                };
                caches.materials.insert(name.clone(), entry);
                changed.insert(name);
            }
            Done::Model(path, m) => {
                let entry = match m {
                    Some(m) => {
                        MODEL_BOUNDS.write().unwrap().insert(
                            path.clone(),
                            (
                                SVec3::new(m.min[0] as f64, m.min[1] as f64, m.min[2] as f64),
                                SVec3::new(m.max[0] as f64, m.max[1] as f64, m.max[2] as f64),
                            ),
                        );
                        caches
                            .model_materials
                            .insert(path.clone(), m.parts.iter().map(|p| p.material.to_lowercase()).collect());
                        crate::picking::register_model(&path, m.parts.iter().flat_map(|p| p.positions.iter().copied()).collect());
                        ModelEntry::Ready(Arc::new(upload_model(&m, &mut meshes)))
                    }
                    None => ModelEntry::Missing,
                };
                caches.models.insert(path.clone(), entry);
                changed.insert(path);
            }
        }
    }
    let Some(doc) = &editor.doc else { return };
    let mut touch = Vec::new();
    // a hole's material lines whatever it cuts, so those need redrawing too
    let lining_loaded = doc
        .objects
        .iter()
        .any(|o| matches!(&o.kind, ObjectKind::Brush(b) if b.hole && changed.contains(&b.materials.base.to_lowercase())));
    for o in &doc.objects {
        if lining_loaded && matches!(o.kind, ObjectKind::Brush(_)) {
            touch.push(o.id);
            continue;
        }
        let uses = match &o.kind {
            ObjectKind::Brush(b) => {
                changed.contains(&b.materials.base.to_lowercase())
                    || b.materials.overrides.iter().any(|(_, m)| changed.contains(&m.to_lowercase()))
            }
            _ => object_model(o)
                .map(|m| {
                    changed.contains(&m)
                        || caches
                            .model_materials
                            .get(&m)
                            .map(|ms| ms.iter().any(|x| changed.contains(x)))
                            .unwrap_or(false)
                })
                .unwrap_or(false),
        };
        if uses {
            touch.push(o.id);
        }
    }
    for id in touch {
        editor.touched.insert(id);
    }
}

// ------------------------------------------------------------ building

struct Part {
    pos: Vec<[f32; 3]>,
    nrm: Vec<[f32; 3]>,
    uv: Vec<[f32; 2]>,
    col: Vec<[f32; 4]>,
}

fn part_mesh(p: Part) -> Mesh {
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, p.pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, p.nrm)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, p.uv)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, p.col)
}

/// One mesh per material for a brush, in world space, with texture
/// coordinates computed from world positions exactly like the exported VMF.
fn brush_parts(pieces: &[yellowhammer_core::carve::Piece], caches: &mut AssetCaches, service: &mut AssetService) -> Vec<(String, Part)> {
    let mut parts: Vec<(String, Part)> = Vec::new();
    for piece in pieces {
        let wp = &piece.poly;
        for (wf, m) in wp.faces.iter().zip(&piece.mats) {
            let m = m.to_lowercase();
            if hidden_material(&m) {
                continue;
            }
            let (size, ready) = if m == crate::geometry::SECTION || m.is_empty() {
                ((128, 128), true)
            } else {
                match caches.material(&m, service) {
                    MatEntry::Ready { invisible: true, .. } => continue,
                    MatEntry::Ready { size, .. } => (*size, true),
                    _ => ((128, 128), false),
                }
            };
            let color = if ready { [1.0; 4] } else { material_color(&m) };
            let wn = wp.face_normal(wf);
            let n = to_bevy(wn).to_array();
            let wpts = wp.face_points(wf);
            let i = parts.iter().position(|(n, _)| *n == m).unwrap_or_else(|| {
                parts.push((
                    m.clone(),
                    Part {
                        pos: vec![],
                        nrm: vec![],
                        uv: vec![],
                        col: vec![],
                    },
                ));
                parts.len() - 1
            });
            let part = &mut parts[i].1;
            for k in 1..wpts.len() - 1 {
                for j in [0, k, k + 1] {
                    let (u, v) = yellowhammer_core::export::face_uv(wpts[j], wn, size.0 as f64, size.1 as f64);
                    part.pos.push(to_bevy(wpts[j]).to_array());
                    part.nrm.push(n);
                    part.uv.push([u as f32, v as f32]);
                    part.col.push(color);
                }
            }
        }
    }
    parts
}

#[allow(clippy::too_many_arguments)]
fn spawn_object(
    commands: &mut Commands,
    doc: &yellowhammer_core::MapDocument,
    holes: &[yellowhammer_core::carve::Hole],
    o: &MapObject,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    shared: &SceneMaterials,
    caches: &mut AssetCaches,
    service: &mut AssetService,
) -> Option<Entity> {
    let t = bevy_transform(o);
    // (mesh, material, editor only: hidden from the in-game camera preview)
    let mut children: Vec<(Handle<Mesh>, Handle<StandardMaterial>, bool)> = Vec::new();
    match &o.kind {
        ObjectKind::Brush(b) => {
            let translucent = is_translucent_class(b.class.as_deref());
            let pieces = crate::geometry::store(o.id, crate::geometry::build(doc, o, holes));
            for (m, part) in brush_parts(&pieces, caches, service) {
                let handle = if b.hole {
                    shared.hole.clone()
                } else if m == crate::geometry::SECTION {
                    // a sliced zone stays see-through; sliced solids show a dark cut face
                    if translucent {
                        shared.trigger.clone()
                    } else {
                        shared.section.clone()
                    }
                } else {
                    match caches.materials.get(&m) {
                        _ if translucent && m == mat::TRIGGER => shared.trigger.clone(),
                        Some(MatEntry::Ready { handle, .. }) => handle.clone(),
                        _ if translucent => shared.trigger.clone(),
                        _ => shared.opaque.clone(),
                    }
                };
                let editor_only = b.hole || translucent || yellowhammer_core::document::FaceMaterials::is_tool(&m);
                children.push((meshes.add(part_mesh(part)), handle, editor_only));
            }
            if children.is_empty() {
                return None;
            }
        }
        _ => {
            let gpu = match object_model(o).map(|m| caches.model(&m, service)) {
                Some(ModelEntry::Ready(g)) => Some(g.clone()),
                _ => None,
            };
            match gpu {
                Some(g) => {
                    for (mesh, m) in &g.parts {
                        let handle = match caches.material(m, service) {
                            MatEntry::Ready { handle, .. } => handle.clone(),
                            _ => shared.opaque.clone(),
                        };
                        children.push((mesh.clone(), handle, false));
                    }
                }
                None => {
                    // Placeholder until (or unless) the real model is available.
                    let (size, color, round) = match &o.kind {
                        ObjectKind::Prop(p) => prop_preview(&p.model),
                        _ => {
                            let (s, c) = entity_preview(o);
                            (s, c, false)
                        }
                    };
                    let mat = materials.add(StandardMaterial {
                        base_color: color,
                        perceptual_roughness: 0.8,
                        ..default()
                    });
                    // marker boxes for logic/spawn entities aren't in the game;
                    // props still show (a stand-in for their model)
                    let editor_only = !matches!(o.kind, ObjectKind::Prop(_));
                    children.push((meshes.add(placeholder_mesh(size, round)), mat, editor_only));
                }
            }
        }
    }
    let id = commands
        .spawn((t, Visibility::default(), SceneObject(o.id)))
        .with_children(|p| {
            for (mesh, mat, editor_only) in children {
                let mut e = p.spawn((Mesh3d(mesh), MeshMaterial3d(mat)));
                if editor_only {
                    e.insert(bevy::render::view::RenderLayers::layer(crate::viewport::EDITOR_LAYER));
                }
            }
        })
        .id();
    Some(id)
}

/// Rebuild everything when the document structure changes; rebuild single
/// objects when they're touched, when a brush moves (its texture is
/// world-aligned), when a hole touching them changes or when the cutaway
/// slices them differently; and copy the transforms of everything else.
#[allow(clippy::too_many_arguments)]
pub fn sync_scene(
    mut commands: Commands,
    mut editor: ResMut<Editor>,
    mut index: ResMut<SceneIndex>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    shared: Res<SceneMaterials>,
    mut caches: ResMut<AssetCaches>,
    mut service: ResMut<AssetService>,
    existing: Query<Entity, With<SceneObject>>,
    mut transforms: Query<&mut Transform, With<SceneObject>>,
    mut visibility: Query<&mut Visibility, With<SceneObject>>,
    ui: Res<crate::state::UiState>,
) {
    let editor = &mut *editor;
    crate::geometry::set_cut(if editor.doc.is_some() { ui.cut_height } else { None });
    let full = index.built != Some(editor.structure_version);
    if full {
        for e in &existing {
            commands.entity(e).despawn();
        }
        index.entities.clear();
        crate::geometry::clear();
        editor.touched.clear();
        index.built = Some(editor.structure_version);
    }
    let Some(doc) = &editor.doc else { return };
    let holes = yellowhammer_core::carve::holes(doc);
    let stamps: HashMap<ObjectId, u64> = doc.objects.iter().filter(|o| o.is_hole()).map(|o| (o.id, crate::geometry::hole_stamp(o))).collect();

    // objects that are gone
    let gone: Vec<ObjectId> = index.entities.keys().copied().filter(|id| doc.get(*id).is_none()).collect();
    for id in gone {
        if let Some(Drawn { entity: Some(e), .. }) = index.entities.remove(&id) {
            commands.entity(e).despawn();
        }
        crate::geometry::forget(id);
    }

    for o in &doc.objects {
        let is_brush = matches!(o.kind, ObjectKind::Brush(_));
        let touched = editor.touched.remove(&o.id);
        let rebuild = match index.entities.get(&o.id) {
            None => true,
            Some(d) => {
                touched
                    || (is_brush
                        && (d.transform != o.transform
                            || d.stamp != crate::geometry::outside_stamp(doc, o, &d.bounds, &holes, &stamps)))
            }
        };
        if rebuild {
            if let Some(Drawn { entity: Some(e), .. }) = index.entities.remove(&o.id) {
                commands.entity(e).despawn();
            }
            let bounds = object_bounds(o);
            let stamp = if is_brush {
                crate::geometry::outside_stamp(doc, o, &bounds, &holes, &stamps)
            } else {
                0
            };
            let entity = spawn_object(&mut commands, doc, &holes, o, &mut meshes, &mut materials, &shared, &mut caches, &mut service);
            index.entities.insert(
                o.id,
                Drawn {
                    entity,
                    transform: o.transform,
                    bounds,
                    stamp,
                },
            );
        } else if let Some(d) = index.entities.get_mut(&o.id) {
            if d.transform != o.transform {
                if let Some(Ok(mut t)) = d.entity.map(|e| transforms.get_mut(e)) {
                    *t = bevy_transform(o);
                }
                d.transform = o.transform;
            }
        }
    }
    editor.touched.clear();

    let zones = if ui.show_triggers {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for o in &doc.objects {
        let Some(e) = index.entities.get(&o.id).and_then(|d| d.entity) else { continue };
        let want = match &o.kind {
            ObjectKind::Brush(b) if is_translucent_class(b.class.as_deref()) => zones,
            ObjectKind::Brush(_) => continue,
            _ if crate::geometry::hidden_by_cut(o) => Visibility::Hidden,
            _ => Visibility::Inherited,
        };
        if let Ok(mut v) = visibility.get_mut(e) {
            v.set_if_neq(want);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_conversion_roundtrips() {
        let v = SVec3::new(1.0, 2.0, 3.0);
        let b = to_bevy(v);
        assert_eq!(b, Vec3::new(1.0, 3.0, -2.0));
        assert_eq!(to_src(b), v);
    }

    #[test]
    fn rotation_matches_source() {
        let a = Angles::yaw(90.0);
        let q = rotation(a);
        let src = a.rotate(SVec3::new(1.0, 0.0, 0.0));
        let got = q * to_bevy(SVec3::new(1.0, 0.0, 0.0));
        assert!((got - to_bevy(src)).length() < 1e-5);
    }
}
