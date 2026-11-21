//! Render thumbnails for assets in a loose game folder:
//! `cargo run -p yellowhammer-assets --example thumbs -- <root> <out_dir> <asset>...`
//! Assets ending in .mdl are models; anything else is a material name.
use yellowhammer_assets::{thumbs, Assets, GameFs};
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let assets = Assets::new(GameFs::from_parts(vec![PathBuf::from(&args[0])], &[]));
    let out = PathBuf::from(&args[1]);
    std::fs::create_dir_all(&out).unwrap();
    for a in &args[2..] {
        let name = a.replace('/', "_");
        let t = std::time::Instant::now();
        let img = if a.ends_with(".mdl") {
            match yellowhammer_assets::load_model(&assets.fs, a) {
                Some(m) => {
                    let mats: Vec<_> = m
                        .parts
                        .iter()
                        .map(|p| {
                            format!(
                                "{}{}",
                                p.material,
                                if assets.fs.exists(&yellowhammer_assets::fs::material_path(&p.material)) {
                                    ""
                                } else {
                                    " (MISSING)"
                                }
                            )
                        })
                        .collect();
                    println!(
                        "{a}: {} tris, bounds {:?}..{:?}, materials {:?}",
                        m.triangle_count(),
                        m.min,
                        m.max,
                        mats
                    );
                }
                None => println!("{a}: FAILED to load"),
            }
            thumbs::model_thumbnail(&assets, a, 160)
        } else {
            let m = yellowhammer_assets::load_material(&assets.fs, a);
            println!("{a}: {:?}", m);
            thumbs::material_thumbnail(&assets, a, 160)
        };
        match img {
            Some(i) => {
                i.save(out.join(format!("{name}.png"))).unwrap();
                println!("  -> {:?}", t.elapsed());
            }
            None => println!("  no thumbnail"),
        }
    }
}
