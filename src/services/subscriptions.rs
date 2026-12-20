//! 邮件订阅服务：订阅者管理、双重确认 / 退订、发文通知投递。
//!
//! 流程：
//! 1. 读者在 `/subscribe` 提交邮箱 + 订阅范围（可多选：`all` / `category:{slug}` / `column:{slug}`，
//!    勾选 `all` 时其它范围忽略）+ 勾选同意 → 库中按范围记 `pending`（共用 `confirm_group`）
//!    并发送一封确认邮件；
//! 2. 点击确认链接（[`confirm_subscription`]，48 小时内有效）→ `active`；
//! 3. 文章发布时（[`notify_post_published`]）按范围匹配 `active` 订阅者逐封发送通知，
//!    每封邮件页脚带该订阅者专属退订链接（`unsubscribe_token`）；
//! 4. 点击退订链接（[`unsubscribe`]）→ `unsubscribed`，不再发送。
//!
//! 发送记录写 `subscriber_deliveries`（成功 / 失败 + 错误信息），用于后台查看、
//! 发文通知去重（同一订阅者同一文章只发一次）与每日发送上限计数（按站点时区自然日）。
//! 凭据与推送服务配置见 [`crate::services::email`]。

use crate::config::Config;
use crate::db::Db;
use crate::error::AppError;
use crate::models::{Post, PostStatus, PostType};
use crate::services::email::{self, EmailConfig, EmailMessage};
use crate::services::{columns, settings, taxonomy, timezone};
use crate::util::html_escape;
use crate::web::front::{normalized_site_url, share_summary};
use chrono::{DateTime, Duration, SecondsFormat, TimeZone, Utc};
use rand::TryRng;
use rand::rngs::SysRng;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::FromRow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// 订阅范围：全部文章。
pub const SCOPE_ALL: &str = "all";
/// 确认链接有效期（小时）。
pub const CONFIRM_TTL_HOURS: i64 = 48;
/// 后台订阅者列表展示上限。
pub const LIST_LIMIT: i64 = 1000;

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Subscriber {
    pub id: i64,
    pub email: String,
    pub scope: String,
    pub status: String,
    pub token: String,
    pub unsubscribe_token: String,
    pub created_at: DateTime<Utc>,
    pub confirmed_at: Option<DateTime<Utc>>,
    pub unsubscribed_at: Option<DateTime<Utc>>,
}

/// 发文通知结果统计。
#[derive(Debug, Default, Clone, Serialize)]
pub struct NotifySummary {
    /// 按范围匹配到的 active 订阅者数。
    pub matched: usize,
    /// 成功发送数。
    pub sent: usize,
    /// 发送失败数。
    pub failed: usize,
    /// 跳过数（超每日上限 / 已发过 / 配置不完整）。
    pub skipped: usize,
}

/// 公开订阅提交结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubscribeOutcome {
    /// 已发送确认邮件（新订阅或重发确认）。
    ConfirmationSent,
    /// 该邮箱已订阅此范围且已确认。
    AlreadySubscribed,
}

/// 点击确认链接的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmOutcome {
    Confirmed,
    AlreadyConfirmed,
    Expired,
    Invalid,
}

/// 点击退订链接的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsubscribeOutcome {
    Unsubscribed,
    AlreadyUnsubscribed,
    Invalid,
}

/// 邮件订阅总开关：`settings.email_sub_enabled == "1"`。
pub async fn email_sub_enabled(db: &Db) -> bool {
    matches!(
        settings::get(db, "email_sub_enabled").await,
        Ok(Some(v)) if v == "1"
    )
}

/// 站点公开 URL 前缀：`site_url`（规范化）+ `base_path`（去掉末尾 `/`）。
pub fn public_base(config: &Config) -> String {
    let origin = normalized_site_url(&config.site_url).unwrap_or_default();
    let base = config.base_path.trim_end_matches('/');
    format!("{origin}{base}")
}

/// 站点名称（settings 优先，空则默认「我的博客」）。
pub async fn site_name(db: &Db) -> String {
    settings::get(db, "site_name")
        .await
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "我的博客".to_string())
}

// ---------- 订阅范围 ----------

