plugins {
    alias(libs.plugins.reader.application)
}

// The product's name and id live in one place (AGENTS.md "Naming"): apps/desktop/src/brand.rs.
val brand = providers.fileContents(rootProject.layout.projectDirectory.file("../desktop/src/brand.rs")).asText

fun brandConst(name: String): String =
    Regex("""pub const $name: &str = "([^"]*)";""").find(brand.get())?.groupValues?.get(1) ?: error("brand.rs has no $name")

android {
    namespace = "reader.app"
    buildFeatures.resValues = true
    defaultConfig {
        applicationId = brandConst("BUNDLE_ID")
        versionCode = 1
        versionName = "0.1.0"
        resValue("string", "app_name", brandConst("NAME"))
        // The ABIs the Rust core is built for (scripts/build-android-libs.sh); anything else would install and crash.
        ndk.abiFilters += setOf("arm64-v8a", "x86_64")
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
            // Signed with the debug key until there's a release key and a pipeline to hold it.
            signingConfig = signingConfigs.getByName("debug")
        }
    }
}

dependencies {
    implementation(project(":pages"))
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.profileinstaller)
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.compose.material3.adaptive)
    debugImplementation(libs.compose.ui.tooling)
}
