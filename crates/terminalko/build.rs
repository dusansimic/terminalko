//! Build-time asset pipeline: blueprint -> .ui -> gresource, plus a compiled
//! GSettings schema so that an uninstalled `cargo run` works.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

fn main() {
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is set by cargo"));
    let manifest_dir =
        PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo"));
    let repo_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("crate is at <repo>/crates/<name>")
        .to_path_buf();

    emit_constants();
    let ui_dir = compile_blueprints(&repo_root, &out_dir);
    compile_resources(&repo_root, &ui_dir, &out_dir);
    compile_schemas(&repo_root, &out_dir);
}

/// Values meson overrides at build time. The defaults keep a bare `cargo run`
/// working, with a distinct app ID so a dev build never hijacks the installed
/// one over D-Bus.
fn emit_constants() {
    for var in ["TK_APP_ID", "TK_VERSION", "TK_PKGDATADIR"] {
        println!("cargo::rerun-if-env-changed={var}");
    }

    let app_id =
        env::var("TK_APP_ID").unwrap_or_else(|_| "me.dusansimic.terminalko.Devel".to_owned());
    let version = env::var("TK_VERSION")
        .or_else(|_| env::var("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION is set by cargo");
    let pkgdatadir = env::var("TK_PKGDATADIR").unwrap_or_default();

    println!("cargo::rustc-env=TK_APP_ID={app_id}");
    println!("cargo::rustc-env=TK_VERSION={version}");
    println!("cargo::rustc-env=TK_PKGDATADIR={pkgdatadir}");
}

fn compile_blueprints(repo_root: &Path, out_dir: &Path) -> PathBuf {
    let blp_dir = repo_root.join("ui");
    let ui_dir = out_dir.join("ui");
    fs::create_dir_all(&ui_dir).expect("create OUT_DIR/ui");

    let mut inputs: Vec<PathBuf> = fs::read_dir(&blp_dir)
        .expect("read ui/")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "blp"))
        .collect();
    inputs.sort();
    assert!(!inputs.is_empty(), "no .blp files in {}", blp_dir.display());

    for input in &inputs {
        println!("cargo::rerun-if-changed={}", input.display());
    }

    let status = Command::new("blueprint-compiler")
        .arg("batch-compile")
        .arg(&ui_dir)
        .arg(&blp_dir)
        .args(&inputs)
        .status()
        .expect("blueprint-compiler not found: dnf install blueprint-compiler");
    assert!(status.success(), "blueprint-compiler failed");

    ui_dir
}

fn compile_resources(repo_root: &Path, ui_dir: &Path, out_dir: &Path) {
    let manifest = repo_root.join("ui/terminalko.gresource.xml");
    println!("cargo::rerun-if-changed={}", manifest.display());

    let status = Command::new("glib-compile-resources")
        .arg("--sourcedir")
        .arg(ui_dir)
        .arg("--target")
        .arg(out_dir.join("terminalko.gresource"))
        .arg(&manifest)
        .status()
        .expect("glib-compile-resources not found: dnf install glib2-devel");
    assert!(status.success(), "glib-compile-resources failed");
}

/// Compiles the schema into OUT_DIR/schemas. `main` points
/// GSETTINGS_SCHEMA_DIR there in debug builds; installed builds use the
/// system schema that meson installs.
fn compile_schemas(repo_root: &Path, out_dir: &Path) {
    let data_dir = repo_root.join("data");
    let schema_dir = out_dir.join("schemas");
    fs::create_dir_all(&schema_dir).expect("create OUT_DIR/schemas");

    for entry in fs::read_dir(&data_dir).expect("read data/") {
        let path = entry.expect("read data/ entry").path();
        if path.file_name().is_some_and(|name| {
            name.to_str()
                .is_some_and(|name| name.ends_with(".gschema.xml"))
        }) {
            println!("cargo::rerun-if-changed={}", path.display());
            let dest = schema_dir.join(path.file_name().expect("schema has a file name"));
            fs::copy(&path, &dest).expect("copy schema into OUT_DIR");
        }
    }

    let status = Command::new("glib-compile-schemas")
        .arg(&schema_dir)
        .status()
        .expect("glib-compile-schemas not found: dnf install glib2-devel");
    assert!(status.success(), "glib-compile-schemas failed");
}
