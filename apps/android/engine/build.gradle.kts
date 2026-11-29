plugins {
    alias(libs.plugins.reader.library)
}

// The JNI library's name, from crates/ffi (its [lib] name), so no source spells it.
val ffiLib = providers.fileContents(rootProject.layout.projectDirectory.file("../../crates/ffi/Cargo.toml")).asText.map {
    Regex("""\[lib]\s*\nname = "([^"]+)"""").find(it)?.groupValues?.get(1) ?: error("crates/ffi/Cargo.toml has no [lib] name")
}

android {
    buildFeatures.buildConfig = true
    defaultConfig {
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        consumerProguardFiles("consumer-rules.pro")
        buildConfigField("String", "NATIVE_LIB", "\"${ffiLib.get()}\"")
    }
}

// Release builds take the mobile profile (fat LTO); debug builds the script's --dev (thin LTO), which
// relinks a changed core far faster.
fun rustLibs(dev: Boolean) = tasks.register<RustLibs>(if (dev) "rustLibsDev" else "rustLibs") {
    workspace.set(rootProject.layout.projectDirectory.dir("../.."))
    sdk.set(androidComponents.sdkComponents.sdkDirectory)
    ndk.set(androidComponents.sdkComponents.ndkDirectory)
    this.dev.set(dev)
    outDir.set(rootProject.layout.projectDirectory.dir(if (dev) "../../target/android/jniLibs-dev" else "../../target/android/jniLibs"))
}
val rustLibsRelease = rustLibs(dev = false)
val rustLibsDev = rustLibs(dev = true)

androidComponents {
    onVariants { variant ->
        val libs = if (variant.buildType == "debug") rustLibsDev else rustLibsRelease
        variant.sources.jniLibs?.addGeneratedSourceDirectory(libs, RustLibs::outDir)
    }
}

dependencies {
    // @Immutable only: the app's Compose compiler then skips on the engine's models.
    api(libs.compose.runtime.annotation)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.junit)
}
