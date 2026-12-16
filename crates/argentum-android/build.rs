// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Android only: links a small C++ shim for a libc++ function that the
//! prebuilt Skia library needs and the NDK runtime lacks. See
//! `native/hash_memory_shim.cpp`.

fn main() {
    println!("cargo:rerun-if-changed=native/hash_memory_shim.cpp");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android") {
        return;
    }
    cc::Build::new()
        .cpp(true)
        .cpp_link_stdlib(None)
        .file("native/hash_memory_shim.cpp")
        .link_lib_modifier("+whole-archive")
        .compile("argentum_hash_memory_shim");
}
