// 录音按钮：点击/长按
//
// 真实实现：flutter_sound 流式 16kHz mono PCM → bridge.pushAudio
// stub 阶段：定时器模拟，UI 可点击切换状态

import 'dart:async';
import 'dart:typed_data';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import '../providers/translation_provider.dart';

class MicButton extends ConsumerStatefulWidget {
  const MicButton({super.key});

  @override
  ConsumerState<MicButton> createState() => _MicButtonState();
}

class _MicButtonState extends ConsumerState<MicButton> {
  Timer? _fakeRecordingTimer;

  void _toggleRecording() {
    final notifier = ref.read(translationProvider.notifier);
    final isRecording = ref.read(translationProvider).isRecording;
    if (isRecording) {
      _stop();
      notifier.stopRecording();
    } else {
      notifier.startRecording();
      _startStub();
    }
  }

  void _startStub() {
    // TODO: 替换为 flutter_sound startRecorder 流式回调
    // FlutterSoundRecorder().openRecorder().then((_) => startStream(...))
    int tick = 0;
    _fakeRecordingTimer = Timer.periodic(const Duration(milliseconds: 100), (t) {
      final notifier = ref.read(translationProvider.notifier);
      tick++;
      // 模拟 1600 个 16kHz 样本（100ms），前 2s 有声音，之后静默触发 endpoint
      final samples = Float32List(1600);
      final isSpeech = tick < 20;
      for (var i = 0; i < samples.length; i++) {
        samples[i] = isSpeech ? 0.3 : 0.0;
      }
      notifier.onAudioChunk(samples);
      if (tick > 35) _stop();
    });
  }

  void _stop() {
    _fakeRecordingTimer?.cancel();
    _fakeRecordingTimer = null;
    ref.read(translationProvider.notifier).stopRecording();
  }

  @override
  void dispose() {
    _fakeRecordingTimer?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final isRecording = ref.watch(
      translationProvider.select((s) => s.isRecording),
    );
    return GestureDetector(
      onTap: _toggleRecording,
      child: Container(
        width: 88,
        height: 88,
        decoration: BoxDecoration(
          shape: BoxShape.circle,
          color: isRecording ? Colors.red : Theme.of(context).colorScheme.primary,
          boxShadow: [
            BoxShadow(
              color: (isRecording ? Colors.red : Theme.of(context).colorScheme.primary)
                  .withOpacity(0.3),
              blurRadius: 16,
              spreadRadius: isRecording ? 6 : 2,
            ),
          ],
        ),
        child: Icon(
          isRecording ? Icons.stop : Icons.mic,
          color: Colors.white,
          size: 36,
        ),
      ),
    );
  }
}
