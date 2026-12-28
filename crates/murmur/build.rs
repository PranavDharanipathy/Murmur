//! Which libraries Windows may load for this program. People start it from their Downloads folder,
//! where a website may have put a file with the name of one of Windows' own libraries.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=murmur.manifest");
    let of = |name: &str| std::env::var(name).unwrap_or_default();
    if of("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    // What the program names as its libraries comes from Windows' own folder, never from the folder
    // of the program. For what is loaded later: system::only_windows_own_libraries
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    // With a manifest inside, a file murmur.exe.manifest or a folder murmur.exe.local beside the
    // program changes nothing
    let manifest = std::path::Path::new(&of("CARGO_MANIFEST_DIR")).join("murmur.manifest");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", manifest.display());
}
