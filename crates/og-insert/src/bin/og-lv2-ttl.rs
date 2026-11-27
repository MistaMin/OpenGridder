//! `og-lv2-ttl <folder> <stem>`: write the LV2 bundle's Turtle files for the binary `<stem>`.

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, stem] = args.as_slice() else {
        eprintln!("usage: og-lv2-ttl <folder> <stem>");
        std::process::exit(2);
    };
    let plugin = og_insert::NetworkInsert::default();
    openplugin::targets::lv2::write_bundle(&plugin, std::path::Path::new(dir), stem, false)
}