/// 校验并规范化订阅范围：`all` / `category:{slug}` / `column:{slug}`（合法返回 Some）。
pub async fn validate_scope(db: &Db, scope: &str) -> Result<Option<String>, AppError> {
    let scope = scope.trim();
    if scope == SCOPE_ALL {
        return Ok(Some(SCOPE_ALL.to_string()));
    }
    if let Some(slug) = scope.strip_prefix("category:") {
        if taxonomy::get_category_by_slug(db, slug).await?.is_some() {
            return Ok(Some(scope.to_string()));
        }
        return Ok(None);
    }
    if let Some(slug) = scope.strip_prefix("column:") {
        if columns::get_column_by_slug(db, slug).await?.is_some() {
            return Ok(Some(scope.to_string()));
        }
        return Ok(None);
    }
    Ok(None)
}

/// 订阅范围展示名称：全部文章 / 分类：xx / 专栏：xx。
pub async fn scope_label(db: &Db, scope: &str) -> String {
    if scope == SCOPE_ALL {
        return "全部文章".to_string();
    }
    if let Some(slug) = scope.strip_prefix("category:") {
        return match taxonomy::get_category_by_slug(db, slug).await {
            Ok(Some(c)) => format!("分类：{}", c.name),
            _ => format!("分类：{slug}"),
        };
    }
    if let Some(slug) = scope.strip_prefix("column:") {
        return match columns::get_column_by_slug(db, slug).await {
            Ok(Some(c)) => format!("专栏：{}", c.name),
            _ => format!("专栏：{slug}"),
        };
    }
    scope.to_string()
}

/// 订阅页的层级范围选项：全部文章 / 分类（可多选）/ 专栏（可多选）。
/// 三组互斥：勾选其中一组时，其它组的选项不可选。
pub async fn scope_groups(db: &Db) -> Result<Vec<Value>, AppError> {
    let mut groups = vec![json!({
        "key": "all",
        "label": "全部文章",
        "options": [{ "value": SCOPE_ALL, "label": "全部文章" }],
    })];
    let categories: Vec<Value> = taxonomy::list_categories(db)
        .await?
        .into_iter()
        .map(|c| json!({ "value": format!("category:{}", c.slug), "label": c.name }))
        .collect();
    if !categories.is_empty() {
        groups.push(json!({ "key": "category", "label": "分类", "options": categories }));
    }
    let columns: Vec<Value> = columns::list_columns(db)
        .await?
        .into_iter()
        .map(|c| json!({ "value": format!("column:{}", c.slug), "label": c.name }))
        .collect();
    if !columns.is_empty() {
        groups.push(json!({ "key": "column", "label": "专栏", "options": columns }));
    }
    Ok(groups)
}

/// 规范化多选范围：去空白、去重、保序；包含 `all` 时只保留 `all`。
pub fn normalize_scopes(scopes: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in scopes {
        let s = raw.trim();
        if s.is_empty() || out.iter().any(|v| v == s) {
            continue;
        }
        out.push(s.to_string());
    }
    if out.iter().any(|s| s == SCOPE_ALL) {
        return vec![SCOPE_ALL.to_string()];
    }
    out
}

// ---------- 校验与工具 ----------

/// 邮箱格式的务实校验：非空、≤254 字符、无空白/控制字符、单 `@`、域名含 `.`。
pub fn valid_email(raw: &str) -> bool {
    let s = raw.trim();
    if s.is_empty() || s.len() > 254 {
        return false;
    }
    if s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    if local.is_empty() || domain.is_empty() || domain.contains('@') {
        return false;
    }
    if !domain.contains('.') || domain.starts_with('.') || domain.ends_with('.') {
        return false;
    }
    if local.starts_with('.') || local.ends_with('.') || local.contains("..") {
        return false;
    }
    true
}

