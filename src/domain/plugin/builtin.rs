//! Rust 内置插件实现：天气、IP、echo。
//!
//! 这些插件原本通过子进程实现，现在直接内联到 core 中，避免依赖外部可执行文件。
//! 返回格式保持与原来插件协议一致。

use std::net::UdpSocket;

use super::protocol::{PluginAction, PluginErrorPayload, PluginItem, PluginQueryContext, PluginResponse};

/// 天气查询：open-meteo（免费，无需 key）。
pub async fn handle_weather_query(query: &str, settings: Option<&serde_json::Value>) -> PluginResponse {
    handle_weather(query, None, None, settings).await
}

/// 天气 tool-call：参数里取 city/unit。
pub async fn handle_weather_tool_call(arguments: &serde_json::Value, settings: Option<&serde_json::Value>) -> PluginResponse {
    let city = arguments.get("city").and_then(|v| v.as_str()).map(|s| s.trim());
    let unit = arguments.get("unit").and_then(|v| v.as_str());
    handle_weather("", city, unit, settings).await
}

async fn handle_weather(
    query: &str,
    city_arg: Option<&str>,
    unit_arg: Option<&str>,
    settings: Option<&serde_json::Value>,
) -> PluginResponse {
    let default_city = settings
        .and_then(|s| s.get("default_city"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let use_fahrenheit = if let Some(unit) = unit_arg {
        unit == "fahrenheit"
    } else {
        settings
            .and_then(|s| s.get("temperature_unit"))
            .and_then(|v| v.as_str())
            .map(|s| s == "fahrenheit")
            .unwrap_or(false)
    };

    let city = city_arg.unwrap_or_else(|| query.trim());
    let city = if city.is_empty() { default_city.trim() } else { city };

    if city.is_empty() {
        return PluginResponse {
            id: String::new(),
            items: vec![],
            error: Some(PluginErrorPayload {
                code: "no_city".into(),
                message: "请输入城市名，如「天气 北京」\n或在设置中配置默认城市".into(),
            }),
        };
    }

    let Some(loc) = geocode_with_fallbacks(city).await else {
        return PluginResponse {
            id: String::new(),
            items: vec![],
            error: Some(PluginErrorPayload {
                code: "fetch_failed".into(),
                message: format!("未找到城市「{city}」，open-meteo 数据库暂未收录该地点"),
            }),
        };
    };

    let weather_url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}&current=temperature_2m,weather_code,wind_speed_10m&timezone=auto",
        loc.latitude, loc.longitude
    );

    let (status, body, error) = crate::domain::plugin::process::execute_http_request("GET", &weather_url, None, 15000).await;
    if error.is_some() || status != 200 {
        return PluginResponse {
            id: String::new(),
            items: vec![],
            error: Some(PluginErrorPayload {
                code: "fetch_failed".into(),
                message: format!("查询「{}」天气失败，请检查网络", loc.name),
            }),
        };
    }

    let body = match body {
        Some(b) => b,
        None => {
            return PluginResponse {
                id: String::new(),
                items: vec![],
                error: Some(PluginErrorPayload {
                    code: "fetch_failed".into(),
                    message: format!("查询「{}」天气失败：无响应", loc.name),
                }),
            }
        }
    };

    let weather: WeatherResponse = match serde_json::from_str(&body) {
        Ok(w) => w,
        Err(e) => {
            return PluginResponse {
                id: String::new(),
                items: vec![],
                error: Some(PluginErrorPayload {
                    code: "fetch_failed".into(),
                    message: format!("解析天气失败：{e}"),
                }),
            }
        }
    };

    let cur = weather.current;
    let temp_str = if use_fahrenheit {
        format!("{:.0}°F", cur.temperature_2m * 9.0 / 5.0 + 32.0)
    } else {
        format!("{:.0}°C", cur.temperature_2m)
    };
    let desc = wmo_description(cur.weather_code);
    let region = if loc.admin1.as_ref().map(|s| s.is_empty()).unwrap_or(true) {
        loc.country.unwrap_or_default()
    } else {
        loc.admin1.unwrap_or_default()
    };

    let title = format!("{} {} {}", loc.name, temp_str, desc);
    let subtitle = format!("{region} · 风速 {:.0}km/h | 按 Enter 复制", cur.wind_speed_10m);

    PluginResponse {
        id: String::new(),
        items: vec![PluginItem {
            title,
            subtitle: Some(subtitle),
            score: 1.0,
            action: PluginAction::Copy { text: loc.name },
        }],
        error: None,
    }
}

/// IP 查询：本机 IP + 公网 IP + 定位。
pub async fn handle_ip_query(settings: Option<&serde_json::Value>) -> PluginResponse {
    handle_ip(false, settings).await
}

/// IP tool-call：参数里取 include_ipv6。
pub async fn handle_ip_tool_call(arguments: &serde_json::Value, settings: Option<&serde_json::Value>) -> PluginResponse {
    let include_ipv6 = arguments
        .get("include_ipv6")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    handle_ip(include_ipv6, settings).await
}

