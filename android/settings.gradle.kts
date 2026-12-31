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

val localAtlifyAndroid = file("../../android")
if (localAtlifyAndroid.exists() && System.getenv("CI") == null) {
    includeBuild(localAtlifyAndroid)
}