fn now_str() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn random_token() -> Result<String, AppError> {
    let mut buf = [0u8; 24];
    SysRng
        .try_fill_bytes(&mut buf)
        .map_err(|e| AppError::Internal(format!("系统随机数生成失败: {e}")))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

// ---------- 订阅者 CRUD ----------

const SUBSCRIBER_COLUMNS: &str = "id, email, scope, status, token, unsubscribe_token, \
     created_at, confirmed_at, unsubscribed_at";

pub async fn get_subscriber(db: &Db, id: i64) -> Result<Option<Subscriber>, AppError> {
    let sql = format!("SELECT {SUBSCRIBER_COLUMNS} FROM subscribers WHERE id = ?");
    Ok(sqlx::query_as::<_, Subscriber>(&sql)
        .bind(id)
        .fetch_optional(db)
        .await?)
}

async fn get_by_column(db: &Db, column: &str, value: &str) -> Result<Option<Subscriber>, AppError> {
    let sql = format!("SELECT {SUBSCRIBER_COLUMNS} FROM subscribers WHERE {column} = ?");
    Ok(sqlx::query_as::<_, Subscriber>(&sql)
        .bind(value)
        .fetch_optional(db)
        .await?)
}

/// 后台订阅者列表（最新在前，最多 [`LIST_LIMIT`] 条）。
pub async fn list_subscribers(db: &Db) -> Result<Vec<Subscriber>, AppError> {
    let sql = format!("SELECT {SUBSCRIBER_COLUMNS} FROM subscribers ORDER BY id DESC LIMIT ?");
    Ok(sqlx::query_as::<_, Subscriber>(&sql)
        .bind(LIST_LIMIT)
        .fetch_all(db)
        .await?)
}

/// 删除订阅者（后台管理操作）。
pub async fn delete_subscriber(db: &Db, id: i64) -> Result<(), AppError> {
    sqlx::query("DELETE FROM subscribers WHERE id = ?")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

// ---------- 公开订阅 / 确认 / 退订 ----------

/// 公开订阅（可多选范围）：校验 → 写入 / 重置待确认范围的 pending 记录（共用确认组）
/// → 发送一封确认邮件，邮件内列出本次需要确认的全部范围。
pub async fn public_subscribe(
    db: &Db,
    config: &Config,
    email: &str,
    scopes: &[String],
    agree: bool,
) -> Result<SubscribeOutcome, String> {
    if !email_sub_enabled(db).await {
        return Err("邮件订阅未开启".to_string());
    }
    let email = email.trim().to_lowercase();
    if !valid_email(&email) {
        return Err("请输入有效的邮箱地址".to_string());
    }
    if !agree {
        return Err("请先勾选同意接收邮件".to_string());
    }
    let selected = normalize_scopes(scopes);
    if selected.is_empty() {
        return Err("请至少选择一个订阅范围".to_string());
    }
    let mut scopes: Vec<String> = Vec::with_capacity(selected.len());
    for s in &selected {
        let v = validate_scope(db, s)
            .await
            .map_err(|e| format!("订阅范围校验失败: {}", e.message()))?
            .ok_or_else(|| "订阅范围不存在".to_string())?;
        if !scopes.contains(&v) {
            scopes.push(v);
        }
    }
    // 包含「全部文章」时其它范围无需保留
    if scopes.iter().any(|s| s == SCOPE_ALL) {
        scopes = vec![SCOPE_ALL.to_string()];
    }
    // 「全部文章」/「分类」/「专栏」三类互斥：分类与专栏不能同时选
    let has_category = scopes.iter().any(|s| s.starts_with("category:"));
    let has_column = scopes.iter().any(|s| s.starts_with("column:"));
    if has_category && has_column {
        return Err("「分类」与「专栏」订阅只能选择其中一类".to_string());
    }

    let existing: Vec<Subscriber> = sqlx::query_as::<_, Subscriber>(&format!(
        "SELECT {SUBSCRIBER_COLUMNS} FROM subscribers WHERE email = ?"
    ))
    .bind(&email)
    .fetch_all(db)
    .await
    .map_err(|e| format!("读取订阅记录失败: {e}"))?;
    let by_scope: HashMap<&str, &Subscriber> =
        existing.iter().map(|s| (s.scope.as_str(), s)).collect();

    // 已 active 的范围无需再确认；仅对待确认 / 已退订 / 未存在的范围发确认
    let actionable: Vec<&String> = scopes
        .iter()
        .filter(|scope| {
            by_scope
                .get(scope.as_str())
                .is_none_or(|s| s.status != "active")
        })
        .collect();
    if actionable.is_empty() {
        return Ok(SubscribeOutcome::AlreadySubscribed);
    }
    // 防刷：待确认范围全部处于 60 秒冷却期内则不再重复发送确认邮件
    let all_recent_pending = actionable.iter().all(|scope| {
        by_scope.get(scope.as_str()).is_some_and(|sub| {
            sub.status == "pending" && Utc::now() - sub.created_at < Duration::seconds(60)
        })
    });
    if all_recent_pending {
        return Ok(SubscribeOutcome::ConfirmationSent);
    }

    let cfg = EmailConfig::from_settings(db)
        .await
        .map_err(|e| format!("读取邮件配置失败: {}", e.message()))?
        .ok_or_else(|| "邮件推送尚未配置，暂无法订阅".to_string())?;
    let group_token = random_token().map_err(|e| e.message().to_string())?;
    let now = now_str();
    for scope in &actionable {
        let token = random_token().map_err(|e| e.message().to_string())?;
        let unsub_token = random_token().map_err(|e| e.message().to_string())?;
        match by_scope.get(scope.as_str()) {
            Some(sub) => {
                sqlx::query(
                    "UPDATE subscribers SET status = 'pending', token = ?, confirm_group = ?, \
                     unsubscribe_token = ?, created_at = ?, confirmed_at = NULL, \
                     unsubscribed_at = NULL WHERE id = ?",
                )
                .bind(&token)
                .bind(&group_token)
                .bind(&unsub_token)
                .bind(&now)
                .bind(sub.id)
                .execute(db)
                .await
                .map_err(|e| format!("更新订阅记录失败: {e}"))?;
            }
            None => {
                sqlx::query(
                    "INSERT INTO subscribers(email, scope, status, token, confirm_group, \
                     unsubscribe_token, created_at) VALUES (?, ?, 'pending', ?, ?, ?, ?)",
                )
                .bind(&email)
                .bind(scope)
                .bind(&token)
                .bind(&group_token)
                .bind(&unsub_token)
                .bind(&now)
                .execute(db)
                .await
                .map_err(|e| format!("写入订阅记录失败: {e}"))?;
            }
        }
    }

    let site = site_name(db).await;
    let mut labels = Vec::with_capacity(actionable.len());
    for scope in &actionable {
        labels.push(scope_label(db, scope).await);
    }
    let label = labels.join("、");
    let base = public_base(config);
    let confirm_url = format!("{base}/subscribe/confirm?token={group_token}");
    let msg = confirm_message(&site, &label, &base, &confirm_url, &email).with_template(
        cfg.template_confirm,
        email::fit_template_data(
            json!({ "site": site, "label": label, "token": group_token }),
            &["label", "site"],
        ),
    );
    let client = email::client()?;
    email::send(&cfg, &client, &msg).await.map_err(|e| {
        tracing::warn!("发送订阅确认邮件失败: {e}");
        "确认邮件发送失败，请稍后重试".to_string()
    })?;
    Ok(SubscribeOutcome::ConfirmationSent)
}

/// 点击邮件中的确认链接：同一确认组的 `pending` → `active`（48 小时内有效）。
///
/// 兼容旧链接：`confirm_group` 查不到时按旧 `token` 列查找。
pub async fn confirm_subscription(db: &Db, token: &str) -> Result<ConfirmOutcome, AppError> {
    let token = token.trim();
    if token.is_empty() {
        return Ok(ConfirmOutcome::Invalid);
    }
    let sql =
        format!("SELECT {SUBSCRIBER_COLUMNS} FROM subscribers WHERE confirm_group = ? ORDER BY id");
    let mut subs: Vec<Subscriber> = sqlx::query_as::<_, Subscriber>(&sql)
        .bind(token)
        .fetch_all(db)
        .await?;
    if subs.is_empty() {
        match get_by_column(db, "token", token).await? {
            Some(sub) => subs.push(sub),
            None => return Ok(ConfirmOutcome::Invalid),
        }
    }
    let pending: Vec<&Subscriber> = subs.iter().filter(|s| s.status == "pending").collect();
    if pending.is_empty() {
        if subs.iter().all(|s| s.status == "active") {
            return Ok(ConfirmOutcome::AlreadyConfirmed);
        }
        return Ok(ConfirmOutcome::Invalid);
    }
    let now = Utc::now();
    let live: Vec<&Subscriber> = pending
        .into_iter()
        .filter(|s| now - s.created_at <= Duration::hours(CONFIRM_TTL_HOURS))
        .collect();
    if live.is_empty() {
        return Ok(ConfirmOutcome::Expired);
    }
    let now_s = now_str();
    for sub in &live {
        sqlx::query("UPDATE subscribers SET status = 'active', confirmed_at = ? WHERE id = ?")
            .bind(&now_s)
            .bind(sub.id)
            .execute(db)
            .await?;
    }
    // 该邮箱一旦确认「全部文章」，其它范围即为冗余，直接清理避免重复通知
    let has_all: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM subscribers WHERE email = ? AND scope = ? AND status = 'active'",
    )
    .bind(&subs[0].email)
    .bind(SCOPE_ALL)
    .fetch_one(db)
    .await?;
    if has_all > 0 {
        sqlx::query(
            "DELETE FROM subscribers WHERE email = ? AND scope <> ? AND status IN ('active', 'pending')",
        )
        .bind(&subs[0].email)
        .bind(SCOPE_ALL)
        .execute(db)
        .await?;
    }
    Ok(ConfirmOutcome::Confirmed)
}

/// 点击邮件页脚的退订链接：→ `unsubscribed`。
pub async fn unsubscribe(db: &Db, token: &str) -> Result<UnsubscribeOutcome, AppError> {
    let token = token.trim();
    if token.is_empty() {
        return Ok(UnsubscribeOutcome::Invalid);
    }
    let Some(sub) = get_by_column(db, "unsubscribe_token", token).await? else {
        return Ok(UnsubscribeOutcome::Invalid);
    };
    if sub.status == "unsubscribed" {
        return Ok(UnsubscribeOutcome::AlreadyUnsubscribed);
    }
    sqlx::query("UPDATE subscribers SET status = 'unsubscribed', unsubscribed_at = ? WHERE id = ?")
        .bind(now_str())
        .bind(sub.id)
        .execute(db)
        .await?;
    Ok(UnsubscribeOutcome::Unsubscribed)
}

// ---------- 邮件内容 ----------

/// 邮件顶部品牌头像：`modern` 主题自带的品牌资产，随主题静态资源公网可达。
const EMAIL_AVATAR_PATH: &str = "/theme/modern/static/brand/avatar.png";

/// 邮件顶部的品牌头像（48px 圆角方，与站点图标一致）。
/// 腾讯云 SES 模板里写死同样的地址（模板审核要求固定域名）。
fn avatar_html(base: &str, site: &str) -> String {
    format!(
        "<p style=\"margin:0 0 16px;\"><img src=\"{}{}\" width=\"48\" height=\"48\" alt=\"{}\" \
         style=\"display:block;width:48px;height:48px;border-radius:12px;border:0;\"></p>",
        html_escape(base),
        EMAIL_AVATAR_PATH,
        html_escape(site)
    )
}

fn confirm_message(
    site: &str,
    label: &str,
    base: &str,
    confirm_url: &str,
    to: &str,
) -> EmailMessage {
    let site_e = html_escape(site);
    let label_e = html_escape(label);
    let url_e = html_escape(confirm_url);
    let html = format!(
        "<div style=\"font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,'Helvetica Neue',Arial,sans-serif;font-size:15px;line-height:1.7;color:#222;\">\
         {}\
         <h2 style=\"font-size:18px;margin:0 0 16px;\">确认订阅「{site_e}」</h2>\
         <p>你正在订阅「{site_e}」的更新：<strong>{label_e}</strong>。</p>\
         <p><a href=\"{url_e}\" style=\"color:#0b7285;\">点击确认订阅</a></p>\
         <p style=\"color:#666;font-size:13px;\">若按钮无法点击，请复制以下链接到浏览器打开：<br>{url_e}</p>\
         <p style=\"color:#666;font-size:13px;\">链接 {CONFIRM_TTL_HOURS} 小时内有效；如果不是你本人操作，请忽略本邮件，你的邮箱不会被加入订阅列表。</p>\
         </div>",
        avatar_html(base, site)
    );
    let text = format!(
        "确认订阅「{site}」（{label}）：\n{confirm_url}\n\n链接 {CONFIRM_TTL_HOURS} 小时内有效；如果不是你本人操作，请忽略本邮件。"
    );
    EmailMessage {
        to: to.to_string(),
        subject: format!("请确认订阅「{site}」"),
        html,
        text,
        template: None,
    }
}

fn notification_message(
    site: &str,
    label: &str,
    base: &str,
    post: &Post,
    to: &str,
    unsubscribe_token: &str,
) -> EmailMessage {
    let url = format!("{base}/post/{}", post.uuid);
    let unsub_url = format!("{base}/subscribe/unsubscribe?token={unsubscribe_token}");
    let title = post.title.as_str();
    let summary = share_summary(&post.excerpt, &post.content_md);
    let site_e = html_escape(site);
    let title_e = html_escape(&post.title);
    let summary_e = html_escape(&summary);
    let url_e = html_escape(&url);
    let label_e = html_escape(label);
    let unsub_e = html_escape(&unsub_url);
    let html = format!(
        "<div style=\"font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,'Helvetica Neue',Arial,sans-serif;font-size:15px;line-height:1.7;color:#222;\">\
         {}\
         <h2 style=\"font-size:19px;margin:0 0 12px;\"><a href=\"{url_e}\" style=\"color:#0b7285;text-decoration:none;\">{title_e}</a></h2>\
         <p>{summary_e}</p>\
         <p><a href=\"{url_e}\" style=\"color:#0b7285;\">阅读全文</a></p>\
         <hr style=\"border:none;border-top:1px solid #e5e5e5;margin:24px 0 12px;\">\
         <p style=\"color:#666;font-size:12px;\">你收到这封邮件是因为订阅了「{site_e}」的{label_e}。\
         <a href=\"{unsub_e}\" style=\"color:#666;\">退订</a></p>\
         </div>",
        avatar_html(base, site)
    );
    let text = format!(
        "{title}\n\n{summary}\n\n阅读全文：{url}\n\n你收到这封邮件是因为订阅了「{site}」的{label}。退订：{unsub_url}"
    );
    EmailMessage {
        to: to.to_string(),
        subject: format!("{site} · {}", post.title),
        html,
        text,
        template: None,
    }
}

// ---------- 发文通知 ----------

/// 发送测试邮件（后台「订阅管理」使用）：验证推送服务配置是否可用。
pub async fn send_test_email(db: &Db, config: &Config, to: &str) -> Result<(), String> {
    let to = to.trim();
    if !valid_email(to) {
        return Err("请输入有效的测试收件邮箱".to_string());
    }
    let cfg = EmailConfig::from_settings(db)
        .await
        .map_err(|e| e.message().to_string())?
        .ok_or_else(|| {
            "邮件推送配置不完整：请填写 AccessKey ID / Secret 与发件人邮箱".to_string()
        })?;
    let site = site_name(db).await;
    let base = public_base(config);
    let msg = EmailMessage {
        to: to.to_string(),
        subject: format!("「{site}」邮件推送测试"),
        html: format!(
            "<div style=\"font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,'Helvetica Neue',Arial,sans-serif;font-size:15px;line-height:1.7;color:#222;\">\
             {}<p>这是一封来自「{}」的测试邮件，收到说明邮件推送配置可用。</p></div>",
            avatar_html(&base, &site),
            html_escape(&site)
        ),
        text: format!("这是一封来自「{site}」的测试邮件，收到说明邮件推送配置可用。"),
        template: None,
    }
    .with_template(
        cfg.template_test,
        email::fit_template_data(json!({ "site": site }), &["site"]),
    );
    let client = email::client()?;
    email::send(&cfg, &client, &msg).await
}

/// 站点时区当日（自然日）已成功发送的邮件数。
async fn sent_today(db: &Db) -> Result<i64, AppError> {
    let tz = timezone::site_timezone(db).await;
    let local_now = Utc::now().with_timezone(&tz);
    let start_utc = local_now
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|naive| tz.from_local_datetime(&naive).single())
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|| Utc::now() - Duration::hours(24));
    let since = start_utc.to_rfc3339_opts(SecondsFormat::Secs, true);
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM subscriber_deliveries WHERE status = 'sent' AND created_at >= ?",
    )
    .bind(since)
    .fetch_one(db)
    .await?;
    Ok(count)
}

