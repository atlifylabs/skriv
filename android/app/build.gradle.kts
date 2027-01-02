import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "com.atlify.skriv"
    compileSdk = 35
    buildToolsVersion = "34.0.0"
    ndkVersion = "27.1.12297006"

    defaultConfig {
        manifestPlaceholders["homePeer"] = "com.atlify.heim"
        applicationId = "com.atlify.skriv"
        minSdk = 31
        targetSdk = 31
        versionCode = 2001
        versionName = "0.2.1"
        manifestPlaceholders["appLabel"] = "Skriv"
        ndk {
            abiFilters += if (project.hasProperty("emulator")) {
                listOf("arm64-v8a", "x86_64")
            } else {
                listOf("arm64-v8a")
            }
        }
    }

    val keystore = rootProject.file("release.keystore")
    val keystorePassword: String? = rootProject.file("local.properties").takeIf { it.exists() }
        ?.let { file -> Properties().apply { file.inputStream().use(::load) }.let { props -> props.getProperty("skriv.keystore.password") ?: props.getProperty("post.keystore.password") } }
    signingConfigs {
        if (keystore.exists() && keystorePassword != null) {
            create("local") {
                storeFile = keystore
                storePassword = keystorePassword
                keyAlias = "post"
                keyPassword = keystorePassword
            }
        }
    }

    buildTypes {
        debug {
            manifestPlaceholders["homePeer"] = "com.atlify.heim.debug"
            applicationIdSuffix = ".debug"
            versionNameSuffix = "-debug"
            manifestPlaceholders["appLabel"] = "Skriv Debug"
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
            val releaseSigning = signingConfigs.findByName("local")
            val buildingReleaseApk = gradle.startParameter.taskNames.any {
                it.contains("assembleRelease", ignoreCase = true) || it.contains("bundleRelease", ignoreCase = true)
            }
            val requireProductionKey = project.hasProperty("strictReleaseSigning") ||
                (System.getenv("CI") == "true" && buildingReleaseApk)
            if (releaseSigning == null && requireProductionKey) {
                error("Missing production release.keystore / skriv.keystore.password — refusing to fall back to debug signing in CI.")
            }
            signingConfig = releaseSigning ?: signingConfigs.getByName("debug")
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
    sourceSets["main"].java.srcDir("src/main/rust-gen")
    lint { disable += "ExpiredTargetSdkVersion" }
}

kotlin { compilerOptions { jvmTarget = JvmTarget.JVM_17 } }

dependencies {
    implementation("com.atlify:heim:0.1.0")
    implementation(project(":skriv-ui"))
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    testImplementation("junit:junit:4.13.2")
}
