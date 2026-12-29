import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}
val isolatedPicker = providers.gradleProperty("nvshenIsolatedPicker").orNull == "true"
val isolatedPickerVersion = providers.gradleProperty("nvshenIsolatedPickerVersionCode").orNull?.toInt()
require(isolatedPickerVersion == null || (isolatedPicker && isolatedPickerVersion > 0)) {
    "nvshenIsolatedPickerVersionCode is only valid for the isolated debug APK"
}
val releaseSequenceInput = providers.environmentVariable("NVSHEN_TAURI_BUILD_SEQUENCE")
val releaseSequence = releaseSequenceInput.orElse("202611130001").get()
require(releaseSequence.toLongOrNull()?.let {
    it in 1L..9_007_199_254_740_991L && it.toString() == releaseSequence
} == true) {
    "NVSHEN_TAURI_BUILD_SEQUENCE must be a positive canonical decimal sequence"
}
val releaseManifestSequence = releaseSequenceInput.orElse("").map { value ->
    require(!isolatedPicker) { "Release APK cannot use the isolated picker configuration" }
    require(value.isNotEmpty()) { "Release APK requires NVSHEN_TAURI_BUILD_SEQUENCE" }
    "seq-$value"
}
val releaseVersionCode = providers.environmentVariable("NVSHEN_ANDROID_RELEASE_VERSION_CODE")
    .orElse("").map { value ->
        val code = value.toIntOrNull()
        require(code != null && code in 1..2_100_000_000 && code.toString() == value) {
            "Release APK requires a canonical NVSHEN_ANDROID_RELEASE_VERSION_CODE in 1..2100000000"
        }
        code
    }

android {
    compileSdk = 37
    ndkVersion = "30.0.16248370"
    namespace = "com.nvshen.workbench.preview"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        manifestPlaceholders["nvshenReleaseSequence"] = "seq-$releaseSequence"
        applicationId = "com.nvshen.workbench.preview"
        minSdk = 24
        targetSdk = 37
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
        if (isolatedPicker) {
            testInstrumentationRunner = "com.nvshen.workbench.preview.UpdateApkInstrumentation"
        }
    }
    buildTypes {
        getByName("debug") {
            if (isolatedPicker) {
                applicationIdSuffix = ".pickercheck"
            }
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            // Keep full native symbols in Cargo's build artifacts, while the
            // installable APK uses the NDK's normal stripped JNI libraries.
        }
        getByName("release") {
            // Leave release unsigned here. The owner signs the aligned APK outside Gradle.
            optimization {
               enable = true
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
    }
}

androidComponents {
    onVariants(selector().withBuildType("release")) { variant ->
        variant.manifestPlaceholders.put("nvshenReleaseSequence", releaseManifestSequence)
        variant.outputs.forEach { it.versionCode.set(releaseVersionCode) }
    }
    onVariants(selector().withBuildType("debug")) { variant ->
        isolatedPickerVersion?.let { version ->
            variant.outputs.forEach { it.versionCode.set(version) }
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    testImplementation("junit:junit:4.13.2")
    if (!isolatedPicker) {
        androidTestImplementation("androidx.test.ext:junit:1.1.4")
        androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
    }
}

apply(from = file("tauri.build.gradle.kts"))
