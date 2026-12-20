//! 邮件推送：阿里云邮件推送（DirectMail）与腾讯云邮件推送（SES）。
//!
//! 两种服务商的接入方式完全不同：
//! - 阿里云 DirectMail：RPC 风格 `SingleSendMail`（Version 2015-11-23），表单
//!   POST 到 `dm.aliyuncs.com`，签名 `HMAC-SHA1`（`Signature` 查询参数）。
//! - 腾讯云 SES：`SendEmail`（Version 2020-10-02），JSON POST 到
//!   `ses.tencentcloudapi.com`，请求头签名为 `TC3-HMAC-SHA256`。
//!
//! 配置来自 settings 表（后台「订阅管理」维护），关键字段缺失时
//! [`EmailConfig::from_settings`] 返回 `None`（视为未配置，不发起外呼）。
//! 凭据只存在服务端，不下发前台模板。

use crate::db::Db;
use crate::error::AppError;
use crate::services::settings;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Utc};
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

/// 邮件推送配置相关的 settings 键（不含总开关 `email_sub_enabled`）。
pub const SETTING_KEYS: [&str; 11] = [
    "email_provider",
    "email_access_key_id",
    "email_access_key_secret",
    "email_from",
    "email_from_name",
    "email_region",
    "email_endpoint",
    "email_daily_limit",
    "email_template_confirm",
    "email_template_notify",
    "email_template_test",
];

/// 腾讯云 SES 模板变量 JSON（`TemplateData`）总长上限（字节）。
pub const TENCENT_TEMPLATE_DATA_MAX: usize = 800;

/// 密钥键名（只写不回显：后台表单留空 = 保持不变；API 读取时脱敏）。
pub const SECRET_KEY: &str = "email_access_key_secret";

pub const DEFAULT_DAILY_LIMIT: i64 = 200;
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);

const ALIYUN_ENDPOINT: &str = "https://dm.aliyuncs.com/";
const ALIYUN_REGION: &str = "cn-hangzhou";
const ALIYUN_VERSION: &str = "2015-11-23";

const TENCENT_ENDPOINT: &str = "https://ses.tencentcloudapi.com/";
const TENCENT_REGION: &str = "ap-guangzhou";
const TENCENT_SERVICE: &str = "ses";
const TENCENT_VERSION: &str = "2020-10-02";

const CONTENT_TYPE_JSON: &str = "application/json; charset=utf-8";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    AliyunDirectMail,
    TencentSes,
}

impl Provider {
    pub fn as_str(&self) -> &'static str {
        match self {
            Provider::AliyunDirectMail => "aliyun_directmail",
            Provider::TencentSes => "tencent_ses",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "aliyun_directmail" => Some(Provider::AliyunDirectMail),
            "tencent_ses" => Some(Provider::TencentSes),
            _ => None,
        }
    }
}

/// 邮件推送运行时配置（从 settings 表解析后的完整形态）。
#[derive(Debug, Clone)]
pub struct EmailConfig {
    pub provider: Provider,
    pub access_key_id: String,
    pub access_key_secret: String,
    pub from: String,
    pub from_name: String,
    pub region: String,
    pub endpoint: String,
    pub daily_limit: i64,
    /// 腾讯云 SES 发信模板 ID（订阅确认 / 新文章通知 / 测试邮件）。
    /// 账号未开通「自定义发送内容」权限时必须走模板发送；留空则走 `Simple` 直发。
    pub template_confirm: Option<i64>,
    pub template_notify: Option<i64>,
    pub template_test: Option<i64>,
}

