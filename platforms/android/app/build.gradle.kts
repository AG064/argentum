// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

val rustDebugJniDir = layout.buildDirectory.dir("generated/rustJniLibs/debug")
val rustEvidenceJniDir = layout.buildDirectory.dir("generated/rustJniLibs/evidence")
val rustReleaseJniDir = layout.buildDirectory.dir("generated/rustJniLibs/release")
val windowsHostToolchain = rootProject.projectDir.resolve("cmake/windows-host-toolchain.cmake")
val canonicalBrandIcon = rootProject.projectDir.resolve("../../assets/brand/argentum-512.png")
val mainBrandResDir = layout.buildDirectory.dir("generated/brandRes/main")
val androidTestBrandResDir = layout.buildDirectory.dir("generated/brandRes/androidTest")

// The icons and marks of the window. The phone shows the same ones.
val screenAssetsDir = layout.buildDirectory.dir("generated/screenAssets")
val syncScreenAssets by tasks.registering(Sync::class) {
    from(rootProject.projectDir.resolve("../../crates/argentum-desktop/assets")) {
        include("icons/**", "brands/**", "logo.png")
    }
    into(screenAssetsDir)
}

val syncMainBrandIcon by tasks.registering(Sync::class) {
    from(canonicalBrandIcon)
    into(mainBrandResDir.map { it.dir("drawable") })
    rename { "ic_argentum.png" }
}

val syncAndroidTestBrandIcon by tasks.registering(Sync::class) {
    from(canonicalBrandIcon)
    into(androidTestBrandResDir.map { it.dir("drawable") })
    rename { "ic_argentum.png" }
}

// On-device inference is optional. Pass -PonDeviceInference=true to build the
// llama.cpp engine into the app; it needs Vulkan C++ headers (VULKAN_INCLUDE_DIR).
val onDeviceInferenceArgs: Array<String> =
    if (providers.gradleProperty("onDeviceInference").orNull == "true") {
        arrayOf("--features", "on-device-inference")
    } else {
        emptyArray()
    }

// -Psample=true shows samples in place of a project, for pictures and tests of the screens.
val sampleArgs: Array<String> =
    if (providers.gradleProperty("sample").orNull == "true") {
        arrayOf("--features", "sample")
    } else {
        emptyArray()
    }

fun abis(property: String): List<String> =
    (providers.gradleProperty(property).orNull ?: "arm64-v8a,x86_64")
        .split(",").map { it.trim() }.filter { it.isNotEmpty() }

// Debug builds make both ABIs unless -PdebugAbis names fewer, such as x86_64
// for the emulator tests.
val debugAbis = abis("debugAbis")
val debugAbiArgs = debugAbis.flatMap { listOf("-t", it) }.toTypedArray()

// -PuiTests=true runs the emulator UI tests on the debug APK. Without it, the
// instrumentation is the on-device inference evidence suite on the evidence build.
val uiTests = providers.gradleProperty("uiTests").orNull == "true"

val buildRustDebug by tasks.registering(Exec::class) {
    workingDir(rootProject.projectDir.resolve("../.."))
    environment("CARGO_BUILD_JOBS", "1")
    val androidHome = providers.environmentVariable("ANDROID_HOME").get()
    environment("ANDROID_JAR", file("$androidHome/platforms/android-36/android.jar"))
    if (System.getProperty("os.name").startsWith("Windows")) {
        environment("GGML_VULKAN_SHADERS_GEN_TOOLCHAIN", windowsHostToolchain.absolutePath)
    }
    commandLine(
        "cargo", "ndk", *debugAbiArgs,
        "-P", "28",
        "-o", rustDebugJniDir.get().asFile.absolutePath,
        "build", "-p", "argentum-android", "--lib", "--locked",
        *onDeviceInferenceArgs, *sampleArgs
    )
}

val buildRustEvidence by tasks.registering(Exec::class) {
    workingDir(rootProject.projectDir.resolve("../.."))
    environment("CARGO_BUILD_JOBS", "1")
    val androidHome = providers.environmentVariable("ANDROID_HOME").get()
    environment("ANDROID_JAR", file("$androidHome/platforms/android-36/android.jar"))
    if (System.getProperty("os.name").startsWith("Windows")) {
        environment("GGML_VULKAN_SHADERS_GEN_TOOLCHAIN", windowsHostToolchain.absolutePath)
    }
    commandLine(
        "cargo", "ndk", "-t", "arm64-v8a", "-t", "x86_64",
        "-P", "28",
        "-o", rustEvidenceJniDir.get().asFile.absolutePath,
        "build", "-p", "argentum-android", "--lib", "--locked",
        "--features", "android-inference-test-hook"
    )
}

