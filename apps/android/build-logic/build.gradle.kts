plugins {
    `kotlin-dsl`
}

dependencies {
    // On the build classpath (not compileOnly) so every module gets these exact versions.
    implementation(libs.android.gradle.plugin)
    implementation(libs.kotlin.gradle.plugin)
    implementation(libs.compose.compiler.gradle.plugin)
}

gradlePlugin {
    plugins {
        register("library") {
            id = "reader.android.library"
            implementationClass = "ReaderLibraryPlugin"
        }
        register("application") {
            id = "reader.android.application"
            implementationClass = "ReaderApplicationPlugin"
        }
    }
}