impl EmailConfig {
    /// 从 settings 键值解析；服务商非法或关键字段（凭据 / 发件人）缺失时返回 None。
    pub fn from_map(s: &HashMap<String, String>) -> Option<Self> {
        let provider = Provider::parse(s.get("email_provider").map(String::as_str)?)?;
        let access_key_id = s
            .get("email_access_key_id")
            .map(|v| v.trim().to_string())
            .unwrap_or_default();
        let access_key_secret = s
            .get(SECRET_KEY)
            .map(|v| v.trim().to_string())
            .unwrap_or_default();
        let from = s
            .get("email_from")
            .map(|v| v.trim().to_string())
            .unwrap_or_default();
        if access_key_id.is_empty() || access_key_secret.is_empty() || from.is_empty() {
            return None;
        }
        let from_name = s
            .get("email_from_name")
            .map(|v| v.trim().to_string())
            .unwrap_or_default();
        let (default_region, default_endpoint) = match provider {
            Provider::AliyunDirectMail => (ALIYUN_REGION, ALIYUN_ENDPOINT),
            Provider::TencentSes => (TENCENT_REGION, TENCENT_ENDPOINT),
        };
        let region = s
            .get("email_region")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| default_region.to_string());
        let endpoint = s
            .get("email_endpoint")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| default_endpoint.to_string());
        let daily_limit = s
            .get("email_daily_limit")
            .and_then(|v| v.trim().parse::<i64>().ok())
            .filter(|v| *v > 0)
            .unwrap_or(DEFAULT_DAILY_LIMIT);
        let template_id = |key: &str| {
            s.get(key)
                .and_then(|v| v.trim().parse::<i64>().ok())
                .filter(|v| *v > 0)
        };
        Some(Self {
            provider,
            access_key_id,
            access_key_secret,
            from,
            from_name,
            region,
            endpoint,
            daily_limit,
            template_confirm: template_id("email_template_confirm"),
            template_notify: template_id("email_template_notify"),
            template_test: template_id("email_template_test"),
        })
    }

    /// 读取 settings 表并解析配置。
    pub async fn from_settings(db: &Db) -> Result<Option<Self>, AppError> {
        let s = settings::get_many(db, &SETTING_KEYS).await?;
        Ok(Self::from_map(&s))
    }
}

#[derive(Debug, Clone)]
pub struct EmailMessage {
    pub to: String,
    pub subject: String,
    pub html: String,
    pub text: String,
    /// 腾讯云 SES 模板发送参数；`None` 时走 `Simple` 直发（需账号有自定义发送权限）。
    pub template: Option<TemplateMessage>,
}

/// 腾讯云 SES 模板发送：模板 ID + 变量（`TemplateData`）。
#[derive(Debug, Clone)]
pub struct TemplateMessage {
    pub id: i64,
    pub data: serde_json::Value,
}

impl EmailMessage {
    /// 附加腾讯云模板参数（模板 ID 未配置时保持原样）。
    pub fn with_template(mut self, id: Option<i64>, data: serde_json::Value) -> Self {
        if let Some(id) = id {
            self.template = Some(TemplateMessage { id, data });
        }
        self
    }
}

/// 把腾讯云模板变量 JSON 压到 [`TENCENT_TEMPLATE_DATA_MAX`] 字节以内：
/// 按 `keys` 顺序逐字符截断对应字段，直到不超限或无字段可截。
pub fn fit_template_data(mut data: serde_json::Value, keys: &[&str]) -> serde_json::Value {
    for key in keys {
        if serde_json::to_string(&data)
            .map(|s| s.len())
            .unwrap_or_default()
            <= TENCENT_TEMPLATE_DATA_MAX
        {
            return data;
        }
        let Some(mut chars) = data
            .get(*key)
            .and_then(|v| v.as_str())
            .map(|s| s.chars().collect::<Vec<_>>())
        else {
            continue;
        };
        while !chars.is_empty()
            && serde_json::to_string(&data)
                .map(|s| s.len())
                .unwrap_or_default()
                > TENCENT_TEMPLATE_DATA_MAX
        {
            chars.pop();
            data[*key] = serde_json::Value::String(chars.iter().collect());
        }
    }
    data
}

/// 发信 HTTP 客户端（直连、不读代理环境变量；国内云厂商接口不走系统代理）。
pub fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(HTTP_TIMEOUT)
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {e}"))
}

/// 按服务商发送一封邮件。
pub async fn send(
    cfg: &EmailConfig,
    client: &reqwest::Client,
    msg: &EmailMessage,
) -> Result<(), String> {
    match cfg.provider {
        Provider::AliyunDirectMail => send_aliyun(cfg, client, msg).await,
        Provider::TencentSes => send_tencent(cfg, client, msg).await,
    }
}

