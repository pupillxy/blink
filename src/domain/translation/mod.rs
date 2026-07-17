//! Rust 内置翻译模块：直接对接各厂商翻译 API，不再依赖 Python 插件。
//!
//! 支持引擎：腾讯翻译、阿里翻译、百度翻译、有道智云、DeepL。
//! 协议与返回格式保持与 `plugins/builtin/translate/main.py` 一致，
//! 使 `builtin.translate` 插件可以无缝切换到 Rust 实现。

use std::collections::HashMap;

use crate::domain::plugin::protocol::{PluginAction, PluginItem};

mod engines;

/// 支持的翻译引擎。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Tencent,
    Ali,
    Baidu,
    Youdao,
    DeepL,
}

impl Default for Engine {
    fn default() -> Self {
        Engine::Tencent
    }
}

impl Engine {
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "tencent" => Some(Engine::Tencent),
            "ali" => Some(Engine::Ali),
            "baidu" => Some(Engine::Baidu),
            "youdao" => Some(Engine::Youdao),
            "deepl" => Some(Engine::DeepL),
            _ => None,
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Engine::Tencent => "腾讯翻译",
            Engine::Ali => "阿里翻译",
            Engine::Baidu => "百度翻译",
            Engine::Youdao => "有道智云",
            Engine::DeepL => "DeepL",
        }
    }
}

/// 目标语言代码（内部统一）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Auto,
    Zh,
    En,
    Ja,
    Ko,
}

impl Default for Lang {
    fn default() -> Self {
        Lang::Zh
    }
}

impl Lang {
    pub fn from_str(s: &str) -> Self {
        match s {
            "zh" => Lang::Zh,
            "en" => Lang::En,
            "ja" => Lang::Ja,
            "ko" => Lang::Ko,
            _ => Lang::Auto,
        }
    }

    /// 简单检测文本语言：中文为主返回 Zh，否则 En。
    pub fn detect(text: &str) -> Self {
        let chinese_chars = text.chars().filter(|c| ('一'..='鿿').contains(c)).count();
        if chinese_chars > text.chars().count() * 3 / 10 {
            Lang::Zh
        } else {
            Lang::En
        }
    }

    /// 自动交换目标语言：中文输入→译英文，英文输入→译中文。
    pub fn auto_swap(text: &str, target: Lang) -> Lang {
        if target != Lang::Auto {
            return target;
        }
        match Self::detect(text) {
            Lang::Zh => Lang::En,
            _ => Lang::Zh,
        }
    }
}

/// 翻译设置，从插件 settings JSON 解析。
#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub target_lang: Lang,
    pub default_engine: Engine,
    pub fallback_order: Vec<Engine>,
    pub tencent_secret_id: String,
    pub tencent_secret_key: String,
    pub ali_access_key_id: String,
    pub ali_access_key_secret: String,
    pub baidu_app_id: String,
    pub baidu_app_key: String,
    pub youdao_app_key: String,
    pub youdao_app_secret: String,
    pub deepl_api_key: String,
}

impl Settings {
    pub fn from_json(value: &serde_json::Value) -> Self {
        let target_lang = value
            .get("target_lang")
            .and_then(|v| v.as_str())
            .map(Lang::from_str)
            .unwrap_or(Lang::Zh);

        let default_engine = value
            .get("default_engine")
            .and_then(|v| v.as_str())
            .and_then(Engine::from_str)
            .unwrap_or(Engine::Tencent);

        let fallback_order = match value.get("fallback_order") {
            Some(serde_json::Value::Array(arr)) => arr
                .iter()
                .filter_map(|v| v.as_str().and_then(Engine::from_str))
                .collect(),
            Some(serde_json::Value::String(s)) => s
                .split(',')
                .filter_map(|e| Engine::from_str(e.trim()))
                .collect(),
            _ => vec![
                Engine::Tencent,
                Engine::Ali,
                Engine::Baidu,
                Engine::Youdao,
                Engine::DeepL,
            ],
        };

        let get_str = |key: &str| -> String {
            value
                .get(key)
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_default()
        };

        Self {
            target_lang,
            default_engine,
            fallback_order,
            tencent_secret_id: get_str("tencent_secret_id"),
            tencent_secret_key: get_str("tencent_secret_key"),
            ali_access_key_id: get_str("ali_access_key_id"),
            ali_access_key_secret: get_str("ali_access_key_secret"),
            baidu_app_id: get_str("baidu_app_id"),
            baidu_app_key: get_str("baidu_app_key"),
            youdao_app_key: get_str("youdao_app_key"),
            youdao_app_secret: get_str("youdao_app_secret"),
            deepl_api_key: get_str("deepl_api_key"),
        }
    }
}

