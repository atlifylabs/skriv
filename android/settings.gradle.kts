pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositories {
        google()
        mavenCentral()
    }
}
rootProject.name = "skriv"
include(":app", ":skriv-ui")

val localAtlifyAndroid = file("../.atlify-android").takeIf { it.isDirectory } ?: file("../../android")
check(localAtlifyAndroid.isDirectory) { "Check out atlifylabs/android next to skriv before building." }
includeBuild(localAtlifyAndroid)
