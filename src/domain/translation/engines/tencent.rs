//! 腾讯云机器翻译 API（TC3-HMAC-SHA256 签名）。

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::domain::translation::{engine_lang_map, Engine, Lang, Settings};

type HmacSha256 = Hmac<Sha256>;

pub async fn translate(text: &str, target_lang: Lang, settings: &Settings) -> Result<Option<String>, String> {
    let secret_id = &settings.tencent_secret_id;
    let secret_key = &settings.tencent_secret_key;
    if secret_id.is_empty() || secret_key.is_empty() {
        return Ok(None);
    }

    let service = "tmt";
    let host = "tmt.tencentcloudapi.com";
    let action = "TextTranslate";
    let version = "2018-03-21";
    let region = "ap-guangzhou";

    let payload = serde_json::json!({
        "SourceText": text,
        "Source": "auto",
        "Target": engine_lang_map(Engine::Tencent, target_lang),
        "ProjectId": 0
    });
    let payload_str = payload.to_string();

    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs();
    let date = chrono::DateTime::from_timestamp(timestamp as i64, 0)
        .ok_or("时间戳转换失败")?
        .format("%Y-%m-%d")
        .to_string();

    let hashed_payload = sha256_hex(&payload_str);
    let canonical_request = format!(
        "POST\n/\n\ncontent-type:application/json; charset=utf-8\nhost:{host}\nx-tc-action:{}\n\ncontent-type;host;x-tc-action\n{hashed_payload}",
        action.to_lowercase()
    );

    let credential_scope = format!("{date}/{service}/tc3_request");
    let hashed_canonical_request = sha256_hex(&canonical_request);
    let string_to_sign = format!(
        "TC3-HMAC-SHA256\n{timestamp}\n{credential_scope}\n{hashed_canonical_request}"
    );

    let secret_date = hmac_sha256(format!("TC3{secret_key}").as_bytes(), date.as_bytes());
    let secret_service = hmac_sha256(&secret_date, service.as_bytes());
    let secret_signing = hmac_sha256(&secret_service, b"tc3_request");
    let signature = hex::encode(hmac_sha256(&secret_signing, string_to_sign.as_bytes()));

    let authorization = format!(
        "TC3-HMAC-SHA256 Credential={secret_id}/{credential_scope}, SignedHeaders=content-type;host;x-tc-action, Signature={signature}"
    );

    let client = reqwest::Client::new();
    let resp = client
        .post("https://tmt.tencentcloudapi.com")
        .header("Authorization", authorization)
        .header("Content-Type", "application/json; charset=utf-8")
        .header("Host", host)
        .header("X-TC-Action", action)
        .header("X-TC-Timestamp", timestamp.to_string())
        .header("X-TC-Version", version)
        .header("X-TC-Region", region)
        .body(payload_str)
        .timeout(std::time::Duration::from_secs(8))
        .send()
        .await
        .map_err(|e| format!("腾讯请求失败: {e}"))?;

    let status = resp.status();
    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("腾讯响应解析失败: {e}"))?;

    if !status.is_success() {
        return Err(format!("腾讯 HTTP 错误: {status}, {json}"));
    }

    if let Some(target_text) = json
        .get("Response")
        .and_then(|v| v.get("TargetText"))
        .and_then(|v| v.as_str())
    {
        return Ok(Some(target_text.to_string()));
    }

    if let Some(error) = json.get("Response").and_then(|v| v.get("Error")) {
        return Err(format!("腾讯 API 错误: {error}"));
    }

    Ok(None)
}

fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC key length valid");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}
