// Flutter Embedding v2 入口
//
// FRB 的 native init (System.loadLibrary("voice_translator_rust")) 由生成的
// frb_generated.dart 在 Dart 侧调用 ffi.DynamicLibrary.open() 触发，
// 这里不需要手动 loadLibrary —— 与 plan §1.3 / §6.1 一致。
//
// 若未来要 register MethodChannel（如自定义 audio focus / wake lock），
// 在 configureFlutterEngine() 里加。

package com.example.voice_translator

import io.flutter.embedding.android.FlutterActivity

class MainActivity : FlutterActivity()
