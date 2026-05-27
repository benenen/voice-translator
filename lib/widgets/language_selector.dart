import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import '../models/languages.dart';
import '../providers/translation_provider.dart';

class LanguageSelector extends ConsumerWidget {
  const LanguageSelector({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final src = ref.watch(translationProvider.select((s) => s.srcLang));
    final tgt = ref.watch(translationProvider.select((s) => s.tgtLang));
    final notifier = ref.read(translationProvider.notifier);

    return Row(
      mainAxisAlignment: MainAxisAlignment.center,
      children: [
        _picker(
          context,
          value: src,
          onChanged: (v) => notifier.setLanguages(src: v, tgt: tgt),
        ),
        IconButton(
          icon: const Icon(Icons.swap_horiz),
          onPressed: () => notifier.setLanguages(src: tgt, tgt: src),
        ),
        _picker(
          context,
          value: tgt,
          onChanged: (v) => notifier.setLanguages(src: src, tgt: v),
        ),
      ],
    );
  }

  Widget _picker(BuildContext ctx, {
    required String value,
    required ValueChanged<String> onChanged,
  }) {
    return DropdownButton<String>(
      value: value,
      underline: const SizedBox.shrink(),
      items: [
        for (final l in kSupportedLanguages)
          DropdownMenuItem(
            value: l.code,
            child: Text(l.displayName),
          ),
      ],
      onChanged: (v) {
        if (v != null) onChanged(v);
      },
    );
  }
}
