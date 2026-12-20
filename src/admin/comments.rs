//! 后台「评论审核」页：把 remark42 的待审评论接入博客后台侧栏。
//!
//! 背景：remark42 没有独立审核后台，它的管理员控件只在评论组件内、且要求
//! 当前用户 ID 在 `ADMIN_SHARED_ID` 里；本站只启用了匿名登录，所以浏览器里
//! 拿不到管理员身份，`ADMIN_PASSWD` 的 Basic Auth 只能用于 API。之前临时做过
//! 一个同源静态页（`/comments/admin.html`），但那是孤儿路由、样式也不属于后台。
//! 本模块把审核能力接到博客自己的后台：
//!
//! - `GET  /admin/comments`：待审 / 已发布评论列表（博客后台会话鉴权）
//! - `POST /admin/comments/approve`：批准（CSRF）
//! - `POST /admin/comments/delete`：删除（CSRF）
//!
//! 服务端用 `COMMENTS_ADMIN_PASSWD` 以 Basic Auth 调 remark42 管理 API，
//! 口令不下发浏览器、不写进模板。数据源是
//! `GET /api/v1/last/1000?site=...` —— 管理员的 Basic Auth 会带上待审评论；
//! 注意 `/api/v1/find` 不带 `url` 时不返回待审评论（实测过），所以不用它。
//!
//! 动作结果走 `?msg=`（成功）/ `?err=`（失败）重定向回本页，与其它后台模块一致。

use crate::AppState;
use crate::session;
use axum::extract::{Form, OriginalUri, Query, State};
use axum::response::Response;
use chrono::DateTime;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::time::Duration;
use tower_sessions::Session;

/// 拉取的评论条数上限（remark42 `/last/{max}` 最多 1000）。
const LAST_LIMIT: u32 = 1000;
/// 调 remark42 的超时：评论在另一台容器/服务上，管理页不能被拖住。
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Deserialize, Default)]
struct RemarkUser {
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize, Default)]
struct RemarkLocator {
    #[serde(default)]
    url: String,
}

/// remark42 `/api/v1/last` 返回的评论（只取页面要展示的字段）。
#[derive(Debug, Deserialize, Default)]
struct RemarkComment {
    #[serde(default)]
    id: String,
    #[serde(default)]
    orig: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    user: RemarkUser,
    #[serde(default)]
    locator: RemarkLocator,
    #[serde(default)]
    time: String,
    #[serde(default)]
    title: String,
    #[serde(default, rename = "pendingApproval")]
    pending_approval: bool,
}

/// 动作表单：评论 id 与它所在页面的 URL（remark42 管理 API 需要 url 定位帖子）。
#[derive(Debug, Deserialize)]
pub(crate) struct ActionForm {
    #[serde(default)]
    csrf: Option<String>,
    id: String,
    url: String,
}

/// 评论系统配置是否齐全；缺失时审核页只渲染配置提示，不发起外呼。
fn settings(state: &AppState) -> Option<(String, String, String)> {
    let c = &state.config;
    let api = c.comments_api_url.trim().trim_end_matches('/').to_string();
    let site = c.comments_site_id.trim().to_string();
    let pass = c.comments_admin_passwd.trim().to_string();
    if api.is_empty() || site.is_empty() || pass.is_empty() {
        None
    } else {
        Some((api, site, pass))
    }
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(HTTP_TIMEOUT)
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {e}"))
}

/// 把 remark42 的非 2xx 响应转成一行人话（截断正文，避免把整页 HTML 塞进提示）。
fn describe_error(status: reqwest::StatusCode, body: &str) -> String {
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return "remark42 管理口令无效（检查 COMMENTS_ADMIN_PASSWD）".into();
    }
    let snippet: String = body.trim().chars().take(200).collect();
    if snippet.is_empty() {
        format!("remark42 返回 HTTP {}", status.as_u16())
    } else {
        format!("remark42 返回 HTTP {}: {snippet}", status.as_u16())
    }
}

fn fmt_time(raw: &str, tz: &chrono_tz::Tz) -> String {
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.with_timezone(tz).format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|_| raw.to_string())
}

