use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn collect_html_templates(base: &Path, dir: &Path, entries: &mut Vec<(String, String)>) {
    println!("cargo:rerun-if-changed={}", dir.display());

    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };

    let mut paths: Vec<PathBuf> = read_dir.filter_map(|e| e.ok().map(|entry| entry.path())).collect();
    paths.sort();

    for path in paths {
        if path.is_dir() {
            collect_html_templates(base, &path, entries);
        } else if path.extension().and_then(|s| s.to_str()) == Some("html") {
            println!("cargo:rerun-if-changed={}", path.display());
            if let Ok(rel) = path.strip_prefix(base) {
                let rel_name = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                let manifest_rel = format!("/templates/{}", rel_name);
                entries.push((rel_name, manifest_rel));
            }
        }
    }
}

fn main() {
    let templates_dir = Path::new("templates");
    let mut entries = Vec::new();
    collect_html_templates(templates_dir, templates_dir, &mut entries);
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let out_dir = env::var("OUT_DIR").expect("OUT_DIR must be set by Cargo");
    let dest_path = Path::new(&out_dir).join("embedded_templates.rs");
    let mut out = fs::File::create(&dest_path).expect("failed to create embedded_templates.rs");

    writeln!(out, "pub const EMBEDDED_TEMPLATES: &[(&str, &str)] = &[").unwrap();
    for (rel_name, manifest_rel) in entries {
        writeln!(
            out,
            "    ({:?}, include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), {:?}))),",
            rel_name, manifest_rel
        )
        .unwrap();
    }
    writeln!(out, "];").unwrap();
}