// ---------- 阿里云 DirectMail ----------

/// RFC 3986 百分号编码（阿里云 RPC 签名要求：空格 → `%20`，`*` → `%2A`，`~` 保留）。
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// 阿里云 RPC 签名（POST 方法）：`Base64(HMAC-SHA1(secret + "&", StringToSign))`。
pub fn aliyun_signature(params: &BTreeMap<String, String>, secret: &str) -> String {
    let canonical = params
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let string_to_sign = format!(
        "POST&{}&{}",
        percent_encode("/"),
        percent_encode(&canonical)
    );
    let mut mac = Hmac::<Sha1>::new_from_slice(format!("{secret}&").as_bytes())
        .expect("HMAC 支持任意长度密钥");
    mac.update(string_to_sign.as_bytes());
    STANDARD.encode(mac.finalize().into_bytes())
}

async fn send_aliyun(
    cfg: &EmailConfig,
    client: &reqwest::Client,
    msg: &EmailMessage,
) -> Result<(), String> {
    let mut params: BTreeMap<String, String> = BTreeMap::new();
    params.insert("AccessKeyId".into(), cfg.access_key_id.clone());
    params.insert("Action".into(), "SingleSendMail".into());
    params.insert("Format".into(), "JSON".into());
    params.insert("Version".into(), ALIYUN_VERSION.into());
    params.insert("SignatureMethod".into(), "HMAC-SHA1".into());
    params.insert("SignatureNonce".into(), uuid::Uuid::new_v4().to_string());
    params.insert("SignatureVersion".into(), "1.0".into());
    params.insert(
        "Timestamp".into(),
        Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
    );
    params.insert("RegionId".into(), cfg.region.clone());
    params.insert("AccountName".into(), cfg.from.clone());
    params.insert("ReplyToAddress".into(), "false".into());
    params.insert("AddressType".into(), "1".into());
    params.insert("ToAddress".into(), msg.to.clone());
    params.insert("Subject".into(), msg.subject.clone());
    params.insert("HtmlBody".into(), msg.html.clone());
    if !cfg.from_name.is_empty() {
        params.insert("FromAlias".into(), cfg.from_name.clone());
    }
    let sig = aliyun_signature(&params, &cfg.access_key_secret);
    params.insert("Signature".into(), sig);
    let body = params
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let res = client
        .post(&cfg.endpoint)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(body)
        .send()
        .await
        .map_err(|e| format!("请求阿里云邮件推送失败: {e}"))?;
    let status = res.status();
    let text = res.text().await.unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
    if let Some(code) = v
        .get("Code")
        .and_then(|c| c.as_str())
        .filter(|c| !c.is_empty())
    {
        let message = v.get("Message").and_then(|m| m.as_str()).unwrap_or("");
        return Err(format!("阿里云邮件推送返回 {code}: {message}"));
    }
    if !status.is_success() {
        let snippet: String = text.trim().chars().take(200).collect();
        return Err(format!(
            "阿里云邮件推送返回 HTTP {}{}",
            status.as_u16(),
            if snippet.is_empty() {
                String::new()
            } else {
                format!(": {snippet}")
            }
        ));
    }
    Ok(())
}

// ---------- 腾讯云 SES ----------

fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC 支持任意长度密钥");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// 从接口地址提取 host（含端口），用于 TC3 签名的 canonical headers。
fn host_of(endpoint: &str) -> String {
    let rest = endpoint
        .split_once("://")
        .map(|(_, r)| r)
        .unwrap_or(endpoint);
    rest.split('/').next().unwrap_or("").to_string()
}