/// 文章评论总开关（与其它后台页相同：会话 + CSRF 校验，保存后 302 回评论页）。
#[derive(Debug, Deserialize)]
pub(crate) struct ToggleForm {
    #[serde(default)]
    csrf: Option<String>,
    #[serde(default)]
    comments_enabled: String,
}

/// POST /admin/comments/toggle：开启/关闭文章评论。
pub(crate) async fn toggle(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<ToggleForm>,
) -> Response {
    if session::require_admin(&session).await.is_err() {
        return super::redirect(&state.config.base_path, "/admin/login");
    }
    if session::verify_csrf(&session, form.csrf.as_deref())
        .await
        .is_err()
    {
        return redirect_err(&state, "安全校验失败，请刷新页面后重试");
    }
    let value = if form.comments_enabled == "1" { "1" } else { "0" };
    if let Err(e) = crate::services::settings::set(&state.db, "comments_enabled", value).await {
        tracing::error!("保存评论开关失败: {e:?}");
        return redirect_err(&state, "保存失败，请重试");
    }
    redirect_msg(
        &state,
        if value == "1" {
            "已开启文章评论"
        } else {
            "已关闭文章评论"
        },
    )
}

/// GET /admin/comments：审核页。
pub(crate) async fn page(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<HashMap<String, String>>,
    uri: OriginalUri,
) -> Response {
    if session::require_admin(&session).await.is_err() {
        return super::redirect(&state.config.base_path, "/admin/login");
    }
    let (mut ctx, _csrf) = super::base_ctx(&state, &session, uri.path()).await;
    ctx.insert(
        "msg",
        query.get("msg").map(String::as_str).unwrap_or(""),
    );
    ctx.insert(
        "err",
        query.get("err").map(String::as_str).unwrap_or(""),
    );

    // 先写默认空值：配置缺失或请求失败时模板仍能渲染，不会因缺变量 500。
    let enabled = crate::services::comments::enabled(&state.db).await;
    ctx.insert("comments_enabled", &enabled);
    ctx.insert("pending", &json!([]));
    ctx.insert("published", &json!([]));
    ctx.insert("load_error", "");
    ctx.insert("load_time", "");
    ctx.insert("comments_site", "");

    if let Some((api, site, pass)) = settings(&state) {
        ctx.insert("comments_enabled", &true);
        ctx.insert("comments_site", &site);
        let tz = crate::services::timezone::site_timezone(&state.db).await;
        match fetch_comments(&api, &site, &pass).await {
            Ok(comments) => {
                let mut pending = Vec::new();
                let mut published = Vec::new();
                for c in comments {
                    let author = if c.user.name.trim().is_empty() {
                        "匿名".to_string()
                    } else {
                        c.user.name.clone()
                    };
                    let url = c.locator.url.clone();
                    // 链接只允许 http(s)：locator.url 由评论创建方提供，不能让它变成
                    // javascript: 之类的 href 落在后台页里（后台页同源）。
                    let link_url = if url.starts_with("http://") || url.starts_with("https://") {
                        url.clone()
                    } else {
                        String::new()
                    };
                    let title = if c.title.trim().is_empty() {
                        url.clone()
                    } else {
                        c.title.clone()
                    };
                    // 展示原文（Markdown 源码，模板自动转义）：不把评论 HTML
                    // 以 safe 方式塞进后台页，避免把「评论内容」变成后台可信 HTML。
                    let body = if c.orig.trim().is_empty() {
                        c.text.clone()
                    } else {
                        c.orig.clone()
                    };
                    let item = json!({
                        "id": c.id,
                        "author": author,
                        "time_display": fmt_time(&c.time, &tz),
                        "url": url,
                        "link_url": link_url,
                        "title": title,
                        "body": body,
                    });
                    if c.pending_approval {
                        pending.push(item);
                    } else {
                        published.push(item);
                    }
                }
                ctx.insert("pending", &pending);
                ctx.insert("published", &published);
                ctx.insert(
                    "load_time",
                    &chrono::Utc::now()
                        .with_timezone(&tz)
                        .format("%Y-%m-%d %H:%M:%S")
                        .to_string(),
                );
            }
            Err(e) => {
                tracing::warn!("读取 remark42 评论失败: {e}");
                ctx.insert("load_error", &e);
            }
        }
    }

    super::render_admin(&state, "comments.html", &ctx)
}

