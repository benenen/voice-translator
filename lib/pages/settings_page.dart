import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import '../providers/translation_provider.dart';

class SettingsPage extends ConsumerWidget {
  const SettingsPage({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final state = ref.watch(translationProvider);
    final notifier = ref.read(translationProvider.notifier);

    return Scaffold(
      appBar: AppBar(title: const Text('设置')),
      body: ListView(
        children: [
          const _SectionHeader('TTS 音色'),
          ListTile(
            title: const Text('说话人 ID'),
            subtitle: Text('${state.ttsSid}'),
            trailing: SizedBox(
              width: 200,
              child: Slider(
                value: state.ttsSid.toDouble(),
                min: 0, max: 9, divisions: 9,
                label: '${state.ttsSid}',
                onChanged: (v) =>
                    notifier.setVoice(sid: v.toInt(), speed: state.ttsSpeed),
              ),
            ),
          ),
          ListTile(
            title: const Text('语速'),
            subtitle: Text('${state.ttsSpeed.toStringAsFixed(1)}x'),
            trailing: SizedBox(
              width: 200,
              child: Slider(
                value: state.ttsSpeed,
                min: 0.5, max: 2.0, divisions: 15,
                label: '${state.ttsSpeed.toStringAsFixed(1)}',
                onChanged: (v) =>
                    notifier.setVoice(sid: state.ttsSid, speed: v),
              ),
            ),
          ),
          const Divider(),
          const _SectionHeader('模型管理'),
          const ListTile(
            leading: Icon(Icons.cloud_download_outlined),
            title: Text('下载/更新模型'),
            subtitle: Text('Streaming Zipformer / Cohere / NLLB / Supertonic'),
            trailing: Icon(Icons.chevron_right),
            // TODO: 跳转到模型下载页（dio 断点续传 + 进度）
          ),
          const ListTile(
            leading: Icon(Icons.storage_outlined),
            title: Text('存储空间'),
            subtitle: Text('已占用: — / 可用: —'),
            // TODO: path_provider + 目录大小统计
          ),
          const Divider(),
          const _SectionHeader('关于'),
          const ListTile(
            leading: Icon(Icons.info_outline),
            title: Text('版本'),
            subtitle: Text('0.1.0 (skeleton)'),
          ),
          const ListTile(
            leading: Icon(Icons.code),
            title: Text('开源协议'),
            subtitle: Text('LICENSE'),
          ),
        ],
      ),
    );
  }
}

class _SectionHeader extends StatelessWidget {
  final String title;
  const _SectionHeader(this.title);

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 16, 16, 8),
      child: Text(
        title,
        style: Theme.of(context).textTheme.titleSmall?.copyWith(
          color: Theme.of(context).colorScheme.primary,
          fontWeight: FontWeight.bold,
        ),
      ),
    );
  }
}