/// 某条已发布文章的通知应发送到的范围集合（全部 + 所属分类 + 所属专栏）。
async fn matching_scopes(db: &Db, post: &Post) -> Result<Vec<String>, AppError> {
    let mut scopes = vec![SCOPE_ALL.to_string()];
    if let Some(cat_id) = post.category_id {
        if let Some(cat) = taxonomy::get_category_by_id(db, cat_id).await? {
            scopes.push(format!("category:{}", cat.slug));
        }
    }
    if let Some(col_id) = post.column_id {
        if let Some(col) = columns::get_column_by_id(db, col_id).await? {
            scopes.push(format!("column:{}", col.slug));
        }
    }
    Ok(scopes)
}

/// 文章发布后向匹配的 `active` 订阅者发送通知邮件。
///
/// - 仅已发布普通文章（`PostType::Post`）触发；邮件订阅未开启 / 推送未配置时跳过；
/// - 同一订阅者（按邮箱）同一文章只发一次（按 successful 记录去重）；
/// - 每日发送上限（`email_daily_limit`，按站点时区自然日）用尽后跳过剩余收件人。
pub async fn notify_post_published(
    db: &Db,
    config: &Config,
    post: &Post,
) -> Result<NotifySummary, AppError> {
    let mut summary = NotifySummary::default();
    if post.status != PostStatus::Published || post.post_type != PostType::Post {
        return Ok(summary);
    }
    if !email_sub_enabled(db).await {
        return Ok(summary);
    }
    let Some(cfg) = EmailConfig::from_settings(db).await? else {
        tracing::warn!("邮件订阅已开启但邮件推送配置不完整，跳过发文通知");
        return Ok(summary);
    };

    let scopes = matching_scopes(db, post).await?;
    let sql =
        format!("SELECT {SUBSCRIBER_COLUMNS} FROM subscribers WHERE status = 'active' ORDER BY id");
    let all_subs: Vec<Subscriber> = sqlx::query_as::<_, Subscriber>(&sql).fetch_all(db).await?;
    // 同一邮箱可能订阅了多个会命中本文章的范围：按邮箱去重，只发一封
    let mut seen_emails = HashSet::new();
    let targets: Vec<Subscriber> = all_subs
        .into_iter()
        .filter(|s| scopes.contains(&s.scope))
        .filter(|s| seen_emails.insert(s.email.clone()))
        .collect();
    summary.matched = targets.len();
    if targets.is_empty() {
        return Ok(summary);
    }

    let client = match email::client() {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("创建邮件 HTTP 客户端失败，跳过发文通知: {e}");
            summary.skipped = summary.matched;
            return Ok(summary);
        }
    };
    let site = site_name(db).await;
    let base = public_base(config);
    let mut labels: HashMap<String, String> = HashMap::new();
    let mut remaining = (cfg.daily_limit - sent_today(db).await?).max(0);

    for sub in targets {
        if remaining <= 0 {
            summary.skipped += 1;
            continue;
        }
        let already: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM subscriber_deliveries \
             WHERE email = ? AND post_id = ? AND status = 'sent'",
        )
        .bind(&sub.email)
        .bind(post.id)
        .fetch_one(db)
        .await?;
        if already > 0 {
            summary.skipped += 1;
            continue;
        }
        let label = if let Some(l) = labels.get(&sub.scope) {
            l.clone()
        } else {
            let l = scope_label(db, &sub.scope).await;
            labels.insert(sub.scope.clone(), l.clone());
            l
        };
        let mut msg = notification_message(
            &site,
            &label,
            &base,
            post,
            &sub.email,
            &sub.unsubscribe_token,
        );
        if let Some(template_id) = cfg.template_notify {
            let summary = share_summary(&post.excerpt, &post.content_md);
            let data = email::fit_template_data(
                json!({
                    "site": site.as_str(),
                    "label": label.as_str(),
                    "title": post.title.as_str(),
                    "summary": summary.as_str(),
                    "uuid": post.uuid.as_str(),
                    "unsubscribe_token": sub.unsubscribe_token.as_str(),
                }),
                &["summary", "title", "label"],
            );
            msg = msg.with_template(Some(template_id), data);
        }
        let res = email::send(&cfg, &client, &msg).await;
        let (status, error) = match &res {
            Ok(()) => ("sent", String::new()),
            Err(e) => {
                tracing::warn!("发送订阅通知失败（{}）: {e}", sub.email);
                ("failed", e.chars().take(500).collect::<String>())
            }
        };
        sqlx::query(
            "INSERT INTO subscriber_deliveries(subscriber_id, post_id, email, status, error, created_at) \
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(sub.id)
        .bind(post.id)
        .bind(&sub.email)
        .bind(status)
        .bind(&error)
        .bind(now_str())
        .execute(db)
        .await?;
        if res.is_ok() {
            summary.sent += 1;
            remaining -= 1;
        } else {
            summary.failed += 1;
        }
    }
    Ok(summary)
}

