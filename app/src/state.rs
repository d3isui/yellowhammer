//! Editor state shared between the UI, the viewport and the scene.

use bevy::prelude::*;
use yellowhammer_compile::{CompileOptions, CompileReport, Progress, Quality};
use yellowhammer_core::assets::{self, AssetLibrary};
use yellowhammer_core::install::{self, Tf2Install};
use yellowhammer_core::validate::{self, Issue, Severity};
use yellowhammer_core::wizard::WizardConfig;
use yellowhammer_core::{export, project, MapDocument, ObjectId};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{mpsc, Mutex};

/// Where projects are saved: ~/Documents/Yellowhammer if that exists.
pub fn projects_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    match home {
        Some(h) if h.join("Documents").is_dir() => h.join("Documents").join("Yellowhammer"),
        _ => install::data_dir().join("projects"),
    }
}

/// Your assets folder plus any from before the rename.
fn asset_dirs(install: Option<&yellowhammer_core::install::Tf2Install>, custom: &std::path::Path) -> Vec<PathBuf> {
    let mut v = vec![custom.to_path_buf()];
    v.extend(assets::legacy_custom_dirs(install).into_iter().filter(|p| p != custom));
    v
}

#[derive(Resource, Default)]
pub struct Editor {
    pub doc: Option<MapDocument>,
    pub project_path: Option<PathBuf>,
    /// The main selected object (the one the inspector shows).
    pub selection: Option<ObjectId>,
    /// Other objects selected along with it (Shift+click, box select).
    pub multi: Vec<ObjectId>,
    undo: Vec<MapDocument>,
    redo: Vec<MapDocument>,
    /// Bump to rebuild every mesh in the viewport.
    pub structure_version: u64,
    /// Objects whose mesh must be rebuilt (shape/material/kind changed).
    pub touched: HashSet<ObjectId>,
    pub dirty: bool,
    pub issues: Vec<Issue>,
    pub issues_stale: bool,
    pub snap: bool,
    pub status: String,
}

impl Editor {
    pub fn new() -> Self {
        Editor {
            snap: true,
            ..Default::default()
        }
    }

    pub fn grid(&self) -> f64 {
        if self.snap {
            self.doc.as_ref().map(|d| d.settings.grid).unwrap_or(16.0)
        } else {
            1.0
        }
    }

    pub fn set_doc(&mut self, doc: MapDocument, path: Option<PathBuf>) {
        self.doc = Some(doc);
        self.project_path = path;
        self.select(None);
        self.undo.clear();
        self.redo.clear();
        self.structure_version += 1;
        self.touched.clear();
        self.dirty = false;
        self.issues_stale = true;
    }

