import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'app.dart';
import 'services/bridge.dart';

void main() async {
  WidgetsFlutterBinding.ensureInitialized();
  await VoiceTranslatorBridge.instance.initEngine(
    modelDir: await VoiceTranslatorBridge.defaultModelDir(),
    srcLang: 'zh',
    tgtLang: 'en',
  );
  runApp(const ProviderScope(child: VoiceTranslatorApp()));
}
