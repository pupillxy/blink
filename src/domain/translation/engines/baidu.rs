//! 百度翻译 API。

use rand::Rng;

use crate::domain::translation::{engine_lang_map, Engine, Lang, Settings};

pub async fn translate(text: &str, target_lang: Lang, settings: &Settings) -> Result<Option<String>, String> {
    let app_id = &settings.baidu_app_id;
    let app_key = &settings.baidu_app_key;
    if app_id.is_empty() || app_key.is_empty() {
        return Ok(None);
    }

    let salt: u32 = rand::thread_rng().gen_range(10000..100000);
    let sign_input = format!("{}{}{}{}", app_id, text, salt, app_key);
    let sign = md5_hex(&sign_input);

    let mut params = std::collections::HashMap::new();
    params.insert("q", text.to_string());
    params.insert("from", "auto".to_string());
    params.insert("to", engine_lang_map(Engine::Baidu, target_lang).to_string());
    params.insert("appid", app_id.clone());
    params.insert("salt", salt.to_string());
    params.insert("sign", sign);

    let query = super::super::url_encode_params(&params);
    let url = format!("https://fanyi-api.baidu.com/api/trans/vip/translate?{query}");

    let client = reqwest::Client::new();
    let resp = client
        .get(&url)
        .timeout(std::time::Duration::from_secs(8))
        .send()
        .await
        .map_err(|e| format!("百度请求失败: {e}"))?;

    let status = resp.status();
    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("百度响应解析失败: {e}"))?;

    if !status.is_success() {
        return Err(format!("百度 HTTP 错误: {status}, {json}"));
    }

    if let Some(arr) = json.get("trans_result").and_then(|v| v.as_array()) {
        let parts: Vec<String> = arr
            .iter()
            .filter_map(|item| item.get("dst").and_then(|v| v.as_str()).map(String::from))
            .collect();
        if !parts.is_empty() {
            return Ok(Some(parts.join("\n")));
        }
    }

    if let Some(code) = json.get("error_code") {
        return Err(format!("百度 API 错误: {code}"));
    }

    Ok(None)
}

fn md5_hex(input: &str) -> String {
    format!("{:x}", md5::compute(input.as_bytes()))
}
