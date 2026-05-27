// 识别文本显示：白色已确认 / 黄色临时
//
// 见 docs/plan/plan.md § 3.6

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import '../providers/translation_provider.dart';

class TranscriptView extends ConsumerWidget {
  const TranscriptView({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final s = ref.watch(translationProvider);
    final text = s.recognizedText;
    final stableLen = s.stableLen.clamp(0, text.length);
    final stable = text.substring(0, stableLen);
    final tentative = text.substring(stableLen);

    final color = Theme.of(context).brightness == Brightness.dark
        ? Colors.white
        : Colors.black;

    return Container(
      padding: const EdgeInsets.all(16),
      width: double.infinity,
      decoration: BoxDecoration(
        color: Theme.of(context).colorScheme.surfaceContainerHighest.withOpacity(0.3),
        borderRadius: BorderRadius.circular(12),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            '识别',
            style: Theme.of(context).textTheme.labelSmall?.copyWith(
              color: color.withOpacity(0.6),
            ),
          ),
          const SizedBox(height: 6),
          RichText(
            text: TextSpan(
              style: Theme.of(context).textTheme.titleMedium?.copyWith(color: color),
              children: [
                TextSpan(text: stable),
                TextSpan(
                  text: tentative,
                  style: TextStyle(
                    color: Colors.amber.shade400,
                    fontStyle: FontStyle.italic,
                  ),
                ),
              ],
            ),
          ),
          if (text.isEmpty)
            Text(
              '按下话筒开始说话',
              style: Theme.of(context).textTheme.bodyMedium?.copyWith(
                color: color.withOpacity(0.4),
              ),
            ),
        ],
      ),
    );
  }
}
