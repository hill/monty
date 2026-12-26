fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The machine recurses into itself when a function written in Rust calls
    // back into a program, and the usual megabyte holds few of those. Its own
    // limit has to be met before the stack ends.
    if std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|a| a == "wasm32") {
        println!("cargo:rustc-link-arg=-zstack-size=16777216");
    }
}
