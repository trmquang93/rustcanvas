plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

// Kotlin half of rustcanvas-bevy (compile-only). Not published (`publish = false` on the crate).
version = "0.0.1"
group = "io.github.trmquang93.rustcanvas.bevy"

android {
    namespace = "io.github.trmquang93.rustcanvas.bevy"
    compileSdk = 36
    defaultConfig { minSdk = 24 }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_21
        targetCompatibility = JavaVersion.VERSION_21
    }
}

dependencies {
    // The app replaces this with its own copy of the kit; standalone, the module builds against the repo's kit.
    implementation(project(":rustcanvas-plugin-kit"))
}
