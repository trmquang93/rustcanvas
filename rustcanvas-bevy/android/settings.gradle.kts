// Only used when this module is built on its own (compile check: `./gradlew assembleDebug --offline`). Inside an app, the app's settings win.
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
    }
}
rootProject.name = "rustcanvas-bevy"
include(":rustcanvas-plugin-kit")
project(":rustcanvas-plugin-kit").projectDir = file("../../hosts/android/rustcanvas-plugin-kit")
