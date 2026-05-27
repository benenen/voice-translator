// 全局翻译状态管理（Riverpod）
//
// 持有：当前语言对、识别文本、翻译文本、录音状态、TTS 设置

import 'dart:typed_data';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import '../services/bridge.dart';

class TranslationState {
  final String srcLang;
  final String tgtLang;
  final String recognizedText;
  final int stableLen;
  final String translatedText;
  final bool isRecording;
  final String? errorMessage;
  final int ttsSid;
  final double ttsSpeed;

  const TranslationState({
    this.srcLang = 'zh',
    this.tgtLang = 'en',
    this.recognizedText = '',
    this.stableLen = 0,
    this.translatedText = '',
    this.isRecording = false,
    this.errorMessage,
    this.ttsSid = 0,
    this.ttsSpeed = 1.0,
  });

  TranslationState copyWith({
    String? srcLang,
    String? tgtLang,
    String? recognizedText,
    int? stableLen,
    String? translatedText,
    bool? isRecording,
    String? errorMessage,
    int? ttsSid,
    double? ttsSpeed,
  }) {
    return TranslationState(
      srcLang: srcLang ?? this.srcLang,
      tgtLang: tgtLang ?? this.tgtLang,
      recognizedText: recognizedText ?? this.recognizedText,
      stableLen: stableLen ?? this.stableLen,
      translatedText: translatedText ?? this.translatedText,
      isRecording: isRecording ?? this.isRecording,
      errorMessage: errorMessage,
      ttsSid: ttsSid ?? this.ttsSid,
      ttsSpeed: ttsSpeed ?? this.ttsSpeed,
    );
  }
}

class TranslationNotifier extends StateNotifier<TranslationState> {
  TranslationNotifier() : super(const TranslationState());

  Future<void> setLanguages({required String src, required String tgt}) async {
    await VoiceTranslatorBridge.instance.setLanguages(src, tgt);
    state = state.copyWith(srcLang: src, tgtLang: tgt);
  }

  Future<void> setVoice({required int sid, required double speed}) async {
    await VoiceTranslatorBridge.instance.setVoice(sid: sid, speed: speed);
    state = state.copyWith(ttsSid: sid, ttsSpeed: speed);
  }

  void startRecording() {
    state = state.copyWith(
      isRecording: true,
      recognizedText: '',
      stableLen: 0,
      translatedText: '',
      errorMessage: null,
    );
  }

  void stopRecording() {
    state = state.copyWith(isRecording: false);
  }

  Future<void> onAudioChunk(Float32List samples) async {
    final events = await VoiceTranslatorBridge.instance.pushAudio(samples);
    for (final ev in events) {
      switch (ev) {
        case AsrPartialEvent(:final fullText, :final stableLen):
          state = state.copyWith(recognizedText: fullText, stableLen: stableLen);
          break;
        case AsrFinalEvent(:final text):
          state = state.copyWith(
            recognizedText: text,
            stableLen: text.characters.length,
          );
          break;
        case TranslationEvent(:final tgtText):
          state = state.copyWith(translatedText: tgtText);
          break;
        case SpeechEvent():
          // 交由 UI 层用 just_audio 播放（监听这个事件流）
          break;
        case PipelineErrorEvent(:final stage, :final message):
          state = state.copyWith(errorMessage: '[$stage] $message');
          break;
      }
    }
  }
}

extension on String {
  _Characters get characters => _Characters(this);
}

class _Characters {
  final String s;
  _Characters(this.s);
  int get length => s.runes.length;
}

final translationProvider =
    StateNotifierProvider<TranslationNotifier, TranslationState>(
  (ref) => TranslationNotifier(),
);
