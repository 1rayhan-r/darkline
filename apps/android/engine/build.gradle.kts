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

val rustLibs = tasks.register<RustLibs>("rustLibs") {
    workspace.set(rootProject.layout.projectDirectory.dir("../.."))
    sdk.set(androidComponents.sdkComponents.sdkDirectory)
    ndk.set(androidComponents.sdkComponents.ndkDirectory)
    outDir.set(rootProject.layout.projectDirectory.dir("../../target/android/jniLibs"))
}

androidComponents {
    onVariants { variant ->
        variant.sources.jniLibs?.addGeneratedSourceDirectory(rustLibs, RustLibs::outDir)
    }
}

dependencies {
    // @Immutable only: the app's Compose compiler then skips on the engine's models.
    api(libs.compose.runtime.annotation)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.junit)
}