/// 调用单一引擎翻译。
pub async fn translate(
    text: &str,
    target_lang: Lang,
    engine: Engine,
    settings: &Settings,
) -> Result<Option<String>, String> {
    match engine {
        Engine::Tencent => engines::tencent::translate(text, target_lang, settings).await,
        Engine::Ali => engines::ali::translate(text, target_lang, settings).await,
        Engine::Baidu => engines::baidu::translate(text, target_lang, settings).await,
        Engine::Youdao => engines::youdao::translate(text, target_lang, settings).await,
        Engine::DeepL => engines::deepl::translate(text, target_lang, settings).await,
    }
}

/// 尝试翻译，主引擎失败则按 fallback_order 降级。
pub async fn try_translate(
    text: &str,
    target_lang: Lang,
    engine: Engine,
    settings: &Settings,
) -> Result<Option<String>, String> {
    if let Some(result) = translate(text, target_lang, engine, settings).await? {
        return Ok(Some(result));
    }

    for fallback in &settings.fallback_order {
        if *fallback == engine {
            continue;
        }
        if let Some(result) = translate(text, target_lang, *fallback, settings).await? {
            return Ok(Some(result));
        }
    }

    Ok(None)
}

/// 处理翻译查询，返回插件协议格式的 items。
pub async fn handle_query(query: &str, settings_json: Option<&serde_json::Value>) -> Vec<PluginItem> {
    let settings = settings_json.map(Settings::from_json).unwrap_or_default();
    let text = preprocess_code_identifiers(query.trim());
    let original_text = query.trim();

    if original_text.is_empty() {
        return vec![];
    }

    let target_lang = Lang::auto_swap(&text, settings.target_lang);

    match try_translate(&text, target_lang, settings.default_engine, &settings).await {
        Ok(Some(result)) => {
            let target_display = match target_lang {
                Lang::Zh => "中文",
                Lang::En => "英文",
                Lang::Ja => "日文",
                Lang::Ko => "韩文",
                Lang::Auto => "自动",
            };

            let mut items = vec![PluginItem {
                title: format!("📝 {result}"),
                subtitle: Some(format!(
                    "按 Enter 复制译文 | 原文: {}{}",
                    truncate_chars(original_text, 50),
                    if original_text.chars().count() > 50 { "..." } else { "" }
                )),
                score: 1.0,
                action: PluginAction::Copy {
                    text: result.clone(),
                },
            }];

            if text != original_text {
                items.push(PluginItem {
                    title: format!("🔤 {text}"),
                    subtitle: Some("按 Enter 复制拆分后的命名 | 来自命名风格预处理".to_string()),
                    score: 0.9,
                    action: PluginAction::Copy { text: text.clone() },
                });
            }

            items.push(PluginItem {
                title: format!(
                    "📄 {}{}",
                    truncate_chars(original_text, 60),
                    if original_text.chars().count() > 60 { "..." } else { "" }
                ),
                subtitle: Some(format!("按 Enter 复制原文 | 目标语言: {target_display}")),
                score: 0.8,
                action: PluginAction::Copy {
                    text: original_text.to_string(),
                },
            });

            items
        }
        Ok(None) => vec![PluginItem {
            title: "翻译失败，请检查 API 配置或网络连接".to_string(),
            subtitle: None,
            score: -1.0,
            action: PluginAction::None,
        }],
        Err(e) => vec![PluginItem {
            title: format!("翻译失败：{e}"),
            subtitle: None,
            score: -1.0,
            action: PluginAction::None,
        }],
    }
}

