import javax.inject.Inject
import org.gradle.api.DefaultTask
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.provider.Property
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.Internal
import org.gradle.api.tasks.OutputDirectory
import org.gradle.api.tasks.TaskAction
import org.gradle.process.ExecOperations

/**
 * The Rust core's JNI library for every ABI, built by scripts/build-android-libs.sh (cargo with the
 * NDK's clang, 16 KB pages, the mobile profile) into target/android/jniLibs/<abi>/, which AGP takes
 * as jniLibs. Cargo decides what's stale, so the task always runs; with nothing changed it's a
 * no-op cargo call per ABI.
 */
abstract class RustLibs @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    /** The repository. */
    @get:Internal abstract val workspace: DirectoryProperty
    @get:Internal abstract val sdk: DirectoryProperty
    @get:Internal abstract val ndk: DirectoryProperty
    @get:OutputDirectory abstract val outDir: DirectoryProperty
    /** The script's --dev: thin LTO, for debug builds (into target/android/jniLibs-dev/). */
    @get:Input abstract val dev: Property<Boolean>

    init {
        outputs.upToDateWhen { false }
    }

    @TaskAction
    fun build() {
        val home = System.getProperty("user.home")
        exec.exec {
            workingDir = workspace.get().asFile
            commandLine(listOf("sh", "scripts/build-android-libs.sh") + if (dev.get()) listOf("--dev") else emptyList())
            environment("ANDROID_HOME", sdk.get().asFile.path)
            environment("ANDROID_NDK_HOME", ndk.get().asFile.path)
            // rustup's cargo first: rust-toolchain.toml pins the version, a system cargo may be older.
            environment("PATH", "$home/.cargo/bin:" + System.getenv("PATH"))
        }
    }
}
