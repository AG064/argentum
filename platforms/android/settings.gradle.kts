// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

pluginManagement {
    repositories {
        google()
        // Google's mirror of Maven Central. GitHub runners often get HTTP 429
        // from repo.maven.apache.org, so Gradle tries the mirror first.
        maven("https://maven-central.storage-download.googleapis.com/maven2/")
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        // Google's mirror of Maven Central. GitHub runners often get HTTP 429
        // from repo.maven.apache.org, so Gradle tries the mirror first.
        maven("https://maven-central.storage-download.googleapis.com/maven2/")
        mavenCentral()
    }
}

rootProject.name = "ArgentumAndroid"
include(":app")
