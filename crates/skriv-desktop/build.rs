//! Compiles the app icon and version details into the Windows executable.
//! Cross-compiling from Linux needs `llvm-rc` on PATH (scripts/dev.sh adds it).

fn main() {
    println!("cargo:rerun-if-changed=assets/skriv.rc");
    println!("cargo:rerun-if-changed=assets/skriv.ico");
    println!("cargo:rerun-if-changed=assets/skriv-dark.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile(
            "assets/skriv.rc",
            embed_resource::ParamsIncludeDirs(["assets"]),
        )
        .manifest_optional()
        .expect("could not compile assets/skriv.rc (is llvm-rc on PATH?)");
    }
}
