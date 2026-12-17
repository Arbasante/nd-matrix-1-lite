//! Linux: the library stays loaded until the host ends. Its threads (loading, freeing, rendering) may
//! still run when the last instance is gone. Windows pins itself at run time, see `lib.rs`.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-cdylib-link-arg=-Wl,-z,nodelete");
    }
}
