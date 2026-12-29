import org.jetbrains.kotlin.gradle.dsl.JvmTarget
plugins { id("com.android.library"); id("org.jetbrains.kotlin.android") }
android {
    namespace = "com.nvshen.keystore"
    compileSdk = 36
    defaultConfig {
        minSdk = 24
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        consumerProguardFiles("consumer-rules.pro")
    }
    compileOptions { sourceCompatibility = JavaVersion.VERSION_1_8; targetCompatibility = JavaVersion.VERSION_1_8 }
}
kotlin { compilerOptions { jvmTarget = JvmTarget.JVM_1_8 } }
dependencies {
    implementation(project(":tauri-android"))
    implementation("androidx.lifecycle:lifecycle-runtime:2.10.0")
    androidTestImplementation("androidx.activity:activity:1.10.1")
    androidTestImplementation("androidx.test.ext:junit:1.1.5")
    androidTestImplementation("androidx.test:runner:1.5.2")
}
