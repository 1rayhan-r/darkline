import com.android.build.api.dsl.ApplicationExtension
import com.android.build.api.dsl.CommonExtension
import com.android.build.api.dsl.LibraryExtension
import org.gradle.api.JavaVersion
import org.gradle.api.Plugin
import org.gradle.api.Project
import org.gradle.api.artifacts.VersionCatalogsExtension
import org.gradle.kotlin.dsl.configure
import org.gradle.kotlin.dsl.dependencies
import org.gradle.kotlin.dsl.getByType
import org.jetbrains.kotlin.compose.compiler.gradle.ComposeCompilerGradlePluginExtension
import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.jetbrains.kotlin.gradle.dsl.KotlinAndroidProjectExtension

/** What every module shares. */
object ReaderBuild {
    const val COMPILE_SDK = 37
    /** Compose 1.13 needs 37.1. */
    const val COMPILE_SDK_MINOR = 1
    const val MIN_SDK = 29
    const val TARGET_SDK = 37
    /** The NDK the Rust core links with (16 KB pages by default from r28). */
    const val NDK = "30.0.16248370"
}

private fun Project.catalog() = extensions.getByType<VersionCatalogsExtension>().named("libs")

private fun Project.configureKotlin() {
    extensions.configure<KotlinAndroidProjectExtension> {
        jvmToolchain(21)
        compilerOptions.jvmTarget.set(JvmTarget.JVM_21)
    }
}

private fun CommonExtension.configureCommon() {
    compileSdk {
        version = release(ReaderBuild.COMPILE_SDK) { minorApiLevel = ReaderBuild.COMPILE_SDK_MINOR }
    }
    ndkVersion = ReaderBuild.NDK
    defaultConfig.minSdk = ReaderBuild.MIN_SDK
    compileOptions.sourceCompatibility = JavaVersion.VERSION_21
    compileOptions.targetCompatibility = JavaVersion.VERSION_21
    lint.abortOnError = true
    lint.disable += setOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion")
}

private fun Project.addCommonDependencies() {
    val libs = catalog()
    dependencies {
        add("implementation", platform(libs.findLibrary("compose-bom").get()))
        add("implementation", libs.findLibrary("kotlinx-coroutines-android").get())
    }
}

/** `reader.android.library`: an Android library without Compose (`:engine`, `:pages`: views and JNI). */
class ReaderLibraryPlugin : Plugin<Project> {
    override fun apply(target: Project) = with(target) {
        pluginManager.apply("com.android.library")
        extensions.configure<LibraryExtension> {
            configureCommon()
            namespace = "reader." + path.removePrefix(":").replace(":", ".")
        }
        configureKotlin()
        addCommonDependencies()
    }
}

/** `reader.android.application`: the `:app` module. */
class ReaderApplicationPlugin : Plugin<Project> {
    override fun apply(target: Project) = with(target) {
        pluginManager.apply("com.android.application")
        pluginManager.apply("org.jetbrains.kotlin.plugin.compose")
        extensions.configure<ApplicationExtension> {
            configureCommon()
            buildFeatures.compose = true
            defaultConfig.targetSdk = ReaderBuild.TARGET_SDK
        }
        configureKotlin()
        extensions.configure<ComposeCompilerGradlePluginExtension> {
            stabilityConfigurationFiles.add(rootProject.layout.projectDirectory.file("compose-stability.conf"))
        }
        addCommonDependencies()
    }
}
