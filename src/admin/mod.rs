//! 后台管理路由：登录 / 登出 / 首启 setup / 仪表盘。
//!
//! T12 起页面统一渲染到 `assets/admin_templates/`（`include_str!` 编译期嵌入，
//! `build_tera` 注册进 `AppState::tera_admin`），`layout.html` 提供侧边栏导航
//! 与 CSRF meta。后台页全部附 `Cache-Control: no-store`（M19），渲染走 tera
//! 自动转义（M22：输出用户内容一律 `{{ }}`，脚本/HTML 不落地在模板里）。

use crate::AppState;
use crate::error::AppError;
use crate::services::posts as posts_service;
use crate::services::{settings as settings_service, stats as stats_service};
use crate::{auth, session};
use axum::Router;
use axum::extract::{ConnectInfo, Form, OriginalUri, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use chrono::{DateTime, Days, FixedOffset, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::SocketAddr;
use tera::{Context, Tera};
use tower_sessions::Session;

pub mod analytics;
pub mod attachments;
pub mod backup;
pub mod columns;
pub mod comments;
pub mod migrate;
pub mod moments;
pub mod posts;
pub mod settings;
pub mod stats;
pub mod subscriptions;
pub mod system;
pub mod taxonomy;
pub mod themes;
pub mod tokens;
pub mod trails;

/// 后台时间显示时区偏移（Asia/Shanghai，UTC+8；T17 允许配置时区后再调整）。
const TZ_OFFSET_SECS: i32 = 8 * 3600;

/// 受信任反代（统一入口 SSO）直通鉴权中间件。
///
/// nginx 的 `auth_request` 向 oauth2-proxy 校验会话，通过后才把请求转过来，
/// 并注入 `X-Hancic-Proxy-Secret` 头；头的值与 `TRUSTED_PROXY_SECRET` 一致时，
/// 这里把会话直接标记为管理员（与口令登录写入的 `user_id` 相同），
/// 于是后台页面与 `/api/*` 的会话鉴权都能通过。
///
/// 密钥为空（未配置）时本中间件不做任何事 —— fail-closed。
async fn proxy_auth(
    State(state): State<AppState>,
    headers: HeaderMap,
    session: Session,
    req: Request,
    next: Next,
) -> Response {
    let expected = state.config.trusted_proxy_secret.as_str();
    let provided = headers
        .get(session::PROXY_AUTH_HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    if !expected.is_empty() && session::proxy_secret_matches(provided, expected) {
        // 已标记为管理员则无需重复写入（写 session 会触发一次存储往返）。
        let already = matches!(
            session.get::<i64>(session::USER_ID_KEY).await,
            Ok(Some(session::ADMIN_ID))
        );
        if !already {
            if let Err(err) = session.insert(session::USER_ID_KEY, session::ADMIN_ID).await {
                tracing::warn!("受信任反代写入管理员会话失败: {err:?}");
            }
        }
    }
    next.run(req).await
}

pub fn router(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/login", get(login_page).post(post_login))
        .route("/logout", get(logout))
        .route("/setup", get(setup_page).post(post_setup))
        .route("/", get(admin_index))
        .route("/posts", get(posts::list).post(posts::create))
        .route("/posts/new", get(posts::new_page))
        .route("/posts/{id}/edit", get(posts::edit_page))
        .route("/posts/{id}/update", post(posts::update))
        .route("/posts/{id}/delete", post(posts::delete))
        .route("/posts/{id}/autosave", post(posts::autosave))
        .route("/moments", get(moments::list).post(moments::create))
        .route("/moments/{id}/delete", post(moments::delete))
        .route("/moments/{id}/update", post(moments::update))
        .route("/attachments", get(attachments::list))
        .route("/attachments/{id}/delete", post(attachments::delete))
        .route("/attachments/upload", get(attachments::upload_page))
        .route("/api/attachments", get(attachments::api_list))
        .route("/taxonomy", get(taxonomy::list))
        .route("/taxonomy/categories", post(taxonomy::create_category))
        .route(
            "/taxonomy/categories/{id}/update",
            post(taxonomy::update_category),
        )
        .route(
            "/taxonomy/categories/{id}/delete",
            post(taxonomy::delete_category),
        )
        .route("/taxonomy/tags", post(taxonomy::create_tag))
        .route("/taxonomy/tags/{id}/delete", post(taxonomy::delete_tag))
        .route("/columns", get(columns::list).post(columns::create))
        .route("/columns/reorder", post(columns::reorder))
        .route("/columns/{id}", get(columns::detail))
        .route("/columns/{id}/update", post(columns::update))
        .route("/columns/{id}/delete", post(columns::delete))
        .route("/columns/{id}/posts/add", post(columns::add_post))
        .route("/columns/{id}/posts/remove", post(columns::remove_post))
        .route("/columns/{id}/posts/reorder", post(columns::reorder_posts))
        .route("/trails", get(trails::list))
        .route(
            "/trails/upload",
            post(trails::upload).layer(axum::extract::DefaultBodyLimit::max(
                trails::GPX_MAX_BYTES * trails::MAX_TRAIL_FILES + 1024 * 1024,
            )),
        )
        .route("/trails/{id}/update", post(trails::update))
        .route("/trails/{id}/delete", post(trails::delete))
        .route("/settings", get(settings::page))
        .route("/settings/save", post(settings::save))
        .route("/system", get(system::page))
        .route("/help", get(help_page))
        .route("/system/save", post(system::save))
        .route("/system/password", post(system::password))
        .route("/themes", get(themes::list))
        .route("/themes/import", post(themes::import))
        .route("/themes/{name}/activate", post(themes::activate))
        .route("/themes/{name}/uninstall", post(themes::uninstall))
        .route("/themes/{name}/preview", get(themes::preview))
        .route("/stats", get(admin_index)) // 历史路由兼容：统计已合并进仪表盘
        .route("/stats/clear", post(stats::clear))
        .route("/analytics", get(analytics::page))
        .route("/analytics/fleet/mark", post(analytics::mark_fleet))
        .route("/analytics/fleet/unmark", post(analytics::unmark_fleet))
        .route("/comments", get(comments::page))
        .route("/comments/approve", post(comments::approve))
        .route("/comments/delete", post(comments::delete))
        .route("/comments/toggle", post(comments::toggle))
        .route("/subscriptions", get(subscriptions::page))
        .route(
            "/subscriptions/settings",
            post(subscriptions::save_settings),
        )
        .route("/subscriptions/test", post(subscriptions::test_send))
        .route(
            "/subscriptions/{id}/delete",
            post(subscriptions::delete_subscriber),
        )
        .route("/tokens", get(tokens::list).post(tokens::create))
        .route("/tokens/{id}/created", get(tokens::created_page))
        .route("/tokens/{id}/revoke", post(tokens::revoke))
        .route("/backup", get(backup::page))
        .route("/backup/export", post(backup::export))
        // restore 上传 zip 上限 500MB：路由层 DefaultBodyLimit（multipart 边界/字段头余量）
        .route(
            "/backup/restore",
            post(backup::restore).layer(axum::extract::DefaultBodyLimit::max(
                backup::RESTORE_MAX_BYTES as usize + 1024 * 1024,
            )),
        )
        // migrate 上传 zip 上限 500MB：同上
        .route(
            "/migrate",
            get(migrate::page)
                .post(migrate::run)
                .layer(axum::extract::DefaultBodyLimit::max(
                    migrate::MIGRATE_MAX_BYTES as usize + 1024 * 1024,
                )),
        )
        // 受信任反代（统一入口 SSO）：nginx auth_request 通过后会带
        // `X-Hancic-Proxy-Secret` 头，校验通过即把会话标记为管理员。
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            proxy_auth,
        ))
}

/// 注册后台模板集：`include_str!` 编译期嵌入，全部为仓库内嵌模板，
/// `add_raw_templates` 仅做语法校验，理论上不会失败。
pub fn build_tera() -> Tera {
    let mut tera = Tera::default();
    tera.add_raw_templates(vec![
        (
            "layout.html",
            include_str!("../../assets/admin_templates/layout.html"),
        ),
        (
            "login_standalone.html",
            include_str!("../../assets/admin_templates/login_standalone.html"),
        ),
        (
            "setup.html",
            include_str!("../../assets/admin_templates/setup.html"),
        ),
        (
            "dashboard.html",
            include_str!("../../assets/admin_templates/dashboard.html"),
        ),
        (
            "analytics.html",
            include_str!("../../assets/admin_templates/analytics.html"),
        ),
        (
            "posts_list.html",
            include_str!("../../assets/admin_templates/posts_list.html"),
        ),
        (
            "post_edit.html",
            include_str!("../../assets/admin_templates/post_edit.html"),
        ),
        (
            "moments.html",
            include_str!("../../assets/admin_templates/moments.html"),
        ),
        (
            "attachments.html",
            include_str!("../../assets/admin_templates/attachments.html"),
        ),
        (
            "taxonomy.html",
            include_str!("../../assets/admin_templates/taxonomy.html"),
        ),
        (
            "columns.html",
            include_str!("../../assets/admin_templates/columns.html"),
        ),
        (
            "column_posts.html",
            include_str!("../../assets/admin_templates/column_posts.html"),
        ),
        (
            "trails.html",
            include_str!("../../assets/admin_templates/trails.html"),
        ),
        (
            "settings.html",
            include_str!("../../assets/admin_templates/settings.html"),
        ),
        (
            "system.html",
            include_str!("../../assets/admin_templates/system.html"),
        ),
        (
            "themes.html",
            include_str!("../../assets/admin_templates/themes.html"),
        ),
        (
            "tokens.html",
            include_str!("../../assets/admin_templates/tokens.html"),
        ),
        (
            "tokens_created.html",
            include_str!("../../assets/admin_templates/tokens_created.html"),
        ),
        (
            "help.html",
            include_str!("../../assets/admin_templates/help.html"),
        ),
        (
            "backup.html",
            include_str!("../../assets/admin_templates/backup.html"),
        ),
        (
            "migrate.html",
            include_str!("../../assets/admin_templates/migrate.html"),
        ),
        (
            "comments.html",
            include_str!("../../assets/admin_templates/comments.html"),
        ),
        (
            "subscriptions.html",
            include_str!("../../assets/admin_templates/subscriptions.html"),
        ),
    ])
    .expect("内嵌后台模板注册失败");
    tera
}

/// 302 重定向（FOUND，与测试约定一致）。`base_path` 非空时给 Location 加子路径前缀
/// （部署在 subpath 时登录/后台跳转才能落在子路径下）。
pub(crate) fn redirect(base_path: &str, location: &str) -> Response {
    let loc = if base_path.is_empty() {
        location.to_string()
    } else {
        format!("{base_path}{location}")
    };
    (StatusCode::FOUND, [(header::LOCATION, loc)]).into_response()
}

/// 后台页基础上下文：site_name / site_logo / deploy_time / csrf / admin_nav
/// （layout.html 消费）。
pub(crate) async fn base_ctx(state: &AppState, session: &Session, path: &str) -> (Context, String) {
    let csrf = session::csrf_token(session).await.unwrap_or_default();
    let settings = settings_service::get_many(&state.db, &["site_name", "site_logo"])
        .await
        .unwrap_or_default();
    let site_name = settings
        .get("site_name")
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(&state.config.site_name);
    // 站点 Logo（上传路径如 /uploads/x.png）；未设置时布局用圆点占位
    let site_logo = settings
        .get("site_logo")
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("");
    // 最近部署时间：容器重建即部署（app-deploy 走 compose pull/up -d），故进程
    // 启动时刻就是最近一次部署时刻；按「系统设置 / 时区」换算后展示。
    // 格式「YYYY-MM-DD HH:MM:SS 部署」（含秒）；侧栏底部该值独占一行
    // （layout.html 的 .admin-deploy-label + .admin-deploy-time 两行结构），
    // 不再被窄列 ellipsis 截断。
    let tz = crate::services::timezone::site_timezone(&state.db).await;
    let deploy_time = state
        .started_at
        .with_timezone(&tz)
        .format("%Y-%m-%d %H:%M:%S 部署")
        .to_string();
    let app_version = resolve_app_version(std::env::var("APP_VERSION").ok());
    let mut ctx = Context::new();
    ctx.insert("site_name", site_name);
    ctx.insert("site_logo", site_logo);
    ctx.insert("deploy_time", &deploy_time);
    ctx.insert("app_version", &app_version);
    ctx.insert("base_path", &state.config.base_path);
    ctx.insert("csrf", &csrf);
    ctx.insert("admin_nav", &nav_value(&admin_nav(path)));
    (ctx, csrf)
}

/// 渲染后台模板并附 `Cache-Control: no-store`：后台内容动态且页面含 CSRF，
/// 禁止浏览器/中间层缓存。
pub(crate) fn render_admin(state: &AppState, template: &str, ctx: &Context) -> Response {
    let html = match state.tera_admin.render(template, ctx) {
        Ok(html) => html,
        Err(e) => {
            tracing::error!("渲染后台模板 {template} 失败: {e}");
            return (StatusCode::INTERNAL_SERVER_ERROR, Html("后台页面渲染失败")).into_response();
        }
    };
    ([(header::CACHE_CONTROL, "no-store")], Html(html)).into_response()
}

// ---------- 侧边栏导航 ----------

/// 导航项（url 为后台路由或前台链接）。
struct NavItem {
    url: &'static str,
    label: &'static str,
    /// 侧栏分组：content（内容管理）/ system（系统）
    group: &'static str,
    active: bool,
}

/// 侧边栏各模块；active 按当前请求路径匹配。
fn admin_nav(path: &str) -> Vec<NavItem> {
    // (url, label, group)：内容管理 / 系统
    let items: [(&str, &str, &str); 16] = [
        ("/admin", "仪表盘", "dashboard"),
        ("/admin/analytics", "访问分析", "dashboard"),
        ("/admin/posts", "文章", "content"),
        ("/admin/moments", "说说", "content"),
        ("/admin/comments", "评论", "content"),
        ("/admin/subscriptions", "订阅", "content"),
        ("/admin/attachments", "附件", "content"),
        ("/admin/taxonomy", "分类", "content"),
        ("/admin/columns", "专栏", "content"),
        ("/admin/trails", "轨迹", "content"),
        ("/admin/settings", "站点设置", "system"),
        ("/admin/themes", "主题管理", "system"),
        ("/admin/tokens", "API Token", "system"),
        ("/admin/backup", "备份恢复", "system"),
        ("/admin/system", "系统设置", "system"),
        ("/admin/help", "帮助文档", "system"),
    ];
    items
        .iter()
        .map(|(url, label, group)| NavItem {
            url,
            label,
            group,
            active: is_active(path, url),
        })
        .collect()
}

/// 路径匹配：仪表盘仅精确命中 `/admin`（含结尾斜杠），其余按前缀匹配，
/// 避免 `/admin/settings` 与 `/admin/setup` 等前导相似路径互相误伤。
fn is_active(path: &str, url: &str) -> bool {
    if url == "/admin" {
        return path == "/admin" || path == "/admin/";
    }
    path.starts_with(url)
}

fn nav_value(items: &[NavItem]) -> Value {
    json!(
        items
            .iter()
            .map(
                |i| json!({ "url": i.url, "label": i.label, "group": i.group, "active": i.active })
            )
            .collect::<Vec<_>>()
    )
}

// ---------- 表单 ----------

#[derive(Deserialize)]
struct LoginForm {
    password: String,
    #[serde(default)]
    csrf: Option<String>,
}

#[derive(Deserialize)]
struct SetupForm {
    password: String,
    #[serde(default)]
    csrf: Option<String>,
}

// ---------- 登录 / 登出 / 初始化 ----------

async fn login_page(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<HashMap<String, String>>,
    uri: OriginalUri,
) -> Response {
    let has_password = auth::has_password(&state.db).await.unwrap_or(false);
    let (mut ctx, _csrf) = base_ctx(&state, &session, uri.path()).await;
    let error_tip = match query.get("error").map(String::as_str) {
        Some("rate") => Some("尝试过于频繁，请 3 分钟后再试。"),
        Some("csrf") => Some("安全校验失败，请刷新页面后重试。"),
        Some(_) => Some("登录失败，请检查密码。"),
        None => None,
    };
    ctx.insert("has_password", &has_password);
    ctx.insert("error_tip", &error_tip.unwrap_or_default());
    // 独立登录页：不带后台外壳（侧栏/顶栏），全屏居中品牌卡片
    render_admin(&state, "login_standalone.html", &ctx)
}

async fn post_login(
    State(state): State<AppState>,
    session: Session,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Form(form): Form<LoginForm>,
) -> Response {
    let ip = addr.ip().to_string();

    // 1. 限流检查（密码校验前）
    if !state.login_limiter.check(&ip, false) {
        return redirect(&state.config.base_path, "/admin/login?error=rate");
    }
    // 2. CSRF 校验
    if session::verify_csrf(&session, form.csrf.as_deref())
        .await
        .is_err()
    {
        return redirect(&state.config.base_path, "/admin/login?error=csrf");
    }
    // 3. 校验密码并写入会话
    match session::login(&state.db, &session, &form.password).await {
        Ok(()) => {
            state.login_limiter.check(&ip, true); // 成功：清除失败记录
            redirect(&state.config.base_path, "/admin")
        }
        Err(_) => {
            state.login_limiter.record_failure(&ip);
            redirect(&state.config.base_path, "/admin/login?error=1")
        }
    }
}

async fn logout(State(state): State<AppState>, session: Session) -> Response {
    let _ = session::logout(&session).await;
    // 统一入口 SSO 模式（配置了受信任反代密钥）：会话清空后把浏览器送到本站的
    // /sso/logout —— nginx 在那里统一清掉 oauth2-proxy 的会话 cookie 并结束
    // Authelia 的 IdP 会话（全站一起失效）。未启用 SSO 时保持原行为（回登录页）。
    if !state.config.trusted_proxy_secret.is_empty() {
        return (StatusCode::FOUND, [(header::LOCATION, "/sso/logout".to_string())]).into_response();
    }
    redirect(&state.config.base_path, "/admin/login")
}

async fn setup_page(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<HashMap<String, String>>,
    uri: OriginalUri,
) -> Response {
    if auth::has_password(&state.db).await.unwrap_or(true) {
        return redirect(&state.config.base_path, "/admin/login");
    }
    let (mut ctx, _csrf) = base_ctx(&state, &session, uri.path()).await;
    let error_tip = match query.get("error").map(String::as_str) {
        Some("csrf") => Some("安全校验失败，请刷新页面后重试。"),
        _ => None,
    };
    ctx.insert("error_tip", &error_tip.unwrap_or_default());
    ctx.insert("password_min_len", &auth::PASSWORD_MIN_LEN);
    render_admin(&state, "setup.html", &ctx)
}

async fn post_setup(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<SetupForm>,
) -> Response {
    if auth::has_password(&state.db).await.unwrap_or(true) {
        return redirect(&state.config.base_path, "/admin/login");
    }
    if session::verify_csrf(&session, form.csrf.as_deref())
        .await
        .is_err()
    {
        return redirect(&state.config.base_path, "/admin/setup?error=csrf");
    }
    match auth::set_password(&state.db, &form.password).await {
        Ok(()) => {
            // 自动登录
            if session
                .insert(session::USER_ID_KEY, session::ADMIN_ID)
                .await
                .is_err()
            {
                return redirect(&state.config.base_path, "/admin/setup?error=1");
            }
            redirect(&state.config.base_path, "/admin")
        }
        Err(_) => redirect(&state.config.base_path, "/admin/setup?error=1"),
    }
}

// ---------- 仪表盘 ----------

async fn admin_index(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<HashMap<String, String>>,
    uri: OriginalUri,
) -> Response {
    if session::require_admin(&session).await.is_err() {
        return redirect(&state.config.base_path, "/admin/login");
    }
    // 统计区间解析失败（非法日期等）回落到默认近 30 天，不阻塞仪表盘；
    // 统计时间语义按站点时区（settings.timezone）
    let tz = crate::services::timezone::site_timezone(&state.db).await;
    let (from, to) = stats::parse_range(&query, &tz).unwrap_or((None, None));
    let (mut ctx, _csrf) = base_ctx(&state, &session, uri.path()).await;
    if let Err(e) = fill_dashboard(&state, &mut ctx, &from, &to, &query, &tz).await {
        tracing::error!("仪表盘数据查询失败: {e:?}");
    }
    render_admin(&state, "dashboard.html", &ctx)
}

/// 仪表盘 Top 文章榜固定条数（区间内阅读降序；个人博客规模单次查询足够）。
const DASHBOARD_TOP_POSTS: i64 = 10;
/// 地区明细每页行数。
const REGION_PAGE_SIZE: usize = 10;

/// 仪表盘上下文：统计（卡片 + 区间趋势 + 文章排行 Top10 + 全球地区地图 + 跳转来源饼图）。
/// `from`/`to` 为有效区间（缺省近 30 天；双 None = 显式「全部」不设限），
/// `query` 提供地区明细分页（region_page）；趋势/范围按站点时区 `tz` 自然日。
/// 排行指标切换链接：保留日期范围参数，避免切换排行时重置趋势范围。
fn ranking_href(query: &HashMap<String, String>, metric: &str) -> String {
    let mut params = vec![format!("metric={metric}")];
    for key in ["from", "to", "days", "range", "bots"] {
        if let Some(value) = query.get(key).filter(|v| !v.is_empty()) {
            params.push(format!("{key}={value}"));
        }
    }
    format!("?{}", params.join("&"))
}

/// 口径切换链接：保留日期范围等参数，只换 `bots`。
fn traffic_href(query: &HashMap<String, String>, humans: bool) -> String {
    let mut params: Vec<String> = Vec::new();
    for key in ["from", "to", "days", "range"] {
        if let Some(value) = query.get(key).filter(|v| !v.is_empty()) {
            params.push(format!("{key}={value}"));
        }
    }
    params.push(format!("bots={}", if humans { 0 } else { 1 }));
    format!("?{}", params.join("&"))
}

async fn fill_dashboard(
    state: &AppState,
    ctx: &mut Context,
    from: &Option<String>,
    to: &Option<String>,
    query: &HashMap<String, String>,
    tz: &chrono_tz::Tz,
) -> Result<(), AppError> {
    // 「全部」（?range=all，parse_range 返回双 None）：表单留空 + 快捷钮高亮「全部」；
    // 其余用有效区间回填表单与趋势横轴
    let all = from.is_none() && to.is_none();
    let (from_str, to_str) = if all {
        (String::new(), String::new())
    } else {
        stats::effective_range(from, to, tz)
    };
    ctx.insert("from", &from_str);
    ctx.insert("to", &to_str);
    ctx.insert("all", &all);
    // 快捷按钮高亮：from/to 恰为 30/60/90 天窗口（含今天）时对应高亮；全部/自定义不高亮
    let today = Utc::now().with_timezone(tz).date_naive();
    let active_days = [30u32, 60, 90]
        .iter()
        .find_map(|d| {
            today
                .checked_sub_days(Days::new(u64::from(d - 1)))
                .map(|start| (start.format("%Y-%m-%d").to_string(), *d))
                .filter(|(s, _)| *s == from_str && today.format("%Y-%m-%d").to_string() == to_str)
                .map(|(_, d)| d)
        })
        .unwrap_or(0);
    ctx.insert("active_days", &active_days);

    // 流量口径：`bots=1` → 含爬虫（默认只算真人阅读）
    // 仪表盘的访问量卡片是「运营决策的起点」，必须是真的读者数——
    // 爬虫撑大的数字会让所有判断都建立在假数上。
    let mode = stats_service::TrafficMode::from_query(query.get("bots").map(String::as_str));
    ctx.insert("include_bots", &mode.include_bots());
    ctx.insert("bots_href", &traffic_href(query, false));
    ctx.insert("humans_href", &traffic_href(query, true));

    // 评论统计来自本地索引（comment_index，由后台同步任务维护）：
    // 不再受 remark42 /last 1000 条上限影响，仪表盘请求也不外呼 remark42。
    // 只统计已发布（pending = 0）评论，与文章列表评论数同口径。
    let total_comments = crate::services::comment_index::total_approved(&state.db).await;

    // 统计卡使用累计口径；日期范围只控制阅读/点赞/评论趋势。
    let summary_all = stats_service::summary(&state.db, None, None, tz, mode).await?;
    let summary =
        stats_service::summary(&state.db, from.as_deref(), to.as_deref(), tz, mode).await?;
    let (labels, views) = if all {
        (
            summary
                .trend
                .iter()
                .map(|d| d.date.clone())
                .collect::<Vec<_>>(),
            summary.trend.iter().map(|d| d.count).collect::<Vec<_>>(),
        )
    } else {
        let days = stats::date_range(&from_str, &to_str);
        let counts: HashMap<&str, i64> = summary
            .trend
            .iter()
            .map(|d| (d.date.as_str(), d.count))
            .collect();
        let views = days
            .iter()
            .map(|d| counts.get(d.as_str()).copied().unwrap_or(0))
            .collect();
        (days, views)
    };
    // 点赞趋势：与阅读趋势同横轴（UTC 日期），区间内无点赞补 0
    let like_daily =
        crate::services::likes::daily_like_count(&state.db, from.as_deref(), to.as_deref(), tz)
            .await?;
    let like_counts: HashMap<&str, i64> = like_daily
        .iter()
        .map(|(date, count)| (date.as_str(), *count))
        .collect();
    let likes: Vec<i64> = labels
        .iter()
        .map(|d| like_counts.get(d.as_str()).copied().unwrap_or(0))
        .collect();
    // 评论趋势：查询本地索引里区间内已发布评论，按站点时区归入自然日；与阅读/点赞同横轴。
    let comment_by_day: HashMap<String, i64> =
        crate::services::comment_index::daily_approved(&state.db, from.as_deref(), to.as_deref(), tz)
            .await
            .into_iter()
            .collect();
    let comment_series: Vec<i64> = labels
        .iter()
        .map(|d| comment_by_day.get(d).copied().unwrap_or(0))
        .collect();

    let metric = query.get("metric").map(String::as_str).unwrap_or("views");
    let ranking_metric = if metric == "comments" {
        "comments"
    } else {
        stats_service::RankingMetric::from_query(Some(metric)).as_str()
    };
    let top = if ranking_metric == "comments" {
        crate::services::comment_index::top_posts(&state.db, DASHBOARD_TOP_POSTS).await
    } else {
        stats_service::top_posts_by_metric(
            &state.db,
            stats_service::RankingMetric::from_query(Some(ranking_metric)),
            DASHBOARD_TOP_POSTS,
        )
        .await?
    };
    ctx.insert("ranking_metric", ranking_metric);
    ctx.insert(
        "ranking_value_label",
        match ranking_metric {
            "likes" => "点赞量",
            "comments" => "评论量",
            _ => "阅读量",
        },
    );
    ctx.insert("ranking_views_href", &ranking_href(query, "views"));
    ctx.insert("ranking_likes_href", &ranking_href(query, "likes"));
    ctx.insert("ranking_comments_href", &ranking_href(query, "comments"));
    let top_ids: Vec<i64> = top.iter().map(|(p, _)| p.id).collect();
    let comment_counts = crate::services::comment_index::counts_for_posts(&state.db, &top_ids).await;
    ctx.insert(
        "posts",
        &top.iter()
            .map(|(p, value)| {
                json!({
                    "id": p.id,
                    "title": p.title,
                    "views": p.views,
                    "like_count": p.like_count,
                    "comment_count": comment_counts.get(&p.id).copied().unwrap_or(0),
                    "ranking_value": value,
                    // 排行榜标题点击跳到博客阅读页（而不是后台编辑页）
                    "url": format!("{}{}", state.config.base_path, posts_service::public_post_path(p)),
                })
            })
            .collect::<Vec<_>>(),
    );

    // 地区：累计阅读量按国家汇总，省份明细保留给地图悬停/展开。
    let regions = stats_service::by_region(&state.db, None, None, tz, mode).await?;
    let region_rows = stats::region_view(&regions);
    let detail_rows = region_rows.clone();
    let region_total_pages = detail_rows.len().div_ceil(REGION_PAGE_SIZE).max(1);
    let region_page = query
        .get("region_page")
        .and_then(|p| p.parse::<usize>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(1)
        .min(region_total_pages);
    let region_slice = detail_rows
        .iter()
        .skip((region_page - 1) * REGION_PAGE_SIZE)
        .take(REGION_PAGE_SIZE)
        .cloned()
        .collect::<Vec<_>>();
    ctx.insert("regions", &region_slice);
    ctx.insert("region_page", &region_page);
    ctx.insert("region_total_pages", &region_total_pages);
    ctx.insert("region_total", &detail_rows.len());
    ctx.insert("region_page_size", &REGION_PAGE_SIZE);
    // 全量地区行是否非空：控制地图区域渲染
    ctx.insert("region_rows_any", &(!regions.is_empty()));
    // 地图数据保留省份维度；JS 侧按国家聚合 + 名称归一化匹配世界地图。
    let region_provinces = stats::region_province_view(&regions);
    ctx.insert_value(
        "region_data",
        tera::Value::safe_string(
            &serde_json::to_string(&region_provinces).unwrap_or_else(|_| "[]".into()),
        ),
    );

    // 跳转来源：累计阅读按 referer 平台分类分组，阅读降序（模板空态判断 + 饼图 JSON）
    let sources = stats_service::by_source(&state.db, None, None, tz, mode).await?;
    let source_rows = stats::source_view(&sources);
    ctx.insert("sources", &source_rows);
    ctx.insert_value(
        "chart_sources",
        tera::Value::safe_string(
            &serde_json::to_string(&source_rows).unwrap_or_else(|_| "[]".into()),
        ),
    );

    let total_likes = crate::services::likes::total_like_count(&state.db)
        .await
        .unwrap_or(0);
    // 爬虫访问量（独立统计，不受口径开关影响）——让人看见「真实阅读 vs 原始 PV」的差额
    // 分桶统计与口径开关无关：机器人 = 各类机器人桶之和（不含自家互访与未知 UA）
    let buckets = stats_service::by_bucket(&state.db, None, None, tz)
        .await
        .unwrap_or_default();
    let bot_views: i64 = buckets
        .iter()
        .filter(|b| !b.is_human && b.key != "self")
        .map(|b| b.count)
        .sum();
    let traffic_total: i64 = buckets.iter().map(|b| b.count).sum();
    let human_views = summary_all.total_views;
    let bot_ratio = if traffic_total > 0 {
        (bot_views as f64 / traffic_total as f64 * 1000.0).round() / 10.0
    } else {
        0.0
    };
    ctx.insert(
        "stats",
        &json!({
            "total_posts": summary_all.total_posts,
            "total_moments": summary_all.total_moments,
            "total_attachments": summary_all.total_attachments,
            "total_views": human_views,
            "bot_views": bot_views,
            "bot_ratio": bot_ratio,
            "total_likes": total_likes,
            "total_comments": total_comments,
        }),
    );
    // 内嵌 JSON 供 admin.js 画图：safe_string 标记避免 tera 自动转义破坏脚本。
    // 注意必须走 insert_value——insert 会重新序列化并丢失 safe 标记。
    // 三数据集：views（阅读）+ likes（点赞）+ comments（评论），labels 为站点时区自然日。
    let chart_json = json!({
        "labels": labels,
        "views": views,
        "likes": likes,
        "comments": comment_series,
    })
    .to_string();
    ctx.insert_value("chart_data", tera::Value::safe_string(&chart_json));
    Ok(())
}

/// GET /admin/help：帮助页（REST API 使用说明 + MCP 集成）。
async fn help_page(State(state): State<AppState>, session: Session, uri: OriginalUri) -> Response {
    if session::require_admin(&session).await.is_err() {
        return redirect(&state.config.base_path, "/admin/login");
    }
    let (mut ctx, _csrf) = base_ctx(&state, &session, uri.path()).await;
    ctx.insert("api_base", &state.config.base_path);
    render_admin(&state, "help.html", &ctx)
}

/// 后台时间展示：UTC → Asia/Shanghai（UTC+8）格式化 `YYYY-MM-DD HH:MM`。
pub(crate) fn format_local(dt: DateTime<Utc>) -> String {
    let tz = FixedOffset::east_opt(TZ_OFFSET_SECS).expect("UTC+8 偏移量合法");
    dt.with_timezone(&tz).format("%Y-%m-%d %H:%M").to_string()
}

/// 后台侧栏显示的版本号：优先取运行时环境变量 `APP_VERSION`
/// （CI 用 Docker `--build-arg APP_VERSION=$GITHUB_REF_NAME` 注入，值形如 `v1.1.6`），
/// 归一化成不带 `v` 前缀的 `1.1.6`（模板统一补 `v`）；未注入（本地 cargo run）
/// 或显式为 `dev` 时回退编译期 `CARGO_PKG_VERSION`。
/// 这样徽章显示的是真实 release tag，而不是 Cargo 包版本 0.1.0。
fn resolve_app_version(raw: Option<String>) -> String {
    raw.map(|v| v.trim().trim_start_matches(['v', 'V']).to_string())
        .filter(|v| !v.is_empty() && v != "dev")
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_version_prefers_injected_release_tag() {
        // CI 注入 v 前缀 tag → 去掉 v，模板再补 v
        assert_eq!(resolve_app_version(Some("v1.1.6".into())), "1.1.6");
        assert_eq!(resolve_app_version(Some("2.0.1".into())), "2.0.1");
        assert_eq!(resolve_app_version(Some(" v1.1.6 ".into())), "1.1.6");
        // 未注入 / dev / 空串 → 回退 Cargo 包版本
        assert_eq!(resolve_app_version(None), env!("CARGO_PKG_VERSION"));
        assert_eq!(
            resolve_app_version(Some("dev".into())),
            env!("CARGO_PKG_VERSION")
        );
        assert_eq!(
            resolve_app_version(Some("  ".into())),
            env!("CARGO_PKG_VERSION")
        );
    }

    #[test]
    fn nav_active_matches_by_path() {
        let nav = |path: &str| {
            admin_nav(path)
                .into_iter()
                .filter(|i| i.active)
                .map(|i| i.label)
                .collect::<Vec<_>>()
        };
        // 仪表盘仅精确命中 /admin（含结尾斜杠）
        assert_eq!(nav("/admin"), vec!["仪表盘"]);
        assert_eq!(nav("/admin/"), vec!["仪表盘"]);
        assert_eq!(nav("/admin/login"), Vec::<&str>::new());
        // 其余按前缀匹配
        assert_eq!(nav("/admin/settings"), vec!["站点设置"]);
        assert_eq!(nav("/admin/stats"), Vec::<&str>::new()); // 统计已合并进仪表盘，无独立菜单
        // 前导相似路径不误伤
        assert_eq!(nav("/admin/setup"), Vec::<&str>::new());
        // 评论页（侧栏入口，含评论开关与审核）
        assert_eq!(nav("/admin/comments"), vec!["评论"]);
        assert_eq!(nav("/admin/comments/approve"), vec!["评论"]);
        // 侧栏内容分组短标签（统一 2 字，不出现「管理」）
        assert_eq!(nav("/admin/posts"), vec!["文章"]);
        assert_eq!(nav("/admin/moments"), vec!["说说"]);
        assert_eq!(nav("/admin/subscriptions"), vec!["订阅"]);
        assert_eq!(nav("/admin/subscriptions/settings"), vec!["订阅"]);
        assert_eq!(nav("/admin/attachments"), vec!["附件"]);
        assert_eq!(nav("/admin/taxonomy"), vec!["分类"]);
        assert_eq!(nav("/admin/columns"), vec!["专栏"]);
        assert_eq!(nav("/admin/trails"), vec!["轨迹"]);
        // 根路径无菜单项
        assert_eq!(nav("/"), Vec::<&str>::new());
        assert_eq!(nav("/post/x"), Vec::<&str>::new());
    }

    #[test]
    fn layout_renders_active_nav() {
        let tera = build_tera();
        let mut ctx = Context::new();
        ctx.insert("site_name", "寒蝉 Hancic");
        ctx.insert("site_logo", "");
        ctx.insert("deploy_time", "2026-09-25 部署");
        ctx.insert("app_version", "0.1.0");
        ctx.insert("base_path", "");
        ctx.insert("csrf", "token");
        ctx.insert("admin_nav", &nav_value(&admin_nav("/admin")));
        let html = tera.render("layout.html", &ctx).unwrap();
        assert!(
            html.contains(r#"class="admin-nav-item active"#),
            "仪表盘应高亮: {html}"
        );
    }
}
