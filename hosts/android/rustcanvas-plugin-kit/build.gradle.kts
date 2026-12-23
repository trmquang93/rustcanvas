plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

// Native side of rustcanvas's plugin channel: the `RustCanvasPlugin` interface, `RustCanvasPluginHost` and the native halves
// of the built-in plugins. No app logic. Copied into a project as `android/rustcanvas-plugin-kit`.
android {
    namespace = "io.github.trmquang93.rustcanvas.plugin"
    compileSdk = 36
    defaultConfig { minSdk = 24 }
    testOptions { unitTests.isReturnDefaultValues = true }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_21
        targetCompatibility = JavaVersion.VERSION_21
    }
}

dependencies {
    // LifecycleOwner: LifecyclePlugin asks whether the activity is already resumed when it starts.
    implementation("androidx.lifecycle:lifecycle-common:2.9.4")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.mockito:mockito-core:5.14.2")
    // Runs Android's own input connection in a plain unit test (TextInputTest).
    testImplementation("org.robolectric:robolectric:4.16")
    testImplementation("org.json:json:20240303")
    testImplementation("androidx.lifecycle:lifecycle-runtime:2.9.4")
}
