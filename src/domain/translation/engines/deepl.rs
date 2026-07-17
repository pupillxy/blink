//! DeepL 翻译 API（免费版）。

use crate::domain::translation::{engine_lang_map, Engine, Lang, Settings};

pub async fn translate(text: &str, target_lang: Lang, settings: &Settings) -> Result<Option<String>, String> {
    let api_key = &settings.deepl_api_key;
    if api_key.is_empty() {
        return Ok(None);
    }

    let mut params = std::collections::HashMap::new();
    params.insert("text", text.to_string());
    params.insert(
        "target_lang",
        engine_lang_map(Engine::DeepL, target_lang).to_string(),
    );
    params.insert("auth_key", api_key.clone());

    let body = super::super::url_encode_params(&params);
    let client = reqwest::Client::new();
    let resp = client
        .post("https://api-free.deepl.com/v2/translate")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .timeout(std::time::Duration::from_secs(8))
        .send()
        .await
        .map_err(|e| format!("DeepL 请求失败: {e}"))?;

    let status = resp.status();
    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("DeepL 响应解析失败: {e}"))?;

    if !status.is_success() {
        return Err(format!("DeepL HTTP 错误: {status}, {json}"));
    }

    if let Some(arr) = json.get("translations").and_then(|v| v.as_array()) {
        if let Some(text) = arr
            .first()
            .and_then(|item| item.get("text"))
            .and_then(|v| v.as_str())
        {
            return Ok(Some(text.to_string()));
        }
    }

    Ok(None)
}