async fn handle_ip(include_ipv6: bool, settings: Option<&serde_json::Value>) -> PluginResponse {
    let use_ipv6 = settings
        .and_then(|s| s.get("use_ipv6"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let use_ipv6 = use_ipv6 || include_ipv6;

    let mut items = Vec::new();

    if let Some(ip) = get_local_ipv6() {
        if use_ipv6 {
            items.push(PluginItem {
                title: format!("本地 IPv6: {ip}"),
                subtitle: Some("按 Enter 复制".to_string()),
                score: 0.8,
                action: PluginAction::Copy { text: ip },
            });
        }
    }

    if let Some(ip) = get_local_ip() {
        items.push(PluginItem {
            title: format!("本地 IP: {ip}"),
            subtitle: Some("按 Enter 复制".to_string()),
            score: 1.0,
            action: PluginAction::Copy { text: ip },
        });
    }

    let (status, body, error) =
        crate::domain::plugin::process::execute_http_request("GET", "http://ip-api.com/json/?fields=status,query,city,country", None, 10000).await;

    if error.is_none() && status == 200 {
        if let Some(body) = body {
            if let Ok(info) = serde_json::from_str::<IpApiResponse>(&body) {
                if info.status == "success" {
                    let location = if !info.city.is_empty() {
                        format!("{}, {}", info.city, info.country)
                    } else {
                        info.country
                    };
                    items.push(PluginItem {
                        title: format!("公网 IP: {}", info.query),
                        subtitle: Some(format!("{location} | 按 Enter 复制")),
                        score: 0.9,
                        action: PluginAction::Copy { text: info.query },
                    });
                }
            }
        }
    }

    PluginResponse {
        id: String::new(),
        items,
        error: None,
    }
}

/// Echo 插件：回显输入 + 显示前台应用上下文。
pub fn handle_echo_query(query: &str, context: &PluginQueryContext) -> PluginResponse {
    let mut items = Vec::new();

    items.push(PluginItem {
        title: format!("echo: {query}"),
        subtitle: Some("Blink Rust 内置插件".to_string()),
        score: 1.0,
        action: PluginAction::Copy { text: format!("echo: {query}") },
    });

    if let Some(app) = &context.foreground_app {
        items.push(PluginItem {
            title: format!("前台应用: {app}"),
            subtitle: context.window_title.clone(),
            score: 0.9,
            action: PluginAction::Copy { text: app.clone() },
        });
    }

    PluginResponse {
        id: String::new(),
        items,
        error: None,
    }
}

/// 对城市名做 geo 编码，失败时依次追加「市/区/县」重试。
/// open-meteo 对中文地名的收录不够完整，例如「汕头」需要写成「汕头市」。
async fn geocode_with_fallbacks(city: &str) -> Option<GeoLocation> {
    let mut names = vec![city.to_string()];
    let suffixes = ["市", "区", "县"];
    for suffix in &suffixes {
        let name = format!("{}{}", city, suffix);
        if !names.contains(&name) {
            names.push(name);
        }
    }

    for name in names {
        let encoded = urlencoding::encode(&name);
        let url = format!(
            "https://geocoding-api.open-meteo.com/v1/search?name={encoded}&count=1&language=zh&format=json"
        );
        let (status, body, error) =
            crate::domain::plugin::process::execute_http_request("GET", &url, None, 15000).await;
        if error.is_some() || status != 200 {
            continue;
        }
        if let Some(body) = body {
            if let Ok(geo) = serde_json::from_str::<GeoResponse>(&body) {
                if let Some(loc) = geo.results.into_iter().next() {
                    return Some(loc);
                }
            }
        }
    }
    None
}

fn get_local_ip() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let addr = socket.local_addr().ok()?;
    Some(addr.ip().to_string())
}

fn get_local_ipv6() -> Option<String> {
    let socket = UdpSocket::bind("[::]:0").ok()?;
    socket.connect("[2001:4860:4860::8888]:80").ok()?;
    let addr = socket.local_addr().ok()?;
    Some(addr.ip().to_string())
}

fn wmo_description(code: u32) -> &'static str {
    match code {
        0 => "晴",
        1 | 2 | 3 => "多云",
        45 | 48 => "雾",
        51 | 53 | 55 => "毛毛雨",
        56 | 57 | 66 | 67 => "冻雨",
        61 | 63 | 65 => "雨",
        71 | 73 | 75 | 77 => "雪",
        80 | 81 | 82 => "阵雨",
        85 | 86 => "阵雪",
        95 => "雷暴",
        96 | 99 => "雷暴冰雹",
        _ => "未知",
    }
}

#[derive(Debug, serde::Deserialize)]
struct GeoResponse {
    #[serde(default)]
    results: Vec<GeoLocation>,
}

#[derive(Debug, serde::Deserialize)]
struct GeoLocation {
    name: String,
    latitude: f64,
    longitude: f64,
    #[serde(default)]
    admin1: Option<String>,
    #[serde(default)]
    country: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
struct WeatherResponse {
    current: CurrentWeather,
}

#[derive(Debug, serde::Deserialize)]
struct CurrentWeather {
    temperature_2m: f64,
    weather_code: u32,
    wind_speed_10m: f64,
}

#[derive(Debug, serde::Deserialize)]
struct IpApiResponse {
    status: String,
    query: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    country: String,
}
