-keep class com.xiaofengxfc.xfaccelerator.** { *; }

# JNA 通过反射调用原生函数，整包都不能裁剪。
-keep class com.sun.jna.** { *; }
-keep interface com.sun.jna.** { *; }
-dontwarn java.awt.**

# uniffi 生成的绑定：Kotlin 侧经 JNA 按符号名回调原生实现，
# 裁剪掉任何一个方法都会在运行时变成 UnsatisfiedLinkError。
-keep class uniffi.** { *; }

