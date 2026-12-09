//! Yellowhammer core: the engine-independent part of the TF2 map editor.
//!
//! * [`document`] – the editable map (objects, settings)
//! * [`shapes`]   – brush primitives (block, ramp, stairs, cylinder)
//! * [`wizard`]   – guided "new map" generation for KOTH and CTF
//! * [`validate`] – plain-language pre-compile checks (leaks, missing entities)
//! * [`export`]   – VMF writer
//! * [`project`]  – `.yhmap` save/load
//! * [`install`], [`vpk`], [`assets`] – finding TF2 and listing its content
//!
//! Everything here is plain std Rust with no GUI dependency, so the CLI, the
//! editor and tests all share it.

pub mod assets;
pub mod carve;
pub mod catalog;
pub mod document;
pub mod export;
pub mod footprint;
pub mod geom;
pub mod ground;
pub mod install;
pub mod lights;
pub mod objectives;
pub mod project;
pub mod shapes;
pub mod validate;
pub mod vpk;
pub mod vtf;
pub mod wizard;

pub use document::{GameMode, MapDocument, MapObject, ObjectId, ObjectKind, Team, Transform};
pub use geom::{Aabb, Angles, Vec3};