/// 异步触发发文通知（不阻塞文章保存请求）。
pub fn spawn_notify_post_published(db: Db, config: Arc<Config>, post: Post) {
    tokio::spawn(async move {
        if let Err(e) = notify_post_published(&db, &config, &post).await {
            tracing::warn!("邮件订阅发文通知任务失败: {e:?}");
        }
    });
}

/// 发送记录行（后台「订阅管理」展示用；LEFT JOIN 文章标题）。
#[derive(Debug, Clone, FromRow, Serialize)]
pub struct DeliveryRow {
    pub id: i64,
    pub subscriber_id: i64,
    pub post_id: i64,
    pub email: String,
    pub status: String,
    pub error: String,
    pub created_at: DateTime<Utc>,
    pub post_title: Option<String>,
    pub post_uuid: Option<String>,
}

/// 最近 `limit` 条发送记录（最新在前）。
pub async fn list_deliveries(db: &Db, limit: i64) -> Result<Vec<DeliveryRow>, AppError> {
    let rows = sqlx::query_as::<_, DeliveryRow>(
        "SELECT d.id, d.subscriber_id, d.post_id, d.email, d.status, d.error, d.created_at, \
                p.title AS post_title, p.uuid AS post_uuid \
         FROM subscriber_deliveries d LEFT JOIN posts p ON p.id = d.post_id \
         ORDER BY d.id DESC LIMIT ?",
    )
    .bind(limit)
    .fetch_all(db)
    .await?;
    Ok(rows)
}

