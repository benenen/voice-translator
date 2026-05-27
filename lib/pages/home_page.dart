import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import '../widgets/language_selector.dart';
import '../widgets/mic_button.dart';
import '../widgets/transcript_view.dart';
import '../widgets/translation_view.dart';
import '../providers/translation_provider.dart';

class HomePage extends ConsumerWidget {
  const HomePage({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final isRecording = ref.watch(
      translationProvider.select((s) => s.isRecording),
    );
    final error = ref.watch(translationProvider.select((s) => s.errorMessage));

    return Scaffold(
      appBar: AppBar(
        title: const Text('Voice Translator'),
        actions: [
          IconButton(
            icon: const Icon(Icons.settings),
            onPressed: () => Navigator.pushNamed(context, '/settings'),
          ),
        ],
      ),
      body: SafeArea(
        child: Padding(
          padding: const EdgeInsets.all(16),
          child: Column(
            children: [
              const LanguageSelector(),
              const SizedBox(height: 16),
              const TranscriptView(),
              const SizedBox(height: 12),
              const TranslationView(),
              const Spacer(),
              if (error != null)
                Padding(
                  padding: const EdgeInsets.only(bottom: 12),
                  child: Text(
                    error,
                    style: TextStyle(color: Theme.of(context).colorScheme.error),
                  ),
                ),
              const MicButton(),
              const SizedBox(height: 8),
              Text(
                isRecording ? '正在录音…' : '点击话筒说话',
                style: Theme.of(context).textTheme.bodySmall,
              ),
              const SizedBox(height: 16),
            ],
          ),
        ),
      ),
    );
  }
}
