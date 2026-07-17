//! 有道智云翻译 API。

use rand::Rng;

use crate::domain::translation::{engine_lang_map, Engine, Lang, Settings};

pub async fn translate(text: &str, target_lang: Lang, settings: &Settings) -> Result<Option<String>, String> {
    let app_key = &settings.youdao_app_key;
    let app_secret = &settings.youdao_app_secret;
    if app_key.is_empty() || app_secret.is_empty() {
        return Ok(None);
    }

    let salt: u32 = rand::thread_rng().gen_range(10000..100000);
    let curtime = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs()
        .to_string();
    let sign_input = format!("{}{}{}{}{}", app_key, text, salt, curtime, app_secret);
    let sign = sha256_hex(&sign_input);

    let mut params = std::collections::HashMap::new();
    params.insert("q", text.to_string());
    params.insert("from", "auto".to_string());
    params.insert("to", engine_lang_map(Engine::Youdao, target_lang).to_string());
    params.insert("appKey", app_key.clone());
    params.insert("salt", salt.to_string());
    params.insert("sign", sign);
    params.insert("signType", "v3".to_string());
    params.insert("curtime", curtime);

    let body = super::super::url_encode_params(&params);
    let client = reqwest::Client::new();
    let resp = client
        .post("https://openapi.youdao.com/api")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .timeout(std::time::Duration::from_secs(8))
        .send()
        .await
        .map_err(|e| format!("有道请求失败: {e}"))?;

    let status = resp.status();
    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("有道响应解析失败: {e}"))?;

    if !status.is_success() {
        return Err(format!("有道 HTTP 错误: {status}, {json}"));
    }

    if let Some(arr) = json.get("translation").and_then(|v| v.as_array()) {
        if let Some(first) = arr.first().and_then(|v| v.as_str()) {
            return Ok(Some(first.to_string()));
        }
    }

    if let Some(code) = json.get("errorCode") {
        return Err(format!("有道 API 错误: {code}"));
    }

    Ok(None)
}

fn sha256_hex(input: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}
