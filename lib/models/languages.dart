// 语言枚举 + Cohere 14 语种映射
// 见 docs/plan/plan.md § 3.4

class Language {
  final String code;       // ISO-639-1
  final String displayName;
  final bool cohereSupported;

  const Language(this.code, this.displayName, this.cohereSupported);
}

const List<Language> kSupportedLanguages = [
  Language('zh', '中文', true),
  Language('en', 'English', true),
  Language('ja', '日本語', true),
  Language('ko', '한국어', true),
  Language('fr', 'Français', true),
  Language('de', 'Deutsch', true),
  Language('es', 'Español', true),
  Language('it', 'Italiano', true),
  Language('pt', 'Português', true),
  Language('ru', 'Русский', false),     // 走 NLLB
  Language('ar', 'العربية', true),
  Language('vi', 'Tiếng Việt', true),
  Language('th', 'ไทย', false),         // 走 SenseVoice + NLLB
  Language('yue', '粤语', false),        // 同上
  Language('el', 'Ελληνικά', true),
  Language('nl', 'Nederlands', true),
  Language('pl', 'Polski', true),
];

Language? findLanguage(String code) {
  for (final l in kSupportedLanguages) {
    if (l.code == code) return l;
  }
  return null;
}
