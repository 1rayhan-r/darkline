pluginManagement {
    includeBuild("build-logic")
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "reader-android"

// :engine is the one seam to the Rust core (JNI); :pages draws pages from it; :app is the chrome.
// Edges only point down: app -> pages -> engine.
include(":engine", ":pages", ":app")
