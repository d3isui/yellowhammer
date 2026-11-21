//! List files in a VPK: `cargo run -p yellowhammer-core --example vpk_list -- <x_dir.vpk> [prefix]`
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let vpk = yellowhammer_core::vpk::Vpk::open(&args[0]).expect("open vpk");
    let prefix = args.get(1).map(String::as_str).unwrap_or("");
    for (path, e) in vpk.entries.range(prefix.to_string()..).take_while(|(k, _)| k.starts_with(prefix)) {
        println!("{path}\t{}\t{}", e.archive_index, e.length as usize + e.preload.len());
    }
}
