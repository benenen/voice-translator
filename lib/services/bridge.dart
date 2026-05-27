// FRB 桥接封装
//
// Dart 侧只依赖本文件的公共类型；FRB codegen 产物在 frb_generated.dart 中
// （仅 codegen 后存在）。本文件用条件编译（dart:io vs dart:html 模式）
// 在 FRB 已生成 / 未生成两种状态间自动切换：
//
//   未跑 codegen → frb_generated.dart 缺失 → 用 _stub 实现（默认）
//   已跑 codegen → frb_generated.dart 存在 → 替换 _BridgeImpl 为 _FrbBridgeImpl
//
// FRB 接入步骤见 docs/frb_integration.md。

import 'dart:async';
import 'dart:typed_data';
import 'package:path_provider/path_provider.dart';

// ─── 公共事件类型（与 Rust 端 PipelineEvent 对齐） ──────────────────────
// FRB 会生成同名/同结构的类；这里是 Dart 侧业务用的稳定 API，避免
// 业务代码直接耦合 FRB 输出。映射在 _FrbBridgeImpl._mapEvent 完成。

sealed class PipelineEvent {}

class AsrPartialEvent extends PipelineEvent {
  final String fullText;
  final int stableLen;
  AsrPartialEvent(this.fullText, this.stableLen);
}

class AsrFinalEvent extends PipelineEvent {
  final String text;
  AsrFinalEvent(this.text);
}

class TranslationEvent extends PipelineEvent {
  final String srcText;
  final String tgtText;
  TranslationEvent(this.srcText, this.tgtText);
}

class SpeechEvent extends PipelineEvent {
  final Float32List samples;
  final int sampleRate;
  SpeechEvent(this.samples, this.sampleRate);
}

class PipelineErrorEvent extends PipelineEvent {
  final String stage;
  final String message;
  PipelineErrorEvent(this.stage, this.message);
}

// ─── 内部桥接接口 ──────────────────────────────────────────────────────
abstract class _BridgeImpl {
  Future<void> init(String modelDir, String srcLang, String tgtLang);
  Future<List<PipelineEvent>> pushAudio(Float32List samples);
  Future<void> setLanguages(String src, String tgt);
  Future<void> setVoice(int sid, double speed);
  Future<void> shutdown();
}

// ─── 桥接单例（业务层 API） ────────────────────────────────────────────
class VoiceTranslatorBridge {
  VoiceTranslatorBridge._() : _impl = _createImpl();
  static final instance = VoiceTranslatorBridge._();

  final _BridgeImpl _impl;
  bool _initialized = false;

  static Future<String> defaultModelDir() async {
    final docs = await getApplicationDocumentsDirectory();
    return '${docs.path}/models';
  }

  Future<void> initEngine({
    required String modelDir,
    required String srcLang,
    required String tgtLang,
  }) async {
    await _impl.init(modelDir, srcLang, tgtLang);
    _initialized = true;
  }

  Future<List<PipelineEvent>> pushAudio(Float32List samples) async {
    if (!_initialized) {
      return [PipelineErrorEvent('engine', 'engine not initialized')];
    }
    return _impl.pushAudio(samples);
  }

  Future<void> setLanguages(String src, String tgt) =>
      _impl.setLanguages(src, tgt);

  Future<void> setVoice({required int sid, required double speed}) =>
      _impl.setVoice(sid, speed);

  Future<void> shutdown() async {
    await _impl.shutdown();
    _initialized = false;
  }
}

// ─── 实现选择（FRB 接入前/后的开关） ──────────────────────────────────
//
// 跑过 scripts/frb_codegen.sh 之后：
//   1. 取消下面 import 那行注释
//   2. 把 _createImpl 改为 `return _FrbBridgeImpl();`
//   3. 取消文件末尾 _FrbBridgeImpl 整段注释，按 frb_generated.dart 实际 API 微调
//
// 详细步骤见 docs/frb_integration.md。

// import 'frb_generated.dart' as frb;  // ← codegen 后取消注释

_BridgeImpl _createImpl() => _StubBridgeImpl();
// _BridgeImpl _createImpl() => _FrbBridgeImpl();  // ← codegen 后切到这行

// ─── Stub 实现（默认，无 Flutter / 未 codegen 时用） ────────────────────
class _StubBridgeImpl implements _BridgeImpl {
  String _stubText = '';

  @override
  Future<void> init(String dir, String src, String tgt) async {
    _stubText = '';
  }

  @override
  Future<List<PipelineEvent>> pushAudio(Float32List samples) async {
    final out = <PipelineEvent>[];
    final energy = _rms(samples);
    if (energy > 0.01) {
      if (_stubText.length < 12) _stubText += '字';
      out.add(AsrPartialEvent(
          _stubText, (_stubText.length - 1).clamp(0, _stubText.length)));
    } else if (_stubText.isNotEmpty) {
      out.add(AsrFinalEvent(_stubText));
      out.add(TranslationEvent(_stubText, '[stub-translate] $_stubText'));
      out.add(SpeechEvent(Float32List(0), 22050));
      _stubText = '';
    }
    return out;
  }

  @override
  Future<void> setLanguages(String src, String tgt) async {}

  @override
  Future<void> setVoice(int sid, double speed) async {}

  @override
  Future<void> shutdown() async {}

  double _rms(Float32List samples) {
    if (samples.isEmpty) return 0;
    double sum = 0;
    for (final s in samples) {
      sum += s * s;
    }
    return (sum / samples.length);
  }
}

// ─── FRB 实现（codegen 后启用，目前整段注释） ───────────────────────────
//
// class _FrbBridgeImpl implements _BridgeImpl {
//   @override
//   Future<void> init(String dir, String src, String tgt) =>
//       frb.initEngine(modelDir: dir, srcLang: src, tgtLang: tgt);
//
//   @override
//   Future<List<PipelineEvent>> pushAudio(Float32List samples) async {
//     final raw = await frb.pushAudio(samples: samples);
//     return raw.map(_mapEvent).toList();
//   }
//
//   @override
//   Future<void> setLanguages(String src, String tgt) =>
//       frb.setLanguages(src: src, tgt: tgt);
//
//   @override
//   Future<void> setVoice(int sid, double speed) =>
//       frb.setVoice(sid: sid, speed: speed);
//
//   @override
//   Future<void> shutdown() async => frb.shutdownEngine();
//
//   /// FRB 生成的 enum 名通常是 PipelineEvent_<Variant>。具体形状以 codegen
//   /// 输出为准；下面是预期 v2 模式（sealed class + 子类）。
//   PipelineEvent _mapEvent(frb.PipelineEvent ev) {
//     return switch (ev) {
//       frb.PipelineEvent_AsrPartial(:final fullText, :final stableLen) =>
//         AsrPartialEvent(fullText, stableLen),
//       frb.PipelineEvent_AsrFinal(:final text) => AsrFinalEvent(text),
//       frb.PipelineEvent_Translation(:final srcText, :final tgtText) =>
//         TranslationEvent(srcText, tgtText),
//       frb.PipelineEvent_Speech(:final samples, :final sampleRate) =>
//         SpeechEvent(samples, sampleRate),
//       frb.PipelineEvent_Error(:final stage, :final message) =>
//         PipelineErrorEvent(stage, message),
//     };
//   }
// }
