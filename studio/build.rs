fn main() {
    tauri_build::build();
    if std::env::var("TARGET").is_ok_and(|v| v.ends_with("windows-msvc")) {
        // The portable CRT contains release libraries without optional Microsoft PDBs.
        println!("cargo:rustc-link-arg=/IGNORE:4099");
    }
}
