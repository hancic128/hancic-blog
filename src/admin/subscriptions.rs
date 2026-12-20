//! 后台「订阅管理」页：RSS/Atom 开关、邮件订阅开关、推送服务配置（阿里云 DirectMail /
//! 腾讯云 SES）、测试发送、订阅者与发送记录查看。
//!
//! 鉴权约定同其他后台模块：GET 未登录 302 跳登录；POST 先 `require_admin`
//! 再过 CSRF。动作结果走 `?msg=`（成功）/ `?err=`（失败）重定向回本页。
//! AccessKey Secret 只写不回显：表单留空 = 保持原值；REST `/api/settings` 返回时脱敏。

use crate::AppState;
use crate::services::email::{self, Provider};
use crate::services::{settings, subscriptions};
use crate::session;
use axum::extract::{Form, OriginalUri, Path, Query, State};
use axum::response::Response;
use serde_json::{Value, json};
use std::collections::HashMap;
use tower_sessions::Session;

const PAGE_PATH: &str = "/admin/subscriptions";
/// 发送记录展示上限。
const DELIVERY_LIMIT: i64 = 200;

/// 非密钥配置字段（原样保存）。
const FORM_KEYS: [&str; 12] = [
    "rss_enabled",
    "email_sub_enabled",
    "email_provider",
    "email_access_key_id",
    "email_from",
    "email_from_name",
    "email_region",
    "email_endpoint",
    "email_daily_limit",
    "email_template_confirm",
    "email_template_notify",
    "email_template_test",
];

// ---------- 页面 ----------

pub async fn page(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<HashMap<String, String>>,
    uri: OriginalUri,
) -> Response {
    if session::require_admin(&session).await.is_err() {
        return super::redirect(&state.config.base_path, "/admin/login");
    }
    let (mut ctx, _csrf) = super::base_ctx(&state, &session, uri.path()).await;
    let mut values = settings::get_many(&state.db, &FORM_KEYS)
        .await
        .unwrap_or_default();
    for key in FORM_KEYS {
        values.entry(key.to_string()).or_default();
    }
    if values["email_provider"].is_empty() {
        values.insert("email_provider".into(), "aliyun_directmail".into());
    }
    if values["email_daily_limit"].is_empty() {
        values.insert(
            "email_daily_limit".into(),
            email::DEFAULT_DAILY_LIMIT.to_string(),
        );
    }
    let secret_set = settings::get(&state.db, email::SECRET_KEY)
        .await
        .ok()
        .flatten()
        .is_some_and(|v| !v.trim().is_empty());
    ctx.insert("form", &values);
    ctx.insert("secret_set", &secret_set);
    ctx.insert(
        "providers",
        &[
            json!({ "value": "aliyun_directmail", "label": "阿里云邮件推送（DirectMail）" }),
            json!({ "value": "tencent_ses", "label": "腾讯云邮件推送（SES）" }),
        ],
    );
    ctx.insert("default_daily_limit", &email::DEFAULT_DAILY_LIMIT);

    let (active, pending, unsubscribed) = subscriptions::subscriber_counts(&state.db)
        .await
        .unwrap_or((0, 0, 0));
    let sent_today = subscriptions::sent_today_count(&state.db)
        .await
        .unwrap_or(0);
    ctx.insert(
        "stats",
        &json!({
            "active": active,
            "pending": pending,
            "unsubscribed": unsubscribed,
            "sent_today": sent_today,
        }),
    );

    let subs = subscriptions::list_subscribers(&state.db)
        .await
        .unwrap_or_default();
    let mut label_cache: HashMap<String, String> = HashMap::new();
    let mut rows: Vec<Value> = Vec::with_capacity(subs.len());
    for s in subs {
        let label = if let Some(l) = label_cache.get(&s.scope) {
            l.clone()
        } else {
            let l = subscriptions::scope_label(&state.db, &s.scope).await;
            label_cache.insert(s.scope.clone(), l.clone());
            l
        };
        let status_label = match s.status.as_str() {
            "active" => "已确认",
            "pending" => "待确认",
            "unsubscribed" => "已退订",
            other => other,
        };
        rows.push(json!({
            "id": s.id,
            "email": s.email,
            "scope_label": label,
            "status": s.status,
            "status_label": status_label,
            "created_at": super::format_local(s.created_at),
            "confirmed_at": s.confirmed_at.map(super::format_local).unwrap_or_default(),
            "unsubscribed_at": s.unsubscribed_at.map(super::format_local).unwrap_or_default(),
        }));
    }
    ctx.insert("subscribers", &rows);

    let deliveries = subscriptions::list_deliveries(&state.db, DELIVERY_LIMIT)
        .await
        .unwrap_or_default();
    let delivery_rows: Vec<Value> = deliveries
        .into_iter()
        .map(|d| {
            json!({
                "id": d.id,
                "email": d.email,
                "post_title": d.post_title.unwrap_or_else(|| format!("文章 #{}", d.post_id)),
                "status": d.status,
                "error": d.error,
                "created_at": super::format_local(d.created_at),
            })
        })
        .collect();
    ctx.insert("deliveries", &delivery_rows);

    ctx.insert("msg", query.get("msg").map(String::as_str).unwrap_or(""));
    ctx.insert("err", query.get("err").map(String::as_str).unwrap_or(""));
    super::render_admin(&state, "subscriptions.html", &ctx)
}