    /// Call *before* changing the document so the change can be undone.
    pub fn checkpoint(&mut self) {
        if let Some(d) = &self.doc {
            self.undo.push(d.clone());
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        self.dirty = true;
        self.issues_stale = true;
    }

    /// The object's mesh needs rebuilding.
    pub fn touch(&mut self, id: ObjectId) {
        self.touched.insert(id);
        self.issues_stale = true;
    }

    /// Positions changed (no mesh rebuild needed).
    pub fn moved(&mut self) {
        self.issues_stale = true;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        if let (Some(prev), Some(cur)) = (self.undo.pop(), self.doc.take()) {
            self.redo.push(cur);
            self.doc = Some(prev);
            self.after_history();
        }
    }

    pub fn redo(&mut self) {
        if let (Some(next), Some(cur)) = (self.redo.pop(), self.doc.take()) {
            self.undo.push(cur);
            self.doc = Some(next);
            self.after_history();
        }
    }

    fn after_history(&mut self) {
        self.structure_version += 1;
        self.dirty = true;
        self.issues_stale = true;
        if let Some(doc) = &self.doc {
            self.multi.retain(|id| doc.get(*id).is_some());
            if self.selection.is_some_and(|id| doc.get(id).is_none()) {
                self.selection = self.multi.pop();
            }
        }
    }

    fn locked_status(&self) -> String {
        let reason = self
            .selection
            .and_then(|id| self.doc.as_ref()?.get(id))
            .map(|o| o.locked_reason())
            .unwrap_or("it's part of the sealed outer hull");
        format!("That object is locked ({reason}).")
    }

    /// Select just this object (or nothing).
    pub fn select(&mut self, id: Option<ObjectId>) {
        self.selection = id;
        self.multi.clear();
    }

    /// Everything selected, main object first.
    pub fn selected(&self) -> Vec<ObjectId> {
        self.selection.into_iter().chain(self.multi.iter().copied()).collect()
    }

    pub fn is_selected(&self, id: ObjectId) -> bool {
        self.selection == Some(id) || self.multi.contains(&id)
    }

    /// Add to or remove from the selection (Shift+click).
    pub fn toggle_selected(&mut self, id: ObjectId) {
        if self.selection == Some(id) {
            self.selection = if self.multi.is_empty() { None } else { Some(self.multi.remove(0)) };
        } else if let Some(i) = self.multi.iter().position(|m| *m == id) {
            self.multi.remove(i);
        } else if self.selection.is_none() {
            self.selection = Some(id);
        } else {
            self.multi.push(id);
        }
    }

    /// Select these objects; `add` keeps what was already selected.
    pub fn select_many(&mut self, ids: &[ObjectId], add: bool) {
        if !add {
            self.select(None);
        }
        for &id in ids {
            if !self.is_selected(id) {
                if self.selection.is_none() {
                    self.selection = Some(id);
                } else {
                    self.multi.push(id);
                }
            }
        }
    }

    /// Selected objects that may be moved (not locked).
    pub fn movable_selected(&self) -> Vec<ObjectId> {
        let Some(doc) = &self.doc else { return vec![] };
        self.selected()
            .into_iter()
            .filter(|id| doc.get(*id).is_some_and(|o| !o.locked))
            .collect()
    }

    /// Turn the movable selection by `degrees` about its middle.
    pub fn rotate_selected(&mut self, degrees: f64) {
        let ids = self.movable_selected();
        if ids.is_empty() {
            if self.selection.is_some() {
                self.status = self.locked_status();
            }
            return;
        }
        let g = self.grid();
        let Some(doc) = self.doc.as_ref() else { return };
        let origins: Vec<yellowhammer_core::Vec3> = ids.iter().filter_map(|id| doc.get(*id)).map(|o| o.transform.origin).collect();
        let (mut lo, mut hi) = (origins[0], origins[0]);
        for p in &origins {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        let snap = |v: f64| (v / g).round() * g;
        let c = yellowhammer_core::Vec3::new(snap((lo.x + hi.x) / 2.0), snap((lo.y + hi.y) / 2.0), 0.0);
        let turn = yellowhammer_core::Angles::yaw(degrees);
        self.checkpoint();
        let doc = self.doc.as_mut().unwrap();
        for id in &ids {
            if let Some(o) = doc.get_mut(*id) {
                if ids.len() > 1 {
                    let rel = o.transform.origin - c;
                    let r = turn.rotate(yellowhammer_core::Vec3::new(rel.x, rel.y, 0.0));
                    o.transform.origin.x = ((c.x + r.x) * 1000.0).round() / 1000.0;
                    o.transform.origin.y = ((c.y + r.y) * 1000.0).round() / 1000.0;
                }
                o.transform.angles.yaw = (o.transform.angles.yaw + degrees).rem_euclid(360.0);
            }
        }
        self.moved();
    }

    pub fn delete_selected(&mut self) {
        let ids = self.movable_selected();
        if ids.is_empty() {
            if self.selection.is_some() {
                self.status = self.locked_status();
            }
            return;
        }
        let skipped = self.selected().len() - ids.len();
        self.checkpoint();
        if let Some(d) = &mut self.doc {
            for id in &ids {
                d.remove(*id);
            }
        }
        self.select(None);
        self.structure_version += 1;
        self.status = match (ids.len(), skipped) {
            (1, 0) => "Deleted.".into(),
            (n, 0) => format!("Deleted {n} objects."),
            (n, k) => format!("Deleted {n} objects ({k} locked ones were kept)."),
        };
    }

    pub fn duplicate_selected(&mut self) {
        let ids = self.movable_selected();
        if ids.is_empty() {
            if self.selection.is_some() {
                self.status = "Locked pieces (the hull, the payload cart) can't be duplicated; drag a Wall or Block from Shapes instead.".into();
            }
            return;
        }
        let g = self.grid().max(16.0) * 2.0;
        self.checkpoint();
        let mut copies = Vec::new();
        if let Some(d) = &mut self.doc {
            for id in &ids {
                if let Some(new) = d.duplicate(*id, yellowhammer_core::Vec3::new(g, g, 0.0)) {
                    copies.push(new);
                }
            }
        }
        for c in &copies {
            self.touched.insert(*c);
        }
        self.select_many(&copies, false);
        if copies.len() > 1 {
            self.status = format!("Duplicated {} objects. Drag any of them to move the copies together.", copies.len());
        }
    }

    pub fn refresh_issues(&mut self) {
        if self.issues_stale {
            self.issues = self.doc.as_ref().map(validate::validate).unwrap_or_default();
            self.issues_stale = false;
        }
    }

    pub fn has_errors(&self) -> bool {
        self.issues.iter().any(|i| i.severity == Severity::Error)
    }

    pub fn default_path(&self) -> Option<PathBuf> {
        let d = self.doc.as_ref()?;
        Some(
            self.project_path
                .clone()
                // an old .mapsmith project is saved next to itself as .yhmap; the original is left alone
                .map(|p| if p.extension().is_some_and(|e| e == "mapsmith") { p.with_extension(project::EXTENSION) } else { p })
                .unwrap_or_else(|| projects_dir().join(&d.settings.name).join(format!("{}.{}", d.settings.name, project::EXTENSION))),
        )
    }

    pub fn save(&mut self) -> Result<PathBuf, String> {
        let doc = self.doc.as_ref().ok_or("nothing to save")?;
        let path = self.default_path().unwrap();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, project::save(doc)).map_err(|e| e.to_string())?;
        self.project_path = Some(path.clone());
        self.dirty = false;
        self.status = format!("Saved {}", path.display());
        Ok(path)
    }

    pub fn open(&mut self, path: PathBuf) -> Result<(), String> {
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let doc = project::load(&text)?;
        self.set_doc(doc, Some(path.clone()));
        self.status = format!("Opened {}", path.display());
        Ok(())
    }

    /// Save the project and write the .vmf next to it.
    pub fn export_vmf(&mut self) -> Result<PathBuf, String> {
        let path = self.save()?;
        let vmf = path.with_extension("vmf");
        std::fs::write(&vmf, export::to_vmf(self.doc.as_ref().unwrap())).map_err(|e| e.to_string())?;
        self.status = format!("Exported {}", vmf.display());
        Ok(vmf)
    }
}

/// TF2 install + scanned assets for the explorer.
#[derive(Resource)]
pub struct Library {
    pub install: Option<Tf2Install>,
    pub assets: AssetLibrary,
    pub custom_dir: PathBuf,
    /// Bumped whenever the content changes, so loaders restart.
    pub generation: u64,
}

impl Library {
    pub fn load() -> Self {
        let install = install::find_tf2();
        let custom_dir = assets::default_custom_dir(install.as_ref());
        let assets = AssetLibrary::scan(install.as_ref(), &asset_dirs(install.as_ref(), &custom_dir));
        Library {
            install,
            assets,
            custom_dir,
            generation: 0,
        }
    }

