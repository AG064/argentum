// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064
//
// The prebuilt Skia 0.157 library that Slint 1.19 links was compiled against
// a newer libc++ than the one in the Android NDK. Its std::hash code calls
// std::__ndk1::__hash_memory, which the NDK's static libc++ does not provide,
// so libmain.so failed to load with "cannot locate symbol".
//
// This file supplies that function. It is weak: if the NDK's libc++ ever
// provides a real definition, the linker keeps that one instead. The hash only
// needs to be consistent within the process, because every caller in the
// library goes through this one function.

#include <cstddef>
#include <cstdint>

namespace std {
inline namespace __ndk1 {

__attribute__((weak, visibility("hidden"))) size_t
__hash_memory(const void* data, size_t size) noexcept {
    // 64-bit FNV-1a, truncated to size_t on 32-bit targets.
    const unsigned char* bytes = static_cast<const unsigned char*>(data);
    uint64_t hash = 14695981039346656037ull;
    for (size_t i = 0; i < size; ++i) {
        hash ^= bytes[i];
        hash *= 1099511628211ull;
    }
    return static_cast<size_t>(hash);
}

}  // namespace __ndk1
}  // namespace std
