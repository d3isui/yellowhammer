//! Reading TF2 content for the editor: materials (VMT), textures (VTF) and
//! models (MDL/VVD/VTX), plus thumbnails for the asset explorer.
//!
//! Format parsing is done by the `vtf` and `vmdl` crates; this crate adds the
//! game file system (loose files + VPKs), material resolution, a software
//! thumbnail renderer and a disk cache.

pub mod fs;
pub mod material;
pub mod model;
pub mod raster;
pub mod thumbs;

pub use fs::GameFs;
pub use material::{load_material, load_material_with_texture, LoadedMaterial, MaterialInfo};
pub use model::{load_model, ModelData, SubMesh};
pub use thumbs::{Assets, ThumbDisk};

/// The model the game shows for a point entity, if it has one.
pub fn entity_model(classname: &str, keyvalues: &[(String, String)]) -> Option<String> {
    let kv = |k: &str| keyvalues.iter().find(|(kk, _)| kk.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone());
    Some(
        match classname {
            "item_healthkit_small" => "models/items/medkit_small.mdl",
            "item_healthkit_medium" => "models/items/medkit_medium.mdl",
            "item_healthkit_full" => "models/items/medkit_large.mdl",
            "item_ammopack_small" => "models/items/ammopack_small.mdl",
            "item_ammopack_medium" => "models/items/ammopack_medium.mdl",
            "item_ammopack_full" => "models/items/ammopack_large.mdl",
            "item_teamflag" => return Some(kv("flag_model").unwrap_or_else(|| "models/flag/briefcase.mdl".into())),
            "prop_dynamic" | "prop_dynamic_override" | "prop_physics_override" | "prop_physics" => return kv("model"),
            _ => return None,
        }
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pickups_have_models() {
        assert_eq!(
            entity_model("item_healthkit_full", &[]).as_deref(),
            Some("models/items/medkit_large.mdl")
        );
        assert_eq!(entity_model("item_teamflag", &[]).as_deref(), Some("models/flag/briefcase.mdl"));
        assert_eq!(entity_model("info_player_teamspawn", &[]), None);
    }

    #[test]
    fn material_paths() {
        assert_eq!(
            fs::material_path("Dev\\Dev_MeasureGeneric01.vmt"),
            "materials/dev/dev_measuregeneric01.vmt"
        );
        assert_eq!(fs::texture_path("materials/brick/wall"), "materials/brick/wall.vtf");
    }

    #[test]
    fn patch_materials_inherit() {
        let dir = std::env::temp_dir().join(format!("yellowhammer_vmt_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("materials/a")).unwrap();
        std::fs::write(
            dir.join("materials/a/base.vmt"),
            "\"LightmappedGeneric\" { \"$basetexture\" \"a/base\" \"$alphatest\" \"1\" }",
        )
        .unwrap();
        std::fs::write(
            dir.join("materials/a/child.vmt"),
            "\"patch\" { \"include\" \"materials/a/base.vmt\" \"replace\" { \"$basetexture\" \"a/other\" } }",
        )
        .unwrap();
        let fs = GameFs::from_parts(vec![dir.clone()], &[]);
        let m = load_material(&fs, "a/child").unwrap();
        assert_eq!(m.base_texture.as_deref(), Some("a/other"));
        assert!(m.alpha_test);
        assert_eq!(m.shader, "lightmappedgeneric");
        std::fs::remove_dir_all(dir).ok();
    }
}
