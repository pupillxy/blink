//! 阿里机器翻译 API（HMAC-SHA1 签名）。

use base64::Engine;
use hmac::{Hmac, Mac};
use sha1::Sha1;

use crate::domain::translation::{engine_lang_map, Lang, Settings};

type HmacSha1 = Hmac<Sha1>;

pub async fn translate(text: &str, target_lang: Lang, settings: &Settings) -> Result<Option<String>, String> {
    let access_key_id = &settings.ali_access_key_id;
    let access_key_secret = &settings.ali_access_key_secret;
    if access_key_id.is_empty() || access_key_secret.is_empty() {
        return Ok(None);
    }

    let timestamp = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let nonce = uuid::Uuid::new_v4().to_string();
    let tgt_lang = engine_lang_map(crate::domain::translation::Engine::Ali, target_lang);

    let mut params = std::collections::HashMap::new();
    params.insert("Format", "JSON".to_string());
    params.insert("Version", "2018-10-12".to_string());
    params.insert("AccessKeyId", access_key_id.clone());
    params.insert("SignatureMethod", "HMAC-SHA1".to_string());
    params.insert("Timestamp", timestamp);
    params.insert("SignatureVersion", "1.0".to_string());
    params.insert("SignatureNonce", nonce);
    params.insert("Action", "TranslateGeneral".to_string());
    params.insert("SourceLanguage", "auto".to_string());
    params.insert("TargetLanguage", tgt_lang.to_string());
    params.insert("SourceText", text.to_string());
    params.insert("FormatType", "text".to_string());
    params.insert("Scene", "general".to_string());

    // 按 key 排序并 URL 编码
    let mut keys: Vec<_> = params.keys().copied().collect();
    keys.sort();
    let canonicalized = keys
        .iter()
        .map(|k| {
            format!(
                "{}={}",
                percent_encode(k),
                percent_encode(&params[k])
            )
        })
        .collect::<Vec<_>>()
        .join("&");

    let string_to_sign = format!(
        "POST&{}&{}",
        percent_encode("/"),
        percent_encode(&canonicalized)
    );

    let signing_key = format!("{access_key_secret}&");
    let mut mac = HmacSha1::new_from_slice(signing_key.as_bytes())
        .map_err(|e| format!("HMAC 密钥错误: {e}"))?;
    mac.update(string_to_sign.as_bytes());
    let signature = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
    params.insert("Signature", signature);

    let body = super::super::url_encode_params(&params);
    let client = reqwest::Client::new();
    let resp = client
        .post("https://mt.aliyuncs.com/")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .timeout(std::time::Duration::from_secs(8))
        .send()
        .await
        .map_err(|e| format!("阿里请求失败: {e}"))?;

    let status = resp.status();
    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("阿里响应解析失败: {e}"))?;

    if !status.is_success() {
        return Err(format!("阿里 HTTP 错误: {status}, {json}"));
    }

    if let Some(translated) = json
        .get("Data")
        .and_then(|v| v.get("Translated"))
        .and_then(|v| v.as_str())
    {
        return Ok(Some(translated.to_string()));
    }

    if let Some(code) = json.get("Code") {
        return Err(format!("阿里 API 错误: {code}"));
    }

    Ok(None)
}

/// RFC 3986 编码（与 Python urllib.parse.quote safe='' 一致）。
fn percent_encode(input: &str) -> String {
    let mut out = String::new();
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
