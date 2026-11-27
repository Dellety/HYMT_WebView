//! 语言检测 —— 从旧 Svelte 前端 `detect.ts` 移植，逻辑完全保留：
//! 统计「CJK 汉字 / 拉丁字母」中汉字的占比，>30% 判定为中文。
//!
//! 注：TS 版按 UTF-16 code unit 遍历；Rust 版按 `char`（Unicode scalar）遍历，
//! 对 CJK 基本平面（U+4E00..=U+9FFF）与 ASCII 字母的判定结果完全一致。

/// 检测结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectedLang {
    /// 中文
    Zh,
    /// 外文（非中文）
    NonZh,
}

/// 检测文本语言倾向。空文本或无有效字符时返回 None（与 TS 版 null 一致）。
pub fn detect_language(text: &str) -> Option<DetectedLang> {
    if text.trim().is_empty() {
        return None;
    }

    let mut chinese_count: u32 = 0;
    let mut total: u32 = 0;
    for c in text.chars() {
        let code = c as u32;
        // CJK 统一汉字范围
        if (0x4e00..=0x9fff).contains(&code) {
            chinese_count += 1;
            total += 1;
        } else if c.is_ascii_alphabetic() {
            // 拉丁字母
            total += 1;
        }
    }
    if total == 0 {
        return None;
    }
    if chinese_count as f64 / total as f64 > 0.3 {
        Some(DetectedLang::Zh)
    } else {
        Some(DetectedLang::NonZh)
    }
}

/// 根据目标语言设置 + 输入文本，决定翻译方向字符串（后端 `Direction::parse` 识别）。
///
/// - target_language 非 "auto"（默认）：固定方向 `fixed:{lang}`，不做语言检测
/// - "auto"：中文输入 → `zh2en`；外文输入 → `en2both`（保留历史行为）
pub fn direction_from_text(text: &str, target_language: &str) -> (String, Option<DetectedLang>) {
    // 固定语言模式：不检测，直接返回 fixed 方向
    if !target_language.is_empty() && target_language != "auto" {
        return (format!("fixed:{target_language}"), None);
    }

    // auto 模式：根据输入语言自动决定
    let lang = detect_language(text);
    match lang {
        Some(DetectedLang::Zh) => ("zh2en".to_string(), lang),
        // None（空）或 NonZh 都走 en2both；空文本后端会拦截
        _ => ("en2both".to_string(), lang),
    }
}

/// 目标语言的中文显示名（UI 展示用）。与旧 types.ts 的 LANGUAGE_LABELS 对齐。
pub fn language_label(lang: &str) -> &str {
    match lang {
        "auto" => "自动检测",
        "English" => "英语",
        "Chinese" => "中文",
        "Japanese" => "日语",
        "Korean" => "韩语",
        "German" => "德语",
        "Spanish" => "西班牙语",
        "French" => "法语",
        "Russian" => "俄语",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_chinese() {
        assert_eq!(detect_language("你好世界"), Some(DetectedLang::Zh));
        // 汉字占比 4/9 ≈ 44% > 30% → 中文（与旧 TS 版阈值行为一致）
        assert_eq!(detect_language("Hello你好世界"), Some(DetectedLang::Zh));
        // 占比 2/7 ≈ 28.6% < 30% → 外文（原算法即如此）
        assert_eq!(detect_language("Hello 你好"), Some(DetectedLang::NonZh));
    }

    #[test]
    fn detects_non_chinese() {
        assert_eq!(detect_language("Hello world"), Some(DetectedLang::NonZh));
        assert_eq!(detect_language("Guten Tag"), Some(DetectedLang::NonZh));
        // 汉字占比 2/6 ≈ 33% > 30% → 中文；这里 1/7 < 30% → 外文
        assert_eq!(detect_language("Hello世"), Some(DetectedLang::NonZh));
    }

    #[test]
    fn empty_is_none() {
        assert_eq!(detect_language(""), None);
        assert_eq!(detect_language("   "), None);
        assert_eq!(detect_language("123 !?"), None); // 无字母无汉字
    }

    #[test]
    fn direction_fixed_language() {
        let (dir, lang) = direction_from_text("anything", "Japanese");
        assert_eq!(dir, "fixed:Japanese");
        assert_eq!(lang, None); // 固定模式不检测
    }

    #[test]
    fn direction_auto_chinese_to_en() {
        let (dir, lang) = direction_from_text("你好", "auto");
        assert_eq!(dir, "zh2en");
        assert_eq!(lang, Some(DetectedLang::Zh));
    }

    #[test]
    fn direction_auto_foreign_to_both() {
        let (dir, lang) = direction_from_text("hello", "auto");
        assert_eq!(dir, "en2both");
        assert_eq!(lang, Some(DetectedLang::NonZh));
    }
}
