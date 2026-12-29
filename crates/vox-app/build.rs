use std::fs;
use std::path::Path;

fn main() {
    let version_path = Path::new("VERSION");
    println!("cargo:rerun-if-changed={}", version_path.display());
    let raw_version = fs::read_to_string(version_path).expect("falha ao ler crates/vox-app/VERSION");
    let version = raw_version.trim();
    assert!(!version.is_empty(), "crates/vox-app/VERSION está vazio");
    println!("cargo:rustc-env=VOX_ENGINE_VERSION={version}");
}
