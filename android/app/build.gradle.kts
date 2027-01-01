import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

val repo = rootDir.parentFile!!
// One version for the desktop and Android: the workspace's.
val cargoVersion = Regex("""\[workspace\.package\][^\[]*?\nversion = "(\d+)\.(\d+)\.(\d+)[^"]*"""")
    .find(providers.fileContents(layout.projectDirectory.file("../../Cargo.toml")).asText.get())!!
    .groupValues.drop(1).map(String::toInt)

// One kind of processor only, for its own APK or the emulator: -Pabis=x86_64.
val wanted = providers.gradleProperty("abis").getOrElse("arm64-v8a,armeabi-v7a,x86_64").split(",")

// For Google Play (-Pstore=play), which updates its apps itself and doesn't let them do it.
val play = providers.gradleProperty("store").orNull == "play"

// The key releases are signed with (scripts/android-key.sh); without it the release APK isn't signed.
val keyFile = providers.environmentVariable("HALO_ANDROID_KEY_FILE").orNull
val keySecret = providers.environmentVariable("HALO_ANDROID_KEY_PASSWORD").orNull

android {
    namespace = "com.saravix.halo"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }
    buildToolsVersion = "37.0.0"
    ndkVersion = "29.0.14206865"
    defaultConfig {
        applicationId = "com.saravix.halo"
        minSdk = 31
        targetSdk = 37
        versionCode = cargoVersion.let { (a, b, c) -> a * 10000 + b * 100 + c }
        versionName = cargoVersion.joinToString(".")
        // JNA brings more, which the backend isn't built for.
        ndk.abiFilters += wanted
    }
    // Packed in the APK: a third less to download from GitHub.
    packaging { jniLibs { useLegacyPackaging = true } }
    if (keyFile != null) signingConfigs.create("halo") {
        storeFile = file(keyFile)
        storePassword = keySecret
        keyAlias = "halo"
        keyPassword = keySecret
    }
    buildTypes {
        if (!play) configureEach { sourceSets[name].manifest.srcFile("src/updates/AndroidManifest.xml") }
        configureEach { buildConfigField("boolean", "UPDATES", "${!play}") }
        release {
            signingConfig = signingConfigs.findByName("halo")
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }
    buildFeatures.compose = true
    buildFeatures.buildConfig = true
    // Halo's own typeface (Modern look), the desktop's files.
    sourceSets["main"].assets.srcDir(File(repo, "crates/halo-app/assets/fonts"))
    androidResources.ignoreAssetsPattern = "!lucide.ttf:!GeistMono-*:!Geist-Bold.ttf"
}

/** Halo's backend for Android, one library for each kind of processor. */
abstract class BuildCore @Inject constructor(private val run: ExecOperations) : DefaultTask() {
    @get:Internal abstract val repo: DirectoryProperty
    @get:Input abstract val abis: ListProperty<String>
    @get:Input abstract val release: Property<Boolean>
    @get:Input abstract val ndk: Property<String>
    @get:InputFiles @get:PathSensitive(PathSensitivity.RELATIVE) abstract val sources: ConfigurableFileCollection
    @get:OutputDirectory abstract val out: DirectoryProperty

    @TaskAction
    fun build() {
        out.get().asFile.deleteRecursively()
        run.exec {
            workingDir = repo.get().asFile
            environment("ANDROID_NDK_HOME", ndk.get())
            commandLine(
                listOf("cargo", "ndk", "-P", "31") + abis.get().flatMap { listOf("-t", it) } +
                    listOf("-o", out.get().asFile.path, "build", "--locked", "-p", "halo-ffi", "--lib") +
                    if (release.get()) listOf("--release") else emptyList(),
            )
        }
    }
}

/** The Kotlin side of crates/halo-ffi. */
abstract class MakeBindings @Inject constructor(private val run: ExecOperations) : DefaultTask() {
    @get:Internal abstract val repo: DirectoryProperty
    @get:InputFiles @get:PathSensitive(PathSensitivity.RELATIVE) abstract val sources: ConfigurableFileCollection
    @get:OutputDirectory abstract val out: DirectoryProperty

    @TaskAction
    fun make() {
        run.exec {
            workingDir = repo.get().asFile
            commandLine("sh", "scripts/kotlin-bindings.sh", out.get().asFile.path)
        }
    }
}

val rust = files(
    File(repo, "Cargo.lock"),
    // Last.fm and lyrics keys, compiled in (crates/halo-backend/build.rs).
    File(repo, "build.env"),
    fileTree(File(repo, "crates/halo-backend")) { exclude("tests/**") },
    fileTree(File(repo, "crates/halo-core")),
    fileTree(File(repo, "crates/halo-tags")),
    fileTree(File(repo, "crates/halo-ffi")) { exclude("tests/**") },
)

val bindings = tasks.register<MakeBindings>("makeBindings") {
    repo.set(rootDir.parentFile)
    sources.from(rust)
}

androidComponents {
    onVariants { variant ->
        val isRelease = variant.buildType == "release"
        val core = tasks.register<BuildCore>("buildCore${variant.name.replaceFirstChar(Char::uppercase)}") {
            repo.set(rootDir.parentFile)
            abis.set(wanted)
            release.set(isRelease)
            ndk.set(sdkComponents.ndkDirectory.map { it.asFile.path })
            sources.from(rust)
            // Two at once would only wait for cargo's lock.
            mustRunAfter(bindings)
        }
        variant.sources.jniLibs?.addGeneratedSourceDirectory(core, BuildCore::out)
        variant.sources.kotlin?.addGeneratedSourceDirectory(bindings, MakeBindings::out)
    }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.12.00"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.activity:activity-compose:1.13.1")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.11.1")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.11.1")
    implementation("androidx.media3:media3-session:1.11.2")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.11.0")
    // UniFFI's Kotlin calls Rust through it.
    implementation("net.java.dev.jna:jna:5.19.1@aar")
}
