import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

val appVersionName = (project.findProperty("versionName") as String?) ?: "0.7.2"
// 版本号始终由 appVersionName 推导：只传 -PversionName 时也要能算出正的 versionCode，
// 否则 versionCode 会落到 0，Gradle 直接拒绝构建（CI 就是只传 versionName 的）。
val appVersionCode = (project.findProperty("versionCode") as String?)?.toIntOrNull()
    ?.takeIf { it > 0 }
    ?: appVersionName.split('.').let { parts ->
        (parts.getOrNull(0)?.toIntOrNull() ?: 0) * 10000 +
            (parts.getOrNull(1)?.toIntOrNull() ?: 0) * 1000 +
            (parts.getOrNull(2)?.toIntOrNull() ?: 0)
    }.coerceAtLeast(1)
val updateApiBase = (project.findProperty("updateApiBase") as String?) ?: "https://api.github.com"

val keystoreProperties = Properties()
val keystoreFile = rootProject.file("keystore/keystore.properties")
if (keystoreFile.exists()) {
    keystoreFile.inputStream().use { keystoreProperties.load(it) }
}

android {
    namespace = "com.xiaofengxfc.xfaccelerator"
    compileSdk = 35
    buildToolsVersion = "35.0.0"
    ndkVersion = "29.0.14206865"

    defaultConfig {
        applicationId = "com.xiaofengxfc.xfaccelerator"
        minSdk = 28
        targetSdk = 35
        versionCode = appVersionCode
        versionName = appVersionName
        ndk { abiFilters += listOf("arm64-v8a") }
        buildConfigField("String", "UPDATE_OWNER", "\"xiaofengxfc\"")
        buildConfigField("String", "UPDATE_REPO", "\"xf-jsQ\"")
        buildConfigField("String", "UPDATE_API_BASE", "\"$updateApiBase\"")
        buildConfigField("String", "CORE_VERSION", "\"1.19.34\"")
    }

    signingConfigs {
        create("release") {
            if (keystoreProperties.containsKey("storeFile")) {
                storeFile = rootProject.file("keystore/" + keystoreProperties["storeFile"])
                storePassword = keystoreProperties["storePassword"] as String
                keyAlias = keystoreProperties["keyAlias"] as String
                keyPassword = keystoreProperties["keyPassword"] as String
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            isShrinkResources = false
            signingConfig = signingConfigs.getByName("release")
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
        debug {
            signingConfig = signingConfigs.getByName("release")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }

    buildFeatures {
        buildConfig = true
    }

    externalNativeBuild {
        cmake {
            path = file("src/main/cpp/CMakeLists.txt")
            version = "3.22.1"
        }
    }

    packaging {
        jniLibs {
            useLegacyPackaging = true
        }
        resources.excludes += setOf("META-INF/*.kotlin_module")
    }

    lint {
        abortOnError = false
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.16.0")
    implementation("org.yaml:snakeyaml:2.3")
}
