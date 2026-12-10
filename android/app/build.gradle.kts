import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

val appVersionName = (project.findProperty("versionName") as String?) ?: "0.8.5"
// 鐗堟湰鍙峰缁堢敱 appVersionName 鎺ㄥ锛氬彧浼?-PversionName 鏃朵篃瑕佽兘绠楀嚭姝ｇ殑 versionCode锛?
// 鍚﹀垯 versionCode 浼氳惤鍒?0锛孏radle 鐩存帴鎷掔粷鏋勫缓锛圕I 灏辨槸鍙紶 versionName 鐨勶級銆?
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
            // Compose 不裁剪时会把整个运行时塞进 APK（实测 +15MB），必须开 R8。
            isMinifyEnabled = true
            isShrinkResources = true
            signingConfig = signingConfigs.getByName("release")
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
        debug {
            signingConfig = signingConfigs.getByName("release")
            // 加 .dev 后缀：调试版能和已装的正式版共存，不必覆盖用户正在用的那一份。
            applicationIdSuffix = ".dev"
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }

    buildFeatures {
        buildConfig = true
        compose = true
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
    // 纯 Kotlin 逻辑的 JVM 单测（`gradlew :app:testDebugUnitTest`）。
    // 依赖 Android 框架的东西（PackageManager / VpnService）放不进来，那些只能靠真机验证。
    testImplementation("junit:junit:4.13.2")
}

// uniffi 的 Kotlin 绑定通过 JNA 调用 Rust 导出函数，必须带上 aar 版依赖。
dependencies {
    implementation("net.java.dev.jna:jna:5.14.0@aar")
    // Compose：替换 WebView 界面。BOM 统一版本，避免各库各自漂移。
    implementation(platform("androidx.compose:compose-bom:2024.12.01"))
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.9.3")
}


