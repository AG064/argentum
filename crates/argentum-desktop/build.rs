// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Gives the Windows program its icon, name and version.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/brand/argentum.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        name_the_program();
    }
}

#[cfg(windows)]
fn name_the_program() {
    let icon = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/brand/argentum.ico")
        .canonicalize()
        .expect("the icon is there");
    let version = std::env::var("CARGO_PKG_VERSION").expect("Cargo gives the version");
    // The icon gets the number 1, where the window looks for it. The task manager
    // shows the description.
    winresource::WindowsResource::new()
        .set_icon(icon.to_str().expect("the path is text"))
        .set("ProductName", "Argentum")
        .set("FileDescription", "Argentum")
        .set("CompanyName", "AG064")
        .set("LegalCopyright", "Copyright (C) 2026 AG064, AGPL-3.0-only")
        .set("OriginalFilename", "argentum-harness.exe")
        .set("ProductVersion", &version)
        .set("FileVersion", &version)
        .compile()
        .expect("the resource compiles");
}