// ---------- 保存设置 ----------

pub async fn save_settings(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let base = &state.config.base_path;
    if session::require_admin(&session).await.is_err() {
        return super::redirect(base, "/admin/login");
    }
    if session::verify_csrf(&session, form.get("csrf").map(String::as_str))
        .await
        .is_err()
    {
        return redirect_msg(base, None, Some("安全校验失败，请刷新页面后重试"));
    }
    let errors = validate(&form);
    if !errors.is_empty() {
        return redirect_msg(base, None, Some(&errors.join("；")));
    }
    for key in FORM_KEYS {
        if let Some(value) = form.get(key) {
            if let Err(e) = settings::set(&state.db, key, value.trim()).await {
                tracing::error!("保存订阅设置 {key} 失败: {e:?}");
                return redirect_msg(base, None, Some("保存失败，请重试"));
            }
        }
    }
    // 密钥：留空表示保持原值，不覆盖
    if let Some(secret) = form.get(email::SECRET_KEY) {
        let secret = secret.trim();
        if !secret.is_empty() {
            if let Err(e) = settings::set(&state.db, email::SECRET_KEY, secret).await {
                tracing::error!("保存邮件密钥失败: {e:?}");
                return redirect_msg(base, None, Some("保存失败，请重试"));
            }
        }
    }
    redirect_msg(base, Some("订阅设置已保存"), None)
}

/// 校验表单（返回错误列表）。
fn validate(form: &HashMap<String, String>) -> Vec<String> {
    let mut errors = Vec::new();
    if let Some(v) = form.get("rss_enabled") {
        if !v.is_empty() && v != "1" && v != "0" {
            errors.push("RSS 订阅开关不合法".into());
        }
    }
    if let Some(v) = form.get("email_sub_enabled") {
        if !v.is_empty() && v != "1" && v != "0" {
            errors.push("邮件订阅开关不合法".into());
        }
    }
    if let Some(p) = form.get("email_provider") {
        if Provider::parse(p).is_none() {
            errors.push("邮件推送服务商不合法".into());
        }
    }
    if let Some(from) = form.get("email_from") {
        let from = from.trim();
        if !from.is_empty() && !subscriptions::valid_email(from) {
            errors.push("发件人邮箱格式不合法".into());
        }
    }
    if let Some(v) = form.get("email_daily_limit") {
        let v = v.trim();
        if !v.is_empty() && !matches!(v.parse::<i64>(), Ok(n) if (1..=1_000_000).contains(&n)) {
            errors.push("每日发送上限必须是 1–1000000 的整数".into());
        }
    }
    if let Some(ep) = form.get("email_endpoint") {
        let ep = ep.trim();
        if !ep.is_empty() && !ep.starts_with("http://") && !ep.starts_with("https://") {
            errors.push("接口地址必须以 http:// 或 https:// 开头".into());
        }
    }
    for (key, label) in [
        ("email_template_confirm", "订阅确认模板 ID"),
        ("email_template_notify", "新文章通知模板 ID"),
        ("email_template_test", "测试邮件模板 ID"),
    ] {
        if let Some(v) = form.get(key) {
            let v = v.trim();
            if !v.is_empty() && !matches!(v.parse::<i64>(), Ok(n) if n > 0) {
                errors.push(format!("{label}必须是正整数"));
            }
        }
    }
    errors
}

// ---------- 测试发送 ----------

pub async fn test_send(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let base = &state.config.base_path;
    if session::require_admin(&session).await.is_err() {
        return super::redirect(base, "/admin/login");
    }
    if session::verify_csrf(&session, form.get("csrf").map(String::as_str))
        .await
        .is_err()
    {
        return redirect_msg(base, None, Some("安全校验失败，请刷新页面后重试"));
    }
    let to = form.get("to").map(String::as_str).unwrap_or("").trim();
    match subscriptions::send_test_email(&state.db, &state.config, to).await {
        Ok(()) => redirect_msg(base, Some(&format!("测试邮件已发送至 {to}")), None),
        Err(e) => redirect_msg(base, None, Some(&e)),
    }
}

// ---------- 删除订阅者 ----------

pub async fn delete_subscriber(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<i64>,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let base = &state.config.base_path;
    if session::require_admin(&session).await.is_err() {
        return super::redirect(base, "/admin/login");
    }
    if session::verify_csrf(&session, form.get("csrf").map(String::as_str))
        .await
        .is_err()
    {
        return redirect_msg(base, None, Some("安全校验失败，请刷新页面后重试"));
    }
    match subscriptions::delete_subscriber(&state.db, id).await {
        Ok(()) => redirect_msg(base, Some("订阅者已删除"), None),
        Err(e) => {
            tracing::error!("删除订阅者失败: {e:?}");
            redirect_msg(base, None, Some("删除失败，请重试"))
        }
    }
}

// ---------- 工具 ----------

fn redirect_msg(base: &str, msg: Option<&str>, err: Option<&str>) -> Response {
    let loc = if let Some(msg) = msg {
        format!("{PAGE_PATH}?msg={}", urlencode(msg))
    } else if let Some(err) = err {
        format!("{PAGE_PATH}?err={}", urlencode(err))
    } else {
        PAGE_PATH.to_string()
    };
    super::redirect(base, &loc)
}

fn urlencode(s: &str) -> String {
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