/// 处理 AI tool-call 翻译请求。
pub async fn handle_tool_call(
    arguments: &serde_json::Value,
    settings_json: Option<&serde_json::Value>,
) -> Vec<PluginItem> {
    let settings = settings_json.map(Settings::from_json).unwrap_or_default();
    let text = arguments
        .get("text")
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .unwrap_or("")
        .to_string();

    if text.is_empty() {
        return vec![PluginItem {
            title: "缺少 text 参数".to_string(),
            subtitle: None,
            score: -1.0,
            action: PluginAction::None,
        }];
    }

    let target_lang = arguments
        .get("target_lang")
        .and_then(|v| v.as_str())
        .map(Lang::from_str)
        .unwrap_or(settings.target_lang);
    let target_lang = if target_lang == Lang::Auto {
        settings.target_lang
    } else {
        target_lang
    };
    let target_lang = Lang::auto_swap(&text, target_lang);

    match try_translate(&text, target_lang, settings.default_engine, &settings).await {
        Ok(Some(result)) => vec![
            PluginItem {
                title: format!("📝 {result}"),
                subtitle: Some(format!(
                    "翻译自: {} → 中文",
                    truncate_chars(&text, 50)
                )),
                score: 1.0,
                action: PluginAction::Copy { text: result },
            },
            PluginItem {
                title: format!(
                    "📄 {}{}",
                    truncate_chars(&text, 60),
                    if text.chars().count() > 60 { "..." } else { "" }
                ),
                subtitle: Some("按 Enter 复制原文".to_string()),
                score: 0.8,
                action: PluginAction::Copy { text },
            },
        ],
        Ok(None) => vec![PluginItem {
            title: "翻译失败，请检查 API 配置或网络连接".to_string(),
            subtitle: None,
            score: -1.0,
            action: PluginAction::None,
        }],
        Err(e) => vec![PluginItem {
            title: format!("翻译失败：{e}"),
            subtitle: None,
            score: -1.0,
            action: PluginAction::None,
        }],
    }
}

/// 按字符截断字符串，避免按字节切片导致中文 panic。
fn truncate_chars(text: &str, max_len: usize) -> String {
    text.chars().take(max_len).collect()
}

/// 拆分程序员命名风格，让翻译 API 能正确理解。
fn preprocess_code_identifiers(text: &str) -> String {
    let re_underscore = regex::Regex::new(r"[_\-]+").unwrap();
    let text = re_underscore.replace_all(text, " ");

    let re_acronym = regex::Regex::new(r"([A-Z]+)([A-Z][a-z])").unwrap();
    let text = re_acronym.replace_all(&text, "$1 $2");

    let re_camel = regex::Regex::new(r"([a-z])([A-Z])").unwrap();
    let text = re_camel.replace_all(&text, "$1 $2");

    text.trim().to_string()
}

/// 辅助：把 Lang 映射到各引擎需要的代码。
pub fn engine_lang_map(engine: Engine, lang: Lang) -> &'static str {
    match engine {
        Engine::Youdao => match lang {
            Lang::Auto => "auto",
            Lang::Zh => "zh-CHS",
            Lang::En => "en",
            Lang::Ja => "ja",
            Lang::Ko => "ko",
        },
        Engine::Baidu => match lang {
            Lang::Auto => "auto",
            Lang::Zh => "zh",
            Lang::En => "en",
            Lang::Ja => "jp",
            Lang::Ko => "kor",
        },
        Engine::DeepL => match lang {
            Lang::Auto => "auto",
            Lang::Zh => "ZH",
            Lang::En => "EN",
            Lang::Ja => "JA",
            Lang::Ko => "KO",
        },
        Engine::Ali | Engine::Tencent => match lang {
            Lang::Auto => "auto",
            Lang::Zh => "zh",
            Lang::En => "en",
            Lang::Ja => "ja",
            Lang::Ko => "ko",
        },
    }
}

/// 辅助：构造标准 query 表单。
pub fn url_encode_params(params: &HashMap<&str, String>) -> String {
    params
        .iter()
        .map(|(k, v)| {
            format!(
                "{}={}",
                urlencoding::encode(k),
                urlencoding::encode(v)
            )
        })
        .collect::<Vec<_>>()
        .join("&")
}