/// 站点时区当日已成功发送数（后台展示每日配额用）。
pub async fn sent_today_count(db: &Db) -> Result<i64, AppError> {
    sent_today(db).await
}

/// 后台「订阅管理」页的订阅者状态统计：`(active, pending, unsubscribed)`。
pub async fn subscriber_counts(db: &Db) -> Result<(i64, i64, i64), AppError> {
    let rows: Vec<(String, i64)> =
        sqlx::query_as("SELECT status, COUNT(*) FROM subscribers GROUP BY status")
            .fetch_all(db)
            .await?;
    let mut active = 0;
    let mut pending = 0;
    let mut unsubscribed = 0;
    for (status, count) in rows {
        match status.as_str() {
            "active" => active = count,
            "pending" => pending = count,
            "unsubscribed" => unsubscribed = count,
            _ => {}
        }
    }
    Ok((active, pending, unsubscribed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_email_accepts_common_addresses() {
        assert!(valid_email("reader@example.com"));
        assert!(valid_email(" a.b+tag@sub.example.cn "));
        assert!(!valid_email(""));
        assert!(!valid_email("no-at"));
        assert!(!valid_email("a@b"));
        assert!(!valid_email("a b@example.com"));
        assert!(!valid_email("a@@example.com"));
        assert!(!valid_email("a@.example.com"));
        assert!(!valid_email("a..b@example.com"));
    }
}