    pub fn rescan(&mut self) {
        self.generation += 1;
        self.assets = AssetLibrary::scan(self.install.as_ref(), &asset_dirs(self.install.as_ref(), &self.custom_dir));
    }

    pub fn set_tf2_dir(&mut self, dir: PathBuf) -> bool {
        match Tf2Install::from_root(dir) {
            Some(i) => {
                self.custom_dir = assets::default_custom_dir(Some(&i));
                self.install = Some(i);
                self.rescan();
                true
            }
            None => false,
        }
    }
}

/// Something that can be dragged from the explorer.
#[derive(Debug, Clone, PartialEq)]
pub enum Placeable {
    Shape(&'static str),
    Entity(&'static str),
    Prop(String),
    Material(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplorerTab {
    Shapes,
    Gameplay,
    Props,
    Materials,
}

type PlanKey = (yellowhammer_core::footprint::ShapeSpec, yellowhammer_core::Vec3);
type PlanResult = Result<(yellowhammer_core::footprint::Footprint, yellowhammer_core::footprint::Plan), String>;

pub struct WizardUi {
    pub step: usize,
    pub cfg: WizardConfig,
    /// Corner being dragged on the shape canvas.
    pub drag_point: Option<usize>,
    /// Snap for drawn corners, in units.
    pub snap: f64,
    /// Last planned layout, keyed by what it was planned from.
    pub plan_cache: Option<(PlanKey, PlanResult)>,
}

impl WizardUi {
    pub fn new() -> Self {
        WizardUi {
            step: 0,
            cfg: WizardConfig::default(),
            drag_point: None,
            snap: 128.0,
            plan_cache: None,
        }
    }

    /// The floor plan and base/objective placement for the current choices (cached).
    pub fn plan(&mut self) -> PlanResult {
        let key = (self.cfg.shape.clone(), self.cfg.dims());
        if self.plan_cache.as_ref().map(|(k, _)| k) != Some(&key) {
            let r = self.cfg.layout_plan();
            self.plan_cache = Some((key, r));
        }
        self.plan_cache.as_ref().unwrap().1.clone()
    }
}

#[derive(Resource)]
pub struct UiState {
    pub pointer_over_ui: bool,
    /// Screen area not covered by the side/top/bottom panels (min x, min y, max x, max y).
    pub viewport_rect: Option<[f32; 4]>,
    pub keyboard_busy: bool,
    /// Explorer item being dragged toward the viewport.
    pub dragging: Option<Placeable>,
    /// Explorer item double-clicked: place it where the camera looks.
    pub place_at_view: Option<Placeable>,
    /// Point under the cursor in map (Source) coordinates.
    pub hover_point: Option<yellowhammer_core::Vec3>,
    /// Where the dragged explorer item would be placed.
    pub drop_origin: Option<yellowhammer_core::Vec3>,
    /// Shape (and face) under the cursor, for material drags.
    pub hover_target: Option<(yellowhammer_core::ObjectId, Option<yellowhammer_core::shapes::FaceRole>)>,
    /// Draw and click trigger volumes (respawn rooms, capture zones...).
    pub show_triggers: bool,
    /// Camera entity the viewport is currently "looking through" (moving the
    /// view moves the camera).
    pub pilot: Option<yellowhammer_core::ObjectId>,
    /// Box selection being dragged (screen rectangle min x, min y, max x, max y).
    pub marquee: Option<[f32; 4]>,
    /// Set when piloting starts, so the view jumps to the camera once.
    pub pilot_enter: bool,
    /// The editor camera's position and angles (Source), updated every frame.
    pub view: Option<(yellowhammer_core::Vec3, yellowhammer_core::Angles)>,
    pub wizard: Option<WizardUi>,
    pub show_open: bool,
    pub show_compile: bool,
    pub show_settings: bool,
    pub show_help: bool,
    pub tab: ExplorerTab,
    pub filter: String,
    pub open_path: String,
    pub tf2_path: String,
    pub quality: Quality,
    pub launch_after: bool,
    pub focus_request: bool,
    pub top_view_request: bool,
    pub angled_view_request: bool,
    /// An inspector drag is in progress (one undo step for the whole drag).
    pub edit_session: bool,
    pub doctor: Option<Vec<(String, Result<String, String>)>>,
    pub grid_view: bool,
    pub tile_size: f32,
    pub show_clutter: bool,
    pub drag_thumb: Option<crate::assets::ThumbKey>,
}

impl UiState {
    /// Is this cursor position over a panel or window? Uses the panel layout
    /// so a click right after the mouse jumps onto a panel is still caught.
    pub fn over_ui(&self, cursor: Option<Vec2>) -> bool {
        if self.pointer_over_ui {
            return true;
        }
        match (cursor, self.viewport_rect) {
            (Some(c), Some([x0, y0, x1, y1])) => c.x < x0 || c.y < y0 || c.x > x1 || c.y > y1,
            _ => false,
        }
    }
}

impl Default for UiState {
    fn default() -> Self {
        UiState {
            pointer_over_ui: false,
            viewport_rect: None,
            keyboard_busy: false,
            dragging: None,
            place_at_view: None,
            hover_point: None,
            drop_origin: None,
            hover_target: None,
            show_triggers: true,
            marquee: None,
            pilot: None,
            pilot_enter: false,
            view: None,
            wizard: None,
            show_open: false,
            show_compile: false,
            show_settings: false,
            show_help: false,
            tab: ExplorerTab::Shapes,
            filter: String::new(),
            open_path: String::new(),
            tf2_path: String::new(),
            quality: Quality::Fast,
            launch_after: true,
            focus_request: false,
            top_view_request: false,
            angled_view_request: false,
            edit_session: false,
            doctor: None,
            grid_view: true,
            tile_size: 84.0,
            show_clutter: false,
            drag_thumb: None,
        }
    }
}

pub enum JobMsg {
    Progress(Progress),
    Done(CompileReport),
}

#[derive(Resource, Default)]
pub struct CompileJob {
    pub running: bool,
    pub log: Vec<String>,
    pub step: String,
    pub result: Option<Result<String, String>>,
    rx: Option<Mutex<mpsc::Receiver<JobMsg>>>,
}

impl CompileJob {
    pub fn start(&mut self, install: Tf2Install, vmf: PathBuf, opts: CompileOptions) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(Mutex::new(rx));
        self.running = true;
        self.log.clear();
        self.result = None;
        self.step = "Starting".into();
        std::thread::spawn(move || {
            let tx2 = tx.clone();
            let report = yellowhammer_compile::compile(&install, &vmf, &opts, &mut |p| {
                let _ = tx2.send(JobMsg::Progress(p));
            });
            let _ = tx.send(JobMsg::Done(report));
        });
    }
}

pub fn poll_compile(mut job: ResMut<CompileJob>) {
    let msgs: Vec<JobMsg> = match &job.rx {
        Some(rx) => rx.lock().map(|r| r.try_iter().collect()).unwrap_or_default(),
        None => return,
    };
    for m in msgs {
        match m {
            JobMsg::Progress(Progress::Step(s)) => {
                job.log.push(format!("==> {s}"));
                job.step = s;
            }
            JobMsg::Progress(Progress::Line(l)) => job.log.push(l),
            JobMsg::Done(r) => {
                job.running = false;
                job.result = Some(if r.success {
                    Ok(r.installed_to.or(r.bsp).map(|p| p.display().to_string()).unwrap_or_default())
                } else {
                    Err(r.problem.unwrap_or_else(|| "Compile failed".into()))
                });
                job.rx = None;
                break;
            }
        }
    }
}
