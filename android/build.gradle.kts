// Kotlin 2.2 metadata requires R8 8.10.21. Keep the existing Gradle
// baseline shared with the Android libraries and override only the shrinker.
// https://developer.android.com/build/kotlin-support
buildscript {
    repositories { google(); mavenCentral() }
    dependencies { classpath("com.android.tools:r8:8.10.21") }
}

plugins {
    id("com.android.application") version "8.7.3" apply false
    id("com.android.library") version "8.7.3" apply false
    id("org.jetbrains.kotlin.android") version "2.2.20" apply false
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.20" apply false
}
