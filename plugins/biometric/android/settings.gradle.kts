// Only used when this module is built on its own (CI, `rustcanvas plugin publish`). Inside an app, the app's settings win.
pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
    plugins {
        id("com.android.library") version "8.13.2"
        id("org.jetbrains.kotlin.android") version "2.3.21"
    }
}
dependencyResolutionManagement {
    repositories {
        google()
        mavenCentral()
        maven { url = uri("https://jitpack.io") }   // the plugin kit (com.github.trmquang93:RustCanvasPluginKit-Android)
        mavenLocal()
    }
}
rootProject.name = "rustcanvas-biometric"
