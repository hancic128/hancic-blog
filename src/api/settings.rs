//! REST API 站点设置：GET /api/settings（只读全量键值）、PATCH /api/settings（局部更新）。
//!
//! 设置表保存前台渲染所需的站点信息（名称/描述/Logo/导航/社交/页脚等）。
//! 登录密码在独立的 auth 表；邮件推送密钥（`email_access_key_secret`）存于设置表，
//! 但本接口读取时脱敏（只写不回显）。写接口只接受白名单键，
//! 复用后台设置页的校验逻辑；缺失键保持原值，避免误清空。

use crate::AppState;
use crate::api;
use crate::error::AppError;
use crate::services::settings;
use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::HeaderMap;
use serde_json::{Value, json};
use std::collections::HashMap;
use tower_sessions::Session;

/// 可写的站点设置键（与后台设置页表单一致）。
const WRITABLE_KEYS: [&str; 14] = [
    "site_name",
    "site_desc",
    "site_nav",
    "site_social",
    "social_logos",
    "site_logo",
    "og_image",
    "footer_text",
    "friend_links",
    "contact_enabled",
    "contact_email",
    "comments_enabled",
    "rss_enabled",
    "google_site_verification",
];

/// GET /api/settings：全部站点设置（键值 Map）。
pub async fn get(
    state: axum::extract::State<AppState>,
    session: Session,
    headers: HeaderMap,
) -> Result<Json<Value>, AppError> {
    api::require_admin_or_token(&state, &session, &headers).await?;
    let map = redact(settings::all(&state.db).await?);
    Ok(Json(json!({ "data": map })))
}

/// 敏感字段脱敏：已设置的邮件推送密钥不外泄（空值保持空值）。
fn redact(mut map: HashMap<String, String>) -> HashMap<String, String> {
    if let Some(secret) = map.get_mut(crate::services::email::SECRET_KEY) {
        if !secret.trim().is_empty() {
            *secret = "********".to_string();
        }
    }
    map
}

/// PATCH /api/settings：局部更新白名单内的键（值统一按字符串处理，缺失键不变）。
pub async fn update(
    State(state): State<AppState>,
    session: Session,
    headers: HeaderMap,
    body: Result<Json<Value>, JsonRejection>,
) -> Result<Json<Value>, AppError> {
    api::require_admin_or_token(&state, &session, &headers).await?;
    let body = api::valid_json(body)?;
    let obj = body
        .as_object()
        .ok_or_else(|| AppError::BadRequest("请求体必须是 JSON 对象".into()))?;
    // 收集白名单内的键（值转字符串，trim 后写入——与后台保存口径一致）
    let mut form: HashMap<String, String> = HashMap::new();
    for key in WRITABLE_KEYS {
        if let Some(v) = obj.get(key) {
            let s = match v {
                Value::String(s) => s.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
            form.insert(key.to_string(), s.trim().to_string());
        }
    }
    if form.is_empty() {
        return Err(AppError::BadRequest(format!(
            "没有可更新的字段；可写键：{}",
            WRITABLE_KEYS.join(", ")
        )));
    }
    let errors = crate::admin::settings::validate(&form);
    if !errors.is_empty() {
        return Err(AppError::BadRequest(errors.join("；")));
    }
    for (key, value) in &form {
        settings::set(&state.db, key, value).await?;
    }
    let map = redact(settings::all(&state.db).await?);
    Ok(Json(json!({ "data": map })))
}
