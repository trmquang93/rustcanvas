plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "__BUNDLE_ID__"
    compileSdk = 36

    defaultConfig {
        applicationId = "__BUNDLE_ID__"
        minSdk = 24
        targetSdk = 36
        versionCode = 1
        versionName = "1.0"
        ndk { abiFilters += listOf("arm64-v8a") }
    }
    buildFeatures { compose = true }
    // MainActivity starts the agent inbox only when BuildConfig.DEBUG.
    buildFeatures { buildConfig = true }
    // Java and Kotlin must target the same JVM version; match the JDK running Gradle (21).
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_21
        targetCompatibility = JavaVersion.VERSION_21
    }
}

// One Rust build per variant: debuggable variants package the debug library, all others the release one.
// Cargo is incremental, so this is cheap when the Rust code did not change.
abstract class BuildRust : Exec() {
    @get:OutputDirectory
    abstract val jniLibs: DirectoryProperty
}

val rustBuilds = mutableListOf<TaskProvider<BuildRust>>()
androidComponents {
    onVariants { variant ->
        val mode = if (variant.debuggable) "dev" else "release"
        val name = variant.name.replaceFirstChar { it.uppercase() }
        val earlier = rustBuilds.toList()
        val buildRust = tasks.register<BuildRust>("buildRust$name") {
            workingDir(rootDir.parentFile)
            executable("./build-android.sh")
            argumentProviders.add(CommandLineArgumentProvider { listOf(mode, jniLibs.get().asFile.path) })
            outputs.upToDateWhen { false } // Cargo decides what is stale.
            mustRunAfter(earlier) // they share the bindings directory
        }
        rustBuilds.add(buildRust)
        variant.sources.jniLibs!!.addGeneratedSourceDirectory(buildRust, BuildRust::jniLibs)
        tasks.matching { it.name == "pre${name}Build" }.configureEach { dependsOn(buildRust) }
    }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.02.01"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.activity:activity-compose:1.12.4")
    // UniFFI-generated Kotlin talks to the Rust .so through JNA.
    implementation("net.java.dev.jna:jna:5.14.0@aar")
}
