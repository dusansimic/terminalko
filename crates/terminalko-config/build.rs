//! Compiles the GSettings schemas into `OUT_DIR` so that tests, and
//! uninstalled builds of the application, have a schema to read.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

fn main() {
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is set by cargo"));
    let manifest_dir =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo"));
    let data_dir = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("crate is at <repo>/crates/<name>")
        .join("data");

    let schema_dir = out_dir.join("schemas");
    fs::create_dir_all(&schema_dir).expect("create OUT_DIR/schemas");

    for entry in fs::read_dir(&data_dir).expect("read data/") {
        let path = entry.expect("read data/ entry").path();
        let is_schema = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".gschema.xml"));

        if is_schema {
            println!("cargo::rerun-if-changed={}", path.display());
            let destination = schema_dir.join(path.file_name().expect("schema has a file name"));
            fs::copy(&path, &destination).expect("copy schema into OUT_DIR");
        }
    }

    let status = Command::new("glib-compile-schemas")
        .arg(&schema_dir)
        .status()
        .expect("glib-compile-schemas not found: dnf install glib2-devel");
    assert!(status.success(), "glib-compile-schemas failed");
}
