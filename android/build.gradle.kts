plugins {
    id("com.android.application") version "8.13.0" apply false
    id("org.jetbrains.kotlin.android") version "2.1.0" apply false
    // Kotlin 2.x 起 Compose 编译器是独立插件，版本必须与 Kotlin 对齐。
    id("org.jetbrains.kotlin.plugin.compose") version "2.1.0" apply false
}
