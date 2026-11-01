import com.android.build.api.variant.ApplicationAndroidComponentsExtension
import javax.inject.Inject
import org.gradle.api.DefaultTask
import org.gradle.api.file.ConfigurableFileCollection
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.provider.ListProperty
import org.gradle.api.tasks.InputFiles
import org.gradle.api.tasks.Internal
import org.gradle.api.tasks.OutputDirectory
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.gradle.process.ExecOperations

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.ktlint)
}

/**
 * Builds the shared Rust core for every Android ABI with cargo-ndk, then generates its Kotlin
 * bindings with UniFFI. Requires `cargo` and `cargo-ndk` on PATH (see README).
 */
abstract class RustCoreTask : DefaultTask() {
    @get:Inject abstract val exec: ExecOperations

    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val rustSources: ConfigurableFileCollection

    @get:Internal abstract val workspaceDir: DirectoryProperty

    @get:Internal abstract val ndkDir: DirectoryProperty

    @get:Internal abstract val abis: ListProperty<String>

    @get:OutputDirectory abstract val jniLibs: DirectoryProperty

    @get:OutputDirectory abstract val kotlinSources: DirectoryProperty

    @TaskAction
    fun build() {
        val jni = jniLibs.get().asFile
        val kotlin = kotlinSources.get().asFile
        jni.deleteRecursively()
        kotlin.deleteRecursively()
        exec.exec {
            workingDir = workspaceDir.get().asFile
            environment("ANDROID_NDK_HOME", ndkDir.get().asFile.absolutePath)
            val targets = abis.get().flatMap { listOf("-t", it) }
            commandLine(
                listOf("cargo", "ndk") + targets +
                    listOf("-P", "28", "-o", jni.absolutePath, "build", "--release", "--locked", "-p", "airmouse-ffi")
            )
        }
        exec.exec {
            workingDir = workspaceDir.get().asFile
            commandLine(
                "cargo", "run", "--locked", "-q", "-p", "uniffi-bindgen", "--",
                "generate", "--library", jni.resolve("arm64-v8a/libairmouse_ffi.so").absolutePath,
                "--language", "kotlin", "--out-dir", kotlin.absolutePath, "--no-format"
            )
        }
    }
}

val workspace = rootProject.layout.projectDirectory.dir("..")
val rustCore =
    tasks.register<RustCoreTask>("rustCore") {
        rustSources.from(
            workspace.dir("core/src"),
            workspace.dir("core/ffi/src"),
            workspace.file("core/Cargo.toml"),
            workspace.file("core/ffi/Cargo.toml"),
            workspace.file("core/ffi/uniffi.toml"),
            workspace.file("Cargo.lock")
        )
        workspaceDir.set(workspace)
        jniLibs.set(layout.buildDirectory.dir("rust/jniLibs"))
        kotlinSources.set(layout.buildDirectory.dir("rust/kotlin"))
    }

android {
    namespace = "app.airmouse"
    compileSdk = 37
    ndkVersion = libs.versions.ndk.get()

    defaultConfig {
        applicationId = "app.airmouse"
        minSdk = 28 // Android 9: first release with BluetoothHidDevice.
        targetSdk = 37
        versionCode = 2
        versionName = "0.1.1"
        // Only ABIs the Rust core is built for; JNA ships more, which would crash on load.
        ndk { abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64") }
        // Opt-in crash reporting: the Sentry project's DSN (a public client key), from
        // ~/.gradle/gradle.properties or -Pairmouse.sentryDsn. Empty: crash reporting is left out.
        // Pro purchases: off until the owner switches them on (-Pairmouse.payments=true).
        val payments = providers.gradleProperty("airmouse.payments").orElse("false").get().toBoolean()
        buildConfigField("boolean", "PAYMENTS_ENABLED", payments.toString())
        val sentryDsn = providers.gradleProperty("airmouse.sentryDsn").orElse("").get().trim()
        // Spliced into generated Java: accept only the shape of a Sentry DSN, never anything that
        // could close the string or carry code.
        require(sentryDsn.isEmpty() || Regex("https://[0-9a-f]{32}@[A-Za-z0-9.-]+/[0-9]+").matches(sentryDsn)) {
            "airmouse.sentryDsn is not a Sentry DSN (https://<key>@<host>/<project>)"
        }
        buildConfigField("String", "SENTRY_DSN", "\"$sentryDsn\"")
    }

    // Release signing from the environment (GitHub Actions secrets, see .github/workflows/release.yml).
    // Without a keystore the release APK is left unsigned.
    val keystore = providers.environmentVariable("AIRGLIDE_KEYSTORE").orNull
    signingConfigs {
        if (keystore != null) {
            create("release") {
                storeFile = file(keystore)
                storePassword = providers.environmentVariable("AIRGLIDE_KEYSTORE_PASSWORD").get()
                keyAlias = providers.environmentVariable("AIRGLIDE_KEY_ALIAS").get()
                keyPassword = providers.environmentVariable("AIRGLIDE_KEY_PASSWORD").get()
            }
        }
    }

    buildTypes {
        release {
            if (keystore != null) signingConfig = signingConfigs.getByName("release")
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    lint {
        abortOnError = true
        warningsAsErrors = true
        checkReleaseBuilds = true
        // Version freshness is tracked by Dependabot, not by failing builds.
        disable += setOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion", "OldTargetApi")
    }
}

val androidComponents = extensions.getByType<ApplicationAndroidComponentsExtension>()
rustCore.configure {
    ndkDir.set(androidComponents.sdkComponents.ndkDirectory)
    abis.set(android.defaultConfig.ndk.abiFilters.sorted())
}
androidComponents.onVariants { variant ->
    variant.sources.jniLibs?.addGeneratedSourceDirectory(rustCore, RustCoreTask::jniLibs)
    variant.sources.kotlin?.addGeneratedSourceDirectory(rustCore, RustCoreTask::kotlinSources)
}

ktlint {
    version.set(libs.versions.ktlint)
    android.set(true)
    filter { exclude { it.file.path.contains("${File.separator}build${File.separator}") } }
}

dependencies {
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.lifecycle.runtime)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.jna) { artifact { type = "aar" } }
    implementation(libs.play.services.code.scanner)
    implementation(libs.play.billing)
    implementation(libs.sentry.android.core)
}