/// 腾讯云 TC3-HMAC-SHA256 请求头 `Authorization` 值。
/// `timestamp` 为 epoch 秒，需与 `X-TC-Timestamp` 请求头完全一致。
pub fn tencent_authorization(
    secret_id: &str,
    secret_key: &str,
    host: &str,
    payload: &str,
    timestamp: i64,
) -> String {
    let date = DateTime::<Utc>::from_timestamp(timestamp, 0)
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    // canonical headers 末尾保留换行（TC3 要求）
    let canonical_headers = format!("content-type:{CONTENT_TYPE_JSON}\nhost:{host}\n");
    let signed_headers = "content-type;host";
    // CanonicalQueryString 为空，但它在 CanonicalRequest 里仍占一行：
    // `POST\n/\n<query>\n<headers>\n<signed>\n<hash>`，漏掉这个空行会让签名对不上。
    let canonical_request = format!(
        "POST\n/\n\n{canonical_headers}\n{signed_headers}\n{}",
        sha256_hex(payload.as_bytes())
    );
    let scope = format!("{date}/{TENCENT_SERVICE}/tc3_request");
    let string_to_sign = format!(
        "TC3-HMAC-SHA256\n{timestamp}\n{scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );
    let secret_date = hmac_sha256(format!("TC3{secret_key}").as_bytes(), date.as_bytes());
    let secret_service = hmac_sha256(&secret_date, TENCENT_SERVICE.as_bytes());
    let secret_signing = hmac_sha256(&secret_service, b"tc3_request");
    let signature: String = hmac_sha256(&secret_signing, string_to_sign.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!(
        "TC3-HMAC-SHA256 Credential={secret_id}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
    )
}

async fn send_tencent(
    cfg: &EmailConfig,
    client: &reqwest::Client,
    msg: &EmailMessage,
) -> Result<(), String> {
    // 腾讯云 SES 的发件人别名写在 FromEmailAddress 里（`别名 <邮箱>`），没有单独的别名字段。
    let from = if cfg.from_name.is_empty() {
        cfg.from.clone()
    } else {
        format!("{} <{}>", cfg.from_name, cfg.from)
    };
    let mut body = serde_json::json!({
        "FromEmailAddress": from,
        "Destination": [msg.to.clone()],
        "Subject": msg.subject,
    });
    match &msg.template {
        Some(t) => {
            let template_data =
                serde_json::to_string(&t.data).map_err(|e| format!("序列化模板变量失败: {e}"))?;
            body["Template"] = serde_json::json!({
                "TemplateID": t.id,
                "TemplateData": template_data,
            });
        }
        None => {
            // Simple 的 Html / Text 必须是 base64；顶层字段名就是 `Simple`（不是 `Content.Simple`）。
            body["Simple"] = serde_json::json!({
                "Html": STANDARD.encode(msg.html.as_bytes()),
                "Text": STANDARD.encode(msg.text.as_bytes()),
            });
        }
    }
    let payload = serde_json::to_string(&body).map_err(|e| format!("序列化邮件请求失败: {e}"))?;
    let host = host_of(&cfg.endpoint);
    let timestamp = Utc::now().timestamp();
    let authorization = tencent_authorization(
        &cfg.access_key_id,
        &cfg.access_key_secret,
        &host,
        &payload,
        timestamp,
    );
    let res = client
        .post(&cfg.endpoint)
        .header(reqwest::header::CONTENT_TYPE, CONTENT_TYPE_JSON)
        .header(reqwest::header::AUTHORIZATION, authorization)
        .header("X-TC-Action", "SendEmail")
        .header("X-TC-Version", TENCENT_VERSION)
        .header("X-TC-Timestamp", timestamp.to_string())
        .header("X-TC-Region", &cfg.region)
        .body(payload)
        .send()
        .await
        .map_err(|e| format!("请求腾讯云邮件推送失败: {e}"))?;
    let status = res.status();
    let text = res.text().await.unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
    if let Some(err) = v.get("Response").and_then(|r| r.get("Error")) {
        let code = err.get("Code").and_then(|c| c.as_str()).unwrap_or("");
        let message = err.get("Message").and_then(|m| m.as_str()).unwrap_or("");
        return Err(format!("腾讯云邮件推送返回 {code}: {message}"));
    }
    if !status.is_success() {
        let snippet: String = text.trim().chars().take(200).collect();
        return Err(format!(
            "腾讯云邮件推送返回 HTTP {}{}",
            status.as_u16(),
            if snippet.is_empty() {
                String::new()
            } else {
                format!(": {snippet}")
            }
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encode_matches_rfc3986() {
        assert_eq!(percent_encode("a b*c~-_."), "a%20b%2Ac~-_.");
        assert_eq!(percent_encode("中文"), "%E4%B8%AD%E6%96%87");
        assert_eq!(
            percent_encode("2016-02-23T12:46:24Z"),
            "2016-02-23T12%3A46%3A24Z"
        );
    }

    #[test]
    fn aliyun_signature_matches_reference_vector() {
        // 用独立 Python 实现（RFC 3986 编码 + HMAC-SHA1 + Base64）交叉验证
        let mut params = BTreeMap::new();
        params.insert("AccessKeyId".into(), "testid".into());
        params.insert("Action".into(), "SingleSendMail".into());
        params.insert("Format".into(), "JSON".into());
        params.insert("SignatureMethod".into(), "HMAC-SHA1".into());
        params.insert(
            "SignatureNonce".into(),
            "00000000-0000-0000-0000-000000000000".into(),
        );
        params.insert("SignatureVersion".into(), "1.0".into());
        params.insert("Timestamp".into(), "2026-12-20T00:00:00Z".into());
        params.insert("Version".into(), "2015-11-23".into());
        params.insert("RegionId".into(), "cn-hangzhou".into());
        params.insert("AccountName".into(), "noreply@example.com".into());
        params.insert("ReplyToAddress".into(), "false".into());
        params.insert("AddressType".into(), "1".into());
        params.insert("ToAddress".into(), "reader@example.com".into());
        params.insert("Subject".into(), "测试主题".into());
        params.insert("HtmlBody".into(), "<p>你好</p>".into());
        assert_eq!(
            aliyun_signature(&params, "secret"),
            "L/6LoF6YNucxypf0bO8OkCjeZ3g="
        );
    }

    #[test]
    fn tencent_authorization_matches_reference_vector() {
        // 固定时间戳 1797724800 = 2026-12-20T00:00:00Z；payload 与 serde_json 输出一致
        let payload = r#"{"FromEmailAddress":"noreply@example.com","Destination":["reader@example.com"],"Subject":"测试主题","Content":{"Simple":{"Html":"<p>你好</p>"}}}"#;
        let auth = tencent_authorization(
            "testid",
            "testkey",
            "ses.tencentcloudapi.com",
            payload,
            1797724800,
        );
        assert_eq!(
            auth,
            "TC3-HMAC-SHA256 Credential=testid/2026-12-20/ses/tc3_request, \
             SignedHeaders=content-type;host, \
             Signature=d062467637c68293cc9af0368d44134c711d669efecdc8c487b0d9c85697ac7b"
        );
    }

    #[test]
    fn host_of_strips_scheme_and_path() {
        assert_eq!(
            host_of("https://ses.tencentcloudapi.com/"),
            "ses.tencentcloudapi.com"
        );
        assert_eq!(host_of("http://127.0.0.1:8080/api"), "127.0.0.1:8080");
    }

    #[test]
    fn config_none_when_credentials_missing() {
        let mut m = HashMap::new();
        m.insert(
            "email_provider".to_string(),
            "aliyun_directmail".to_string(),
        );
        assert!(EmailConfig::from_map(&m).is_none());
        m.insert("email_access_key_id".into(), "id".into());
        m.insert(SECRET_KEY.into(), "secret".into());
        m.insert("email_from".into(), "noreply@example.com".into());
        let cfg = EmailConfig::from_map(&m).expect("完整凭据应可解析");
        assert_eq!(cfg.provider, Provider::AliyunDirectMail);
        assert_eq!(cfg.region, "cn-hangzhou");
        assert_eq!(cfg.endpoint, "https://dm.aliyuncs.com/");
        assert_eq!(cfg.daily_limit, DEFAULT_DAILY_LIMIT);
        m.insert("email_provider".into(), "tencent_ses".into());
        let cfg = EmailConfig::from_map(&m).unwrap();
        assert_eq!(cfg.region, "ap-guangzhou");
        assert_eq!(cfg.endpoint, "https://ses.tencentcloudapi.com/");
    }
}
