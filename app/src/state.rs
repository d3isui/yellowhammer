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
    /// Copied objects (Ctrl+C), as they were when copied.
    pub clipboard: Vec<yellowhammer_core::MapObject>,
    /// How many of those were selected (the rest are openings that came along).
    pub clipboard_picked: usize,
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

    /// Select this object, and everything grouped with it (or nothing).
    pub fn select(&mut self, id: Option<ObjectId>) {
        self.selection = id;
        self.multi.clear();
        self.expand_groups();
    }

    /// Select just this object, even if it's part of a group.
    pub fn select_single(&mut self, id: Option<ObjectId>) {
        self.selection = id;
        self.multi.clear();
    }

    /// Grows the selection to whole groups.
    fn expand_groups(&mut self) {
        let Some(doc) = &self.doc else { return };
        let sets: Vec<u32> = self.selected().iter().filter_map(|id| doc.get(*id)).map(|o| o.set).filter(|s| *s != 0).collect();
        if sets.is_empty() {
            return;
        }
        let more: Vec<ObjectId> = doc.objects.iter().filter(|o| sets.contains(&o.set)).map(|o| o.id).collect();
        for id in more {
            if !self.is_selected(id) {
                self.multi.push(id);
            }
        }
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
            self.expand_groups();
        } else {
            self.multi.push(id);
            self.expand_groups();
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
        self.expand_groups();
    }

    /// Selected objects that may be moved (not locked).
    pub fn movable_selected(&self) -> Vec<ObjectId> {
        let Some(doc) = &self.doc else { return vec![] };
        self.selected()
            .into_iter()
            .filter(|id| doc.get(*id).is_some_and(|o| !o.locked))
            .collect()
    }

    /// The cut-outs that belong to `ids`: each hole goes with the thing it
    /// cuts the most out of. A door goes where its wall goes, a tunnel where
    /// its hill goes; a pit in the ground stays put.
    pub fn riders(&self, ids: &[ObjectId]) -> Vec<ObjectId> {
        let Some(doc) = &self.doc else { return vec![] };
        if !ids.iter().filter_map(|id| doc.get(*id)).any(|o| !o.locked && yellowhammer_core::carve::can_be_cut(doc, o)) {
            return vec![];
        }
        doc.objects
            .iter()
            .filter(|h| h.is_hole() && !h.locked && !ids.contains(&h.id))
            .filter(|h| yellowhammer_core::carve::host(doc, h.id).is_some_and(|host| ids.contains(&host)))
            .map(|h| h.id)
            .collect()
    }

    /// The movable selection, plus the cut-outs that go with it.
    pub fn moving(&self) -> Vec<ObjectId> {
        let mut ids = self.movable_selected();
        let riders = self.riders(&ids);
        ids.extend(riders);
        ids
    }

    /// `riders` follow an object that went from one place to another: the same
    /// slide, and the same turn about where the object stood.
    pub fn carry(&mut self, riders: &[ObjectId], from: &yellowhammer_core::Transform, to: &yellowhammer_core::Transform) {
        let turn = to.angles.yaw - from.angles.yaw;
        let rot = yellowhammer_core::Angles::yaw(turn);
        let Some(doc) = self.doc.as_mut() else { return };
        for id in riders {
            if let Some(o) = doc.get_mut(*id) {
                let rel = o.transform.origin - from.origin;
                let r = if turn.abs() > 1e-9 { rot.rotate(rel) } else { rel };
                let p = to.origin + r;
                o.transform.origin = yellowhammer_core::Vec3::new((p.x * 1000.0).round() / 1000.0, (p.y * 1000.0).round() / 1000.0, (p.z * 1000.0).round() / 1000.0);
                o.transform.angles.yaw = (o.transform.angles.yaw + turn).rem_euclid(360.0);
            }
        }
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
        // one thing turns on the spot; several turn about their (snapped) middle
        let c = if ids.len() == 1 {
            origins[0]
        } else {
            yellowhammer_core::Vec3::new(snap((lo.x + hi.x) / 2.0), snap((lo.y + hi.y) / 2.0), 0.0)
        };
        let turn = yellowhammer_core::Angles::yaw(degrees);
        let mut ids = ids;
        ids.extend(self.riders(&ids));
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
        // the openings cut in something go with it
        let riders = self.riders(&ids);
        self.checkpoint();
        if let Some(d) = &mut self.doc {
            for id in ids.iter().chain(&riders) {
                d.remove(*id);
            }
        }
        self.select(None);
        self.structure_version += 1;
        self.status = match (ids.len(), skipped) {
            (1, 0) if !riders.is_empty() => "Deleted, along with the openings cut in it.".into(),
            (1, 0) => "Deleted.".into(),
            (n, 0) => format!("Deleted {n} objects."),
            (n, k) => format!("Deleted {n} objects ({k} locked ones were kept)."),
        };
    }

    /// Adds copies of `originals`, moved by `offset`, and selects them.
    /// Copies of things that were grouped together stay grouped (as a new group).
    /// The first `picked` are what was selected; the rest are openings that
    /// came along, and their copies aren't selected.
    fn insert_copies(&mut self, originals: &[yellowhammer_core::MapObject], picked: usize, offset: yellowhammer_core::Vec3) -> Vec<ObjectId> {
        let Some(d) = &mut self.doc else { return vec![] };
        let mut next_set = d.objects.iter().map(|o| o.set).max().unwrap_or(0);
        let mut remap: Vec<(u32, u32)> = Vec::new();
        let mut copies = Vec::new();
        for o in originals {
            let mut c = o.clone();
            c.transform.origin += offset;
            c.locked = false;
            if !c.name.ends_with(" copy") {
                c.name = format!("{} copy", c.name);
            }
            if c.set != 0 {
                let old = c.set;
                c.set = match remap.iter().find(|(from, _)| *from == old) {
                    Some((_, to)) => *to,
                    None => {
                        next_set += 1;
                        remap.push((old, next_set));
                        next_set
                    }
                };
            }
            copies.push(d.add(c));
        }
        for c in &copies {
            self.touched.insert(*c);
        }
        let picked = &copies[..picked.min(copies.len())];
        self.selection = None;
        self.multi.clear();
        self.select_many(picked, false);
        picked.to_vec()
    }

    /// The movable selection, then the cut-outs that go with it.
    fn movable_objects(&self) -> Vec<yellowhammer_core::MapObject> {
        let Some(doc) = &self.doc else { return vec![] };
        self.moving().iter().filter_map(|id| doc.get(*id).cloned()).collect()
    }

    pub fn duplicate_selected(&mut self) {
        let originals = self.movable_objects();
        if originals.is_empty() {
            if self.selection.is_some() {
                self.status = "Locked pieces (the hull, the payload cart) can't be duplicated; drag a Wall or Block from Shapes instead.".into();
            }
            return;
        }
        let g = self.grid().max(16.0) * 2.0;
        self.checkpoint();
        let picked = self.movable_selected().len();
        let copies = self.insert_copies(&originals, picked, yellowhammer_core::Vec3::new(g, g, 0.0));
        self.status = match copies.len() {
            1 => "Duplicated. Drag the copy where you want it.".into(),
            n => format!("Duplicated {n} objects. Drag any of them to move the copies together."),
        };
    }

    /// Ctrl+C.
    pub fn copy_selected(&mut self) {
        let objs = self.movable_objects();
        if objs.is_empty() {
            return;
        }
        self.clipboard_picked = self.movable_selected().len();
        self.status = match self.clipboard_picked {
            1 => "Copied. Ctrl+V pastes it under the cursor.".into(),
            n => format!("Copied {n} objects. Ctrl+V pastes them under the cursor."),
        };
        self.clipboard = objs;
    }

    /// Ctrl+V: paste what was copied, centred on `at` (or beside the originals).
    pub fn paste(&mut self, at: Option<yellowhammer_core::Vec3>) {
        if self.clipboard.is_empty() || self.doc.is_none() {
            return;
        }
        let objs = self.clipboard.clone();
        let picked = self.clipboard_picked.clamp(1, objs.len());
        let g = self.grid().max(1.0);
        let (mut lo, mut hi) = (objs[0].transform.origin, objs[0].transform.origin);
        for o in &objs[..picked] {
            lo = lo.min(o.transform.origin);
            hi = hi.max(o.transform.origin);
        }
        let offset = match at {
            Some(p) => {
                let snap = |v: f64| (v / g).round() * g;
                yellowhammer_core::Vec3::new(snap(p.x - (lo.x + hi.x) / 2.0), snap(p.y - (lo.y + hi.y) / 2.0), 0.0)
            }
            None => yellowhammer_core::Vec3::new(g.max(16.0) * 2.0, g.max(16.0) * 2.0, 0.0),
        };
        self.checkpoint();
        let n = self.insert_copies(&objs, picked, offset).len();
        self.status = if n == 1 { "Pasted.".into() } else { format!("Pasted {n} objects.") };
    }

    /// Move the movable selection by `delta` (arrow keys, PageUp/PageDown).
    pub fn nudge(&mut self, delta: yellowhammer_core::Vec3) {
        let ids = self.moving();
        if ids.is_empty() {
            return;
        }
        self.checkpoint();
        if let Some(d) = &mut self.doc {
            for id in &ids {
                if let Some(o) = d.get_mut(*id) {
                    o.transform.origin += delta;
                }
            }
        }
        self.moved();
    }

    /// Ctrl+G: make the selection one group.
    pub fn group_selected(&mut self) {
        let ids = self.movable_selected();
        if ids.len() < 2 {
            self.status = "Select two or more things to group them (Shift+click, or drag a box round them).".into();
            return;
        }
        self.checkpoint();
        if let Some(d) = &mut self.doc {
            d.group_objects(&ids);
        }
        self.status = format!("Grouped {} objects: click any of them to select them all. Ctrl+Shift+G splits them up again.", ids.len());
    }

    /// Ctrl+Shift+G.
    pub fn ungroup_selected(&mut self) {
        let ids = self.selected();
        let grouped = self.doc.as_ref().is_some_and(|d| ids.iter().any(|id| d.get(*id).is_some_and(|o| o.set != 0)));
        if !grouped {
            self.status = "Nothing here is grouped.".into();
            return;
        }
        self.checkpoint();
        let n = self.doc.as_mut().map(|d| d.ungroup_objects(&ids)).unwrap_or(0);
        self.status = format!("Ungrouped {n} objects.");
    }

    /// Is anything in the selection part of a group?
    pub fn selection_grouped(&self) -> bool {
        self.doc
            .as_ref()
            .is_some_and(|d| self.selected().iter().any(|id| d.get(*id).is_some_and(|o| o.set != 0)))
    }

    /// Are the selected shapes holes? `None` if no plain shape is selected.
    pub fn selection_is_hole(&self) -> Option<bool> {
        let doc = self.doc.as_ref()?;
        let mut any = None;
        for id in self.movable_selected() {
            if let Some(yellowhammer_core::ObjectKind::Brush(b)) = doc.get(id).map(|o| &o.kind) {
                if b.class.is_none() || b.class.as_deref() == Some("func_detail") {
                    any = Some(any.unwrap_or(true) && b.hole);
                }
            }
        }
        any
    }

    /// Turn the selected shapes into holes (cut-outs) or back into solids.
    pub fn set_hole(&mut self, hole: bool) {
        let Some(doc) = &self.doc else { return };
        let ids: Vec<ObjectId> = self
            .movable_selected()
            .into_iter()
            .filter(|id| {
                matches!(doc.get(*id).map(|o| &o.kind), Some(yellowhammer_core::ObjectKind::Brush(b))
                    if b.hole != hole && (b.class.is_none() || b.class.as_deref() == Some("func_detail")))
            })
            .collect();
        if ids.is_empty() {
            if self.selection.is_some() && self.selection_is_hole().is_none() {
                self.status = "Only shapes can be holes (not props, items or zones).".into();
            }
            return;
        }
        self.checkpoint();
        let mut dug = false;
        if let Some(d) = &mut self.doc {
            for id in &ids {
                if let Some(o) = d.get_mut(*id) {
                    let below = o.transform.origin.z < -1.0;
                    if let yellowhammer_core::ObjectKind::Brush(b) = &mut o.kind {
                        b.hole = hole;
                        if hole {
                            // holes are plain cut-outs, not detail brushes
                            b.class = None;
                        }
                    }
                    dug |= hole && below;
                }
            }
            if dug {
                dug = yellowhammer_core::ground::ensure_diggable(d);
            }
        }
        for id in &ids {
            self.touch(*id);
        }
        if dug {
            self.structure_version += 1;
        }
        self.status = if hole {
            "Now a hole: it cuts an opening in whatever it overlaps. Press S to make it solid again.".into()
        } else {
            "Solid again.".into()
        };
    }

    /// D: let the selection fall (or rise) to rest on whatever is under it.
    pub fn drop_to_floor(&mut self) {
        let ids = self.movable_selected();
        let Some(doc) = &self.doc else { return };
        if ids.is_empty() {
            return;
        }
        // lowest point of the selection, and the surface under its middle
        let boxes: Vec<yellowhammer_core::Aabb> = ids.iter().filter_map(|id| doc.get(*id)).map(crate::scene::object_bounds).collect();
        let Some(all) = boxes.into_iter().reduce(|a, b| yellowhammer_core::Aabb::new(a.min.min(b.min), a.max.max(b.max))) else { return };
        let probe = yellowhammer_core::Vec3::new(all.center().x, all.center().y, all.min.z + 1.0);
        // look for a floor that isn't part of the selection itself
        let hits = crate::picking::raycast(doc, probe + yellowhammer_core::Vec3::new(0.0, 0.0, 4096.0), yellowhammer_core::Vec3::new(0.0, 0.0, -1.0), crate::picking::Purpose::Surface);
        let floor = hits
            .iter()
            .filter(|h| !ids.contains(&h.id) && h.normal.z > 0.5 && h.point.z <= all.min.z + 4096.0)
            .map(|h| h.point.z)
            .filter(|z| *z <= all.max.z)
            .fold(f64::NEG_INFINITY, f64::max);
        let floor = if floor.is_finite() { floor } else { 0.0 };
        let dz = floor - all.min.z;
        if dz.abs() < 1e-6 {
            self.status = "Already resting on the surface below.".into();
            return;
        }
        self.nudge(yellowhammer_core::Vec3::new(0.0, 0.0, dz));
        self.status = "Dropped onto the surface below.".into();
    }

    /// Line the selected objects up. `axis`: 0 = X, 1 = Y, 2 = height.
    /// `side`: -1 = low edges, 0 = centres, 1 = high edges.
    pub fn align_selected(&mut self, axis: usize, side: i8) {
        let ids = self.movable_selected();
        let Some(doc) = &self.doc else { return };
        if ids.len() < 2 {
            self.status = "Select two or more things to line them up.".into();
            return;
        }
        let boxes: Vec<(ObjectId, yellowhammer_core::Aabb)> = ids.iter().filter_map(|id| doc.get(*id).map(|o| (*id, crate::scene::object_bounds(o)))).collect();
        let comp = |v: yellowhammer_core::Vec3| [v.x, v.y, v.z][axis];
        let at = |b: &yellowhammer_core::Aabb| match side {
            -1 => comp(b.min),
            1 => comp(b.max),
            _ => comp(b.center()),
        };
        let all = boxes.iter().map(|b| b.1).reduce(|a, b| yellowhammer_core::Aabb::new(a.min.min(b.min), a.max.max(b.max))).unwrap();
        let target = at(&all);
        self.checkpoint();
        if let Some(d) = &mut self.doc {
            for (id, b) in &boxes {
                let delta = target - at(b);
                if let Some(o) = d.get_mut(*id) {
                    match axis {
                        0 => o.transform.origin.x += delta,
                        1 => o.transform.origin.y += delta,
                        _ => o.transform.origin.z += delta,
                    }
                }
            }
        }
        self.moved();
        self.status = format!("Lined up {} objects.", boxes.len());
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
    /// Rooms, cut-outs and ground: the pieces buildings and tunnels are made of.
    Build,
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
    /// Which way it would face (doors turn to the wall they're dropped on).
    pub drop_yaw: f64,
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
    /// Look at the middle of the view from this direction (Source space,
    /// pointing from what's looked at toward the camera): the view cube.
    pub view_dir_request: Option<yellowhammer_core::Vec3>,
    /// An inspector drag is in progress (one undo step for the whole drag).
    pub edit_session: bool,
    pub doctor: Option<Vec<(String, Result<String, String>)>>,
    pub grid_view: bool,
    pub tile_size: f32,
    pub show_clutter: bool,
    pub drag_thumb: Option<crate::assets::ThumbKey>,
    /// Cutaway: hide everything above this height, to see and work inside
    /// buildings and tunnels (`None`: show the whole map).
    pub cut_height: Option<f64>,
    /// The cutaway height last used (what C brings back).
    pub last_cut: f64,
    /// Handles on the selected object (see [`crate::handles`]).
    pub handles: Vec<crate::handles::Handle>,
    pub readouts: Vec<crate::handles::Readout>,
    /// Handle under the cursor, and the one being dragged.
    pub hot_handle: Option<crate::handles::HandleKind>,
    pub active_handle: Option<crate::handles::HandleKind>,
    pub theme_installed: bool,
    /// The one-line hint under the map view.
    pub show_hints: bool,
    /// Glide between views (off: jump straight there, for anyone who finds
    /// the movement unpleasant).
    pub smooth_views: bool,
    /// The getting-started card (until dismissed once).
    pub show_tips: bool,
    /// The list of problems above the status line.
    pub show_problems: bool,
    /// Zoom steps asked for by the on-screen buttons.
    pub zoom_request: f32,
}

fn tips_marker() -> PathBuf {
    install::data_dir().join("tips_seen")
}

/// The getting-started tips were dismissed: don't show them at startup again.
pub fn remember_tips_seen() {
    let p = tips_marker();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(p, "1");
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
            drop_yaw: 0.0,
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
            tab: ExplorerTab::Build,
            filter: String::new(),
            open_path: String::new(),
            tf2_path: String::new(),
            quality: Quality::Fast,
            launch_after: true,
            focus_request: false,
            top_view_request: false,
            angled_view_request: false,
            view_dir_request: None,
            edit_session: false,
            doctor: None,
            grid_view: true,
            tile_size: 84.0,
            show_clutter: false,
            drag_thumb: None,
            cut_height: None,
            last_cut: 160.0,
            handles: Vec::new(),
            readouts: Vec::new(),
            hot_handle: None,
            active_handle: None,
            theme_installed: false,
            show_hints: true,
            smooth_views: true,
            show_tips: !tips_marker().exists(),
            show_problems: true,
            zoom_request: 0.0,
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
