# Voice Translator ProGuard rules
#
# release 构建 minifyEnabled=true 后必须保留：
#   - dart:ffi 反射查找的 JNI 入口
#   - flutter_rust_bridge 生成代码引用的 native 符号
#   - 任何被 JNI 反向调用的 Kotlin 类

# ─── Flutter ───
-keep class io.flutter.** { *; }
-keep class io.flutter.plugins.** { *; }
-keep class io.flutter.embedding.** { *; }
-dontwarn io.flutter.embedding.**

# ─── dart:ffi / native lookup ───
# Dart 通过 DynamicLibrary.open("libvoice_translator_rust.so") 加载，
# JNI 仅在 FRB v2 的极少数桥接调用里间接出现。保险起见保留 native 方法。
-keepclasseswithmembers class * {
    native <methods>;
}
-keepclasseswithmembernames class * {
    native <methods>;
}

# ─── flutter_rust_bridge ───
# FRB v2 默认走 dart:ffi，不会反射 Kotlin 类；但保留入口避免极端情况
-keep class * extends io.flutter.embedding.engine.plugins.FlutterPlugin { *; }

# ─── 业务包名 ───
-keep class com.example.voice_translator.** { *; }

# ─── Kotlin metadata ───
-keep class kotlin.Metadata { *; }
-keepattributes *Annotation*, Signature, InnerClasses, EnclosingMethod

# ─── 第三方 ───
# permission_handler / flutter_sound / path_provider 都是 Flutter plugin，
# Flutter 那条规则已覆盖。如果以后接 Firebase / OkHttp，加在这里。
