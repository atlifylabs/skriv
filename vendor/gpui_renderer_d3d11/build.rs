// Post patch: cross-compiling from WSL2 Linux to Windows has no fxc.exe.
// Shaders are embedded from src/shaders.hlsl and compiled at startup with D3DCompile.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/shaders.hlsl");
}
