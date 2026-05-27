import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import '../providers/translation_provider.dart';

class TranslationView extends ConsumerWidget {
  const TranslationView({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final text = ref.watch(translationProvider.select((s) => s.translatedText));
    final color = Theme.of(context).brightness == Brightness.dark
        ? Colors.white
        : Colors.black;

    return Container(
      padding: const EdgeInsets.all(16),
      width: double.infinity,
      decoration: BoxDecoration(
        color: Theme.of(context).colorScheme.primaryContainer.withOpacity(0.4),
        borderRadius: BorderRadius.circular(12),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Text(
                '翻译',
                style: Theme.of(context).textTheme.labelSmall?.copyWith(
                  color: color.withOpacity(0.6),
                ),
              ),
              const Spacer(),
              if (text.isNotEmpty)
                IconButton(
                  icon: const Icon(Icons.volume_up),
                  iconSize: 20,
                  visualDensity: VisualDensity.compact,
                  tooltip: '重新播放',
                  onPressed: () {
                    // TODO: 复播 TTS — 调用 bridge 重新合成或回放最后一段 SpeechEvent
                  },
                ),
            ],
          ),
          const SizedBox(height: 6),
          Text(
            text.isEmpty ? '—' : text,
            style: Theme.of(context).textTheme.titleMedium?.copyWith(
              color: text.isEmpty ? color.withOpacity(0.4) : color,
            ),
          ),
        ],
      ),
    );
  }
}