// The release APK ships the ABIs in -PreleaseAbis (default arm64-v8a,x86_64).
// The release workflow passes arm64-v8a so the published APK is arm64 only.
val releaseAbis = abis("releaseAbis")
val releaseAbiArgs = releaseAbis.flatMap { listOf("-t", it) }.toTypedArray()

val buildRustRelease by tasks.registering(Exec::class) {
    workingDir(rootProject.projectDir.resolve("../.."))
    environment("CARGO_BUILD_JOBS", "1")
    val androidHome = providers.environmentVariable("ANDROID_HOME").get()
    environment("ANDROID_JAR", file("$androidHome/platforms/android-36/android.jar"))
    if (System.getProperty("os.name").startsWith("Windows")) {
        environment("GGML_VULKAN_SHADERS_GEN_TOOLCHAIN", windowsHostToolchain.absolutePath)
    }
    commandLine(
        "cargo", "ndk", *releaseAbiArgs,
        "-P", "28",
        "-o", rustReleaseJniDir.get().asFile.absolutePath,
        "build", "-p", "argentum-android", "--lib", "--release", "--locked",
        *onDeviceInferenceArgs
    )
}

android {
    // For diagnosing native crashes: keep symbols so Rust backtraces have names.
    if (providers.gradleProperty("keepNativeSymbols").orNull == "true") {
        packaging.jniLibs.keepDebugSymbols.add("**/*.so")
    }
    namespace = "com.argentum"
    compileSdk = 36
    ndkVersion = "27.0.12077973"

    defaultConfig {
        applicationId = "com.argentum"
        minSdk = 28
        targetSdk = 36
        versionCode = 9
        versionName = "0.2.0-rc.1"
        testApplicationId = "com.argentum.test"
        testInstrumentationRunner = if (uiTests) {
            "com.argentum.uitest.ArgentumUiInstrumentation"
        } else {
            "com.argentum.bridge.ArgentumInferenceInstrumentation"
        }
    }

    // Compose brings native code for every kind of phone. Without these filters the APK
    // would also install on phones that Argentum's own library is not built for.
    buildTypes {
        getByName("debug") {
            ndk.abiFilters += debugAbis
        }
        getByName("release") {
            ndk.abiFilters += releaseAbis
        }
        create("evidence") {
            initWith(getByName("debug"))
            ndk.abiFilters.clear()
            ndk.abiFilters += listOf("arm64-v8a", "x86_64")
            isDebuggable = true
            matchingFallbacks += listOf("debug")
        }
    }
    testBuildType = if (uiTests) "debug" else "evidence"

    sourceSets.getByName("debug").jniLibs.directories.add(rustDebugJniDir.get().asFile.absolutePath)
    sourceSets.getByName("evidence").jniLibs.directories.add(rustEvidenceJniDir.get().asFile.absolutePath)
    sourceSets.getByName("release").jniLibs.directories.add(rustReleaseJniDir.get().asFile.absolutePath)
    sourceSets.getByName("main").res.directories.add(mainBrandResDir.get().asFile.absolutePath)
    sourceSets.getByName("androidTest").res.directories.add(androidTestBrandResDir.get().asFile.absolutePath)

    sourceSets.getByName("main").assets.directories.add(screenAssetsDir.get().asFile.absolutePath)

    buildFeatures {
        compose = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    java {
        toolchain {
            languageVersion = JavaLanguageVersion.of(17)
        }
    }
}

dependencies {
    // Layout, touch and text. How things look is our own, so no component library is used.
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.compose.foundation:foundation:1.7.6")
}

tasks.matching {
    it.name == "preDebugBuild"
        || it.name == "mergeDebugJniLibFolders"
        || it.name == "mergeDebugNativeLibs"
}.configureEach {
    dependsOn(buildRustDebug)
}

tasks.matching {
    it.name == "preReleaseBuild"
        || it.name == "mergeReleaseJniLibFolders"
        || it.name == "mergeReleaseNativeLibs"
}.configureEach {
    dependsOn(buildRustRelease)
}

tasks.matching {
    it.name == "preEvidenceBuild"
        || it.name == "mergeEvidenceJniLibFolders"
        || it.name == "mergeEvidenceNativeLibs"
}.configureEach {
    dependsOn(buildRustEvidence)
}

tasks.matching {
    it.name == "preBuild" || it.name.contains("Resources") || it.name.contains("Assets")
}.configureEach {
    if (name != syncScreenAssets.name) {
        dependsOn(syncMainBrandIcon, syncAndroidTestBrandIcon, syncScreenAssets)
    }
}