/// GET /api/v1/last/1000?site=... —— 管理员视角（含待审）。
async fn fetch_comments(
    api: &str,
    site: &str,
    pass: &str,
) -> Result<Vec<RemarkComment>, String> {
    let c = client()?;
    let res = c
        .get(format!("{api}/api/v1/last/{LAST_LIMIT}"))
        .query(&[("site", site)])
        .basic_auth("admin", Some(pass))
        .send()
        .await
        .map_err(|e| format!("请求 remark42 失败: {e}"))?;
    let status = res.status();
    let body = res
        .text()
        .await
        .map_err(|e| format!("读取 remark42 响应失败: {e}"))?;
    if !status.is_success() {
        return Err(describe_error(status, &body));
    }
    serde_json::from_str::<Vec<RemarkComment>>(&body)
        .map_err(|e| format!("remark42 返回数据无法解析: {e}"))
}

/// POST /admin/comments/approve：批准待审评论。
pub(crate) async fn approve(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<ActionForm>,
) -> Response {
    action(state, session, form, true).await
}

/// POST /admin/comments/delete：删除评论（待审未通过 = 删除，不留垃圾）。
pub(crate) async fn delete(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<ActionForm>,
) -> Response {
    action(state, session, form, false).await
}

async fn action(
    state: AppState,
    session: Session,
    form: ActionForm,
    is_approve: bool,
) -> Response {
    if session::require_admin(&session).await.is_err() {
        return super::redirect(&state.config.base_path, "/admin/login");
    }
    if session::verify_csrf(&session, form.csrf.as_deref())
        .await
        .is_err()
    {
        return redirect_err(&state, "安全校验失败，请刷新页面后重试");
    }
    let Some((api, site, pass)) = settings(&state) else {
        return redirect_err(&state, "评论系统未配置（COMMENTS_API_URL / COMMENTS_SITE_ID / COMMENTS_ADMIN_PASSWD）");
    };
    let id = form.id.trim().to_string();
    // id 来自隐藏字段；只允许 UUID/后导入评论可能出现的安全字符，防路径拼接。
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return redirect_err(&state, "评论 id 不合法");
    }
    let url = form.url.trim().to_string();
    if url.is_empty() {
        return redirect_err(&state, "缺少评论所在页面 URL");
    }

    let c = match client() {
        Ok(c) => c,
        Err(e) => return redirect_err(&state, &e),
    };
    let endpoint = if is_approve {
        format!("{api}/api/v1/admin/comment/{id}/approve")
    } else {
        format!("{api}/api/v1/admin/comment/{id}")
    };
    let mut params = vec![("site", site.as_str()), ("url", url.as_str())];
    if is_approve {
        params.push(("approved", "1"));
    }
    let builder = if is_approve {
        c.put(endpoint)
    } else {
        c.delete(endpoint)
    };
    let res = match builder
        .basic_auth("admin", Some(&pass))
        .query(&params)
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => return redirect_err(&state, &format!("请求 remark42 失败: {e}")),
    };
    let status = res.status();
    if !status.is_success() {
        let body = res.text().await.unwrap_or_default();
        return redirect_err(&state, &describe_error(status, &body));
    }
    // 仪表盘用的本地评论索引即时对齐（远程 remark42 已成功；索引是派生数据，
    // 失败只记日志，下一轮定时同步会兜底）。新评论可能尚未进索引，下一轮同步补上。
    if is_approve {
        crate::services::comment_index::mark_approved(&state.db, &id).await;
    } else {
        crate::services::comment_index::remove_comment(&state.db, &id).await;
    }
    redirect_msg(
        &state,
        if is_approve {
            "已批准评论"
        } else {
            "已删除评论"
        },
    )
}

fn redirect_msg(state: &AppState, msg: &str) -> Response {
    super::redirect(
        &state.config.base_path,
        &format!("/admin/comments?msg={}", urlencode(msg)),
    )
}

fn redirect_err(state: &AppState, err: &str) -> Response {
    super::redirect(
        &state.config.base_path,
        &format!("/admin/comments?err={}", urlencode(err)),
    )
}

/// 查询参数值百分号编码（RFC 3986：仅保留 unreserved 字符；与其它后台模块同款）。
fn urlencode(s: &str) -> String {
    let mut out = String::new();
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
