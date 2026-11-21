//! Live camera preview: a second Bevy camera rendering into a texture that
//! the UI shows. It looks through the selected camera entity (or the one
//! being dragged in from the explorer) and only renders what the game shows:
//! no gizmos, trigger zones, tool brushes or entity markers.

use crate::scene::to_bevy;
use crate::state::{Editor, Placeable, UiState};
use crate::viewport::{camera_rotation, make_placeable, source_vertical_fov};
use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::camera::RenderTarget;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureUsages};
use bevy_egui::EguiContexts;
use yellowhammer_core::{Angles, ObjectId, Vec3 as SVec3};

pub const PREVIEW_SIZE: (u32, u32) = (640, 360);

#[derive(Component)]
pub struct PreviewCam;

#[derive(Resource, Default)]
pub struct CameraPreview {
    image: Option<Handle<Image>>,
    /// egui texture of the preview image.
    pub texture: Option<bevy_egui::egui::TextureId>,
    /// What is being previewed right now (None: preview hidden).
    pub showing: Option<PreviewSubject>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewSubject {
    /// The camera entity, or None for one being dragged in.
    pub id: Option<ObjectId>,
    pub name: String,
    pub intro: bool,
    origin: SVec3,
    angles: Angles,
    fov: f64,
}

fn subject(editor: &Editor, ui: &UiState) -> Option<PreviewSubject> {
    let doc = editor.doc.as_ref()?;
    if ui.pilot.is_some() {
        return None; // the viewport itself is the preview
    }
    if let (Some(p @ Placeable::Entity(_)), Some(at)) = (&ui.dragging, ui.drop_origin) {
        let o = make_placeable(p, at).filter(|o| o.is_camera())?;
        return Some(PreviewSubject {
            id: None,
            name: o.name.clone(),
            intro: o.is_intro_camera(),
            origin: o.transform.origin,
            angles: o.transform.angles,
            fov: o.camera_fov(),
        });
    }
    let o = editor.selection.and_then(|id| doc.get(id)).filter(|o| o.is_camera())?;
    Some(PreviewSubject {
        id: Some(o.id),
        name: o.name.clone(),
        intro: o.is_intro_camera(),
        origin: o.transform.origin,
        angles: o.transform.angles,
        fov: o.camera_fov(),
    })
}

pub fn update_preview(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut preview: ResMut<CameraPreview>,
    editor: Res<Editor>,
    ui: Res<UiState>,
    mut contexts: EguiContexts,
    mut cams: Query<(&mut Camera, &mut Transform, &mut Projection), With<PreviewCam>>,
) {
    let want = subject(&editor, &ui);
    if want.is_some() && preview.image.is_none() {
        let (w, h) = PREVIEW_SIZE;
        let mut image = Image::new_fill(
            Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &[0, 0, 0, 255],
            TextureFormat::Bgra8UnormSrgb,
            RenderAssetUsages::default(),
        );
        image.texture_descriptor.usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
        let handle = images.add(image);
        preview.texture = Some(contexts.add_image(handle.clone()));
        commands.spawn((
            Camera3d::default(),
            Camera {
                target: RenderTarget::Image(handle.clone().into()),
                order: -1,
                // stand-in for the skybox, which the editor doesn't draw
                clear_color: ClearColorConfig::Custom(Color::srgb(0.53, 0.67, 0.82)),
                ..default()
            },
            Projection::Perspective(PerspectiveProjection {
                near: 4.0,
                far: 200_000.0,
                aspect_ratio: w as f32 / h as f32,
                ..default()
            }),
            Transform::default(),
            PreviewCam,
        ));
        preview.image = Some(handle);
        preview.showing = None; // camera exists from next frame
        return;
    }
    if let Some((mut cam, mut t, mut proj)) = cams.iter_mut().next() {
        cam.is_active = want.is_some();
        if let Some(s) = &want {
            t.translation = to_bevy(s.origin);
            t.rotation = camera_rotation(s.angles);
            if let Projection::Perspective(p) = &mut *proj {
                p.fov = source_vertical_fov(s.fov);
            }
        }
        preview.showing = want;
    }
}
