//! 后台「访问分析」页：真实访客 / 流量分桶 / 设备构成 / 来源明细 /
//! 搜索关键词 / 时段热力 / 站内互链 / 单篇下钻 / 实时访问流。
//!
//! 路由：
//!   GET  /admin/analytics            访问分析页（需登录）
//!   GET  /admin/analytics?scan=1     额外扫描「伪装机器人车队」
//!   POST /admin/analytics/fleet/mark   把某个 UA 标记为爬虫
//!   POST /admin/analytics/fleet/unmark 取消标记
//!
//! 与仪表盘（`/admin`）的分工：仪表盘是**摘要**（总量、趋势、排行、地区、
//! 来源分类），本页是**维度下钻**（访客构成、流量分桶、设备、来源明细等）。
//!
//! 时间语义与仪表盘一致：`from`/`to` 为站点时区自然日，缺省近 30 天；
//! `range=all` 表示不设限。
//!
//! **流量口径**：博客的访问量被机器人撑大（SEO 工具、AI 爬虫、扫描器、
//! 伪装成 iPhone Safari 的爬虫车队……），不剔除就没法判断「真人读了多少」。
//! 本页默认只统计**真人阅读**（`bucket` 分桶，见 `services::ua::Bucket`），
//! `bots=1` 切到「含爬虫」口径看原始 PV；两种口径随时可切，切换只改链接。
//! 爬虫量单独展示为一张卡，AI 引荐与 AI 抓取也各自单列。
//!
//! 鉴权约定同其他后台模块：未登录 302 跳登录。

use crate::error::AppError;
use crate::services::analytics;
use crate::services::fleet;
use crate::services::posts;
use crate::services::stats::{self, TrafficMode};
// 区间解析与回填用后台的辅助函数（`admin::stats`），与仪表盘同一套语义
use crate::AppState;
use crate::admin::stats as admin_stats;
use axum::extract::{Form, OriginalUri, Query, State};
use axum::response::Response;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use tower_sessions::Session;

/// 来源域名明细显示条数。
const TOP_DOMAINS: i64 = 20;
/// 来源路径明细显示条数。
const TOP_PATHS: i64 = 20;
/// 搜索关键词显示条数。
const TOP_KEYWORDS: i64 = 20;
/// 单篇下钻覆盖的文章数。
const DRILLDOWN_POSTS: i64 = 10;
/// 站内互链显示条数。
const TOP_INTERNAL_LINKS: i64 = 20;
/// 实时访问流条数。
const RECENT_VIEWS: i64 = 30;

/// GET /admin/analytics：访问分析页。
pub async fn page(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<HashMap<String, String>>,
    uri: OriginalUri,
) -> Response {
    if crate::session::require_admin(&session).await.is_err() {
        return super::redirect(&state.config.base_path, "/admin/login");
    }
    let tz = crate::services::timezone::site_timezone(&state.db).await;
    let (from, to) = admin_stats::parse_range(&query, &tz).unwrap_or((None, None));
    let (mut ctx, _csrf) = super::base_ctx(&state, &session, uri.path()).await;

    // 区间语义与仪表盘一致：双 None = 「全部」不设限
    let all = from.is_none() && to.is_none();
    let (from_str, to_str) = if all {
        (String::new(), String::new())
    } else {
        admin_stats::effective_range(&from, &to, &tz)
    };
    ctx.insert("from", &from_str);
    ctx.insert("to", &to_str);
    ctx.insert("all", &all);

    // 流量口径：`bots=1` → 含爬虫（默认只算真人）
    let mode = TrafficMode::from_query(query.get("bots").map(String::as_str));
    ctx.insert("include_bots", &mode.include_bots());
    ctx.insert("bots_href", &traffic_href(&query, false));
    ctx.insert("humans_href", &traffic_href(&query, true));

    if let Err(e) = fill(&state, &mut ctx, from.as_deref(), to.as_deref(), &tz, mode).await {
        tracing::error!("访问分析数据查询失败: {e:?}");
    }

    // 伪装机器人车队扫描：`?scan=1` 才跑（要 GROUP BY 全表，不该每次打开都跑）
    if query.get("scan").is_some_and(|v| v == "1") {
        match fleet::detect(&state.db).await {
            Ok(candidates) => {
                ctx.insert("fleet_candidates", &candidates);
                ctx.insert("fleet_scanned", &true);
            }
            Err(e) => tracing::error!("伪装车队扫描失败: {e:?}"),
        }
    }

    super::render_admin(&state, "analytics.html", &ctx)
}

/// 口径切换链接：保留日期范围等参数，只换 `bots`。
fn traffic_href(query: &HashMap<String, String>, humans: bool) -> String {
    let mut params: Vec<String> = Vec::new();
    for key in ["from", "to", "days", "range", "scan"] {
        if let Some(v) = query.get(key).filter(|v| !v.is_empty()) {
            params.push(format!("{key}={v}"));
        }
    }
    params.push(format!("bots={}", if humans { 0 } else { 1 }));
    format!("?{}", params.join("&"))
}

/// POST /admin/analytics/fleet/mark：把某个 UA 标记为爬虫。
pub async fn mark_fleet(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    if crate::session::require_admin(&session).await.is_err() {
        return super::redirect(&state.config.base_path, "/admin/login");
    }
    if let Err(e) =
        crate::session::verify_csrf(&session, form.get("csrf").map(String::as_str)).await
    {
        tracing::warn!("标记伪装车队 CSRF 校验失败: {e:?}");
        return super::redirect(&state.config.base_path, "/admin/analytics");
    }
    let Some(ua) = form.get("ua").map(|s| s.trim()).filter(|s| !s.is_empty()) else {
        return super::redirect(&state.config.base_path, "/admin/analytics");
    };
    let reason = form
        .get("reason")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("人工确认")
        .to_string();
    if let Err(e) = fleet::mark_as_bot(&state.db, ua, &reason).await {
        tracing::error!("标记伪装车队失败: {e:?}");
    }
    super::redirect(&state.config.base_path, "/admin/analytics")
}

/// POST /admin/analytics/fleet/unmark：取消某个 UA 的爬虫标记。
pub async fn unmark_fleet(
    State(state): State<AppState>,
    session: Session,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    if crate::session::require_admin(&session).await.is_err() {
        return super::redirect(&state.config.base_path, "/admin/login");
    }
    if let Err(e) =
        crate::session::verify_csrf(&session, form.get("csrf").map(String::as_str)).await
    {
        tracing::warn!("取消标记伪装车队 CSRF 校验失败: {e:?}");
        return super::redirect(&state.config.base_path, "/admin/analytics");
    }
    let Some(ua) = form.get("ua").map(|s| s.trim()).filter(|s| !s.is_empty()) else {
        return super::redirect(&state.config.base_path, "/admin/analytics");
    };
    if let Err(e) = fleet::unmark(&state.db, ua).await {
        tracing::error!("取消标记伪装车队失败: {e:?}");
    }
    super::redirect(&state.config.base_path, "/admin/analytics")
}

/// 填充访问分析页上下文。
///
/// **先写默认空值再覆盖**：这样任一查询失败都不会让模板因缺变量而渲染
/// 500——页面降级为「该维度暂无数据」，其余维度照常展示（分析页的数据
/// 来自多张表，一处失败不该拖垮整页）。
async fn fill(
    state: &AppState,
    ctx: &mut tera::Context,
    from: Option<&str>,
    to: Option<&str>,
    tz: &chrono_tz::Tz,
    mode: TrafficMode,
) -> Result<(), AppError> {
    // 默认值（后续查询成功则覆盖）
    ctx.insert(
        "summary",
        &json!({
            "total_views": 0,
            "unique_visitors": 0,
            "new_visitors": 0,
            "returning_visitors": 0,
            "bot_views": 0,
            "views_per_visitor": 0.0,
            "ai_referral_views": 0,
            "ai_crawler_views": 0,
        }),
    );
    ctx.insert("devices", &Vec::<serde_json::Value>::new());
    ctx.insert("browsers", &Vec::<serde_json::Value>::new());
    ctx.insert("os_list", &Vec::<serde_json::Value>::new());
    ctx.insert("buckets", &Vec::<serde_json::Value>::new());
    ctx.insert("domains", &Vec::<serde_json::Value>::new());
    ctx.insert("referer_pages", &Vec::<serde_json::Value>::new());
    ctx.insert("keywords", &Vec::<serde_json::Value>::new());
    ctx.insert("internal_links", &Vec::<serde_json::Value>::new());
    ctx.insert("post_sources", &Vec::<serde_json::Value>::new());
    ctx.insert("recent", &Vec::<serde_json::Value>::new());
    ctx.insert("bot_ratio", &0.0);
    ctx.insert("has_internal_links", &false);
    ctx.insert("fleet_candidates", &Vec::<serde_json::Value>::new());
    ctx.insert("fleet_scanned", &false);
    ctx.insert("fleet_rules", &Vec::<serde_json::Value>::new());
    ctx.insert_value(
        "chart_data",
        tera::Value::safe_string(
            &json!({
                "labels": [], "views": [], "visitors": [],
                "devices": [], "browsers": [], "os": [], "heatmap": [],
            })
            .to_string(),
        ),
    );

    let summary = analytics::visitor_summary(&state.db, from, to, tz, mode).await?;
    // AI 统计（失败只降级为 0，不拖垮整页）
    let ai = analytics::ai_stats(&state.db, from, to, tz)
        .await
        .unwrap_or(analytics::AiStats {
            referral_views: 0,
            crawler_views: 0,
        });
    let daily = analytics::daily_visitors(&state.db, from, to, tz, mode).await?;
    let devices = analytics::by_device(&state.db, from, to, tz, mode).await?;
    let browsers = analytics::by_browser(&state.db, from, to, tz, mode).await?;
    let os = analytics::by_os(&state.db, from, to, tz, mode).await?;
    // 流量分桶：始终按「全部流量」统计，让读者看清机器人占了多少
    let buckets = stats::by_bucket(&state.db, from, to, tz).await?;
    let domains = analytics::by_referer_domain(&state.db, from, to, tz, TOP_DOMAINS, mode).await?;
    let referer_pages =
        analytics::by_referer_page(&state.db, from, to, tz, TOP_PATHS, mode).await?;
    let keywords = analytics::search_keywords(&state.db, from, to, tz, TOP_KEYWORDS, mode).await?;
    let heatmap = analytics::hourly_heatmap(&state.db, from, to, tz, mode).await?;
    let post_sources =
        analytics::post_source_breakdown(&state.db, from, to, tz, DRILLDOWN_POSTS, 10, mode)
            .await?;
    let recent = analytics::recent_views(&state.db, tz, RECENT_VIEWS, mode).await?;

    // 站内互链需要本站域名：从 config.site_url 取 host（无配置则跳过该板块）
    let site_domain = site_domain_of(&state.config.site_url);
    let internal_links = analytics::internal_links(
        &state.db,
        from,
        to,
        tz,
        &site_domain,
        TOP_INTERNAL_LINKS,
        mode,
    )
    .await?;

    // 统计卡
    ctx.insert(
        "summary",
        &json!({
            "total_views": summary.total_views,
            "unique_visitors": summary.unique_visitors,
            "new_visitors": summary.new_visitors,
            "returning_visitors": summary.returning_visitors,
            "bot_views": summary.bot_views,
            "views_per_visitor": (summary.views_per_visitor * 10.0).round() / 10.0,
            "ai_referral_views": ai.referral_views,
            "ai_crawler_views": ai.crawler_views,
        }),
    );

    // 设备构成标签（key → 中文名）
    let devices = devices
        .iter()
        .map(|d| json!({ "key": d.key, "label": device_label(&d.key), "count": d.count }))
        .collect::<Vec<_>>();
    ctx.insert("devices", &devices);

    ctx.insert("browsers", &browsers);
    ctx.insert("os_list", &os);
    // 流量分桶：附「占总访问的比例」与「是否计入真人阅读」
    let bucket_total: i64 = buckets.iter().map(|b| b.count).sum();
    let buckets_json: Vec<serde_json::Value> = buckets
        .iter()
        .map(|b| {
            json!({
                "key": b.key,
                "label": b.label,
                "count": b.count,
                "is_human": b.is_human,
                "ratio": if bucket_total > 0 {
                    (b.count as f64 / bucket_total as f64 * 1000.0).round() / 10.0
                } else { 0.0 },
            })
        })
        .collect();
    ctx.insert("buckets", &buckets_json);
    ctx.insert("domains", &domains);
    // 来源页面：路径需要拼回「域名 + 路径」才能点击跳转；按域名/路径分组。
    let referer_pages_json: Vec<serde_json::Value> = referer_pages
        .iter()
        .map(|p| {
            let domain = p.domain.trim();
            let path = p.path.trim();
            let url = if !domain.is_empty() && path.starts_with('/') && !path.starts_with("//") {
                format!("https://{domain}{path}")
            } else {
                String::new()
            };
            let label = if path.is_empty() {
                "—".to_string()
            } else if domain.is_empty() {
                path.to_string()
            } else {
                format!("{domain}{path}")
            };
            json!({ "domain": domain, "path": path, "label": label, "count": p.count, "url": url })
        })
        .collect();
    ctx.insert("referer_pages", &referer_pages_json);
    ctx.insert("keywords", &keywords);

    // 站内互链 / 单篇下钻 / 实时访问流里的文章标题改为跳「博客阅读页」：
    // 统一按 post_id 查 posts 表拿 uuid/slug，拼 base_path + public_post_path。
    let mut post_ids: HashSet<i64> = HashSet::new();
    for l in &internal_links {
        post_ids.insert(l.to_post_id);
    }
    for p in &post_sources {
        post_ids.insert(p.post_id);
    }
    for r in &recent {
        post_ids.insert(r.post_id);
    }
    let mut public_urls: HashMap<i64, String> = HashMap::new();
    for id in post_ids {
        if let Ok(Some(post)) = posts::get_post(&state.db, id).await {
            public_urls.insert(
                id,
                format!(
                    "{}{}",
                    state.config.base_path,
                    posts::public_post_path(&post)
                ),
            );
        }
    }
    let url_for = |id: i64| public_urls.get(&id).cloned().unwrap_or_default();

    let internal_links_json: Vec<serde_json::Value> = internal_links
        .iter()
        .map(|l| {
            let mut v = serde_json::to_value(l).unwrap_or_else(|_| json!({}));
            if let Some(obj) = v.as_object_mut() {
                obj.insert(
                    "from_url".into(),
                    json!(internal_source_url(&state.config.base_path, &l.from_path)),
                );
                obj.insert("to_url".into(), json!(url_for(l.to_post_id)));
            }
            v
        })
        .collect();
    ctx.insert("internal_links", &internal_links_json);

    let post_sources_json: Vec<serde_json::Value> = post_sources
        .iter()
        .map(|p| {
            let mut v = serde_json::to_value(p).unwrap_or_else(|_| json!({}));
            if let Some(obj) = v.as_object_mut() {
                obj.insert("url".into(), json!(url_for(p.post_id)));
            }
            v
        })
        .collect();
    ctx.insert("post_sources", &post_sources_json);

    let recent_json: Vec<serde_json::Value> = recent
        .iter()
        .map(|r| {
            let mut v = serde_json::to_value(r).unwrap_or_else(|_| json!({}));
            if let Some(obj) = v.as_object_mut() {
                obj.insert("url".into(), json!(url_for(r.post_id)));
            }
            v
        })
        .collect();
    ctx.insert("recent", &recent_json);

    // 已登记的机器人 UA 规则（后台可取消标记）
    if let Ok(rules) = fleet::list_rules(&state.db).await {
        ctx.insert("fleet_rules", &rules);
    }

    // 图表数据（内嵌 JSON 供 admin.js 画图，走 safe_string 避免 tera 转义）
    let chart_json = json!({
        "labels": daily.iter().map(|d| d.date.clone()).collect::<Vec<_>>(),
        "views": daily.iter().map(|d| d.views).collect::<Vec<_>>(),
        "visitors": daily.iter().map(|d| d.visitors).collect::<Vec<_>>(),
        "devices": devices,
        "browsers": browsers,
        "os": os,
        "heatmap": heatmap,
    })
    .to_string();
    ctx.insert_value("chart_data", tera::Value::safe_string(&chart_json));

    // 爬虫占比：分母为「真人 + 各类机器人」（不含自家互访），与口径开关无关——
    // 切换「仅真人 / 含爬虫」时这个比例不该跟着变，它反映的是「流量里有多少是机器」。
    let bot_sum: i64 = buckets
        .iter()
        .filter(|b| !b.is_human && b.key != "self")
        .map(|b| b.count)
        .sum();
    let traffic_total: i64 = buckets.iter().map(|b| b.count).sum();
    let bot_ratio = if traffic_total > 0 {
        (bot_sum as f64 / traffic_total as f64 * 1000.0).round() / 10.0
    } else {
        0.0
    };
    ctx.insert("bot_ratio", &bot_ratio);
    // 有无站内互链数据（无 site_url 配置时整块隐藏）
    ctx.insert("has_internal_links", &!internal_links.is_empty());
    Ok(())
}

/// 从 `site_url`（如 `https://hancic.site/`）取域名，供站内互链判定。
fn site_domain_of(site_url: &str) -> String {
    let trimmed = site_url.trim().trim_end_matches('/');
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    // 去掉路径与端口
    let host = without_scheme.split('/').next().unwrap_or(without_scheme);
    host.split(':').next().unwrap_or(host).to_ascii_lowercase()
}

/// 站内互链的来源页面（referer 的 path）转成本站可点击路径。
/// 只接受站内绝对路径（以 `/` 开头且非协议相对 URL），并按需补 base_path。
fn internal_source_url(base_path: &str, from_path: &str) -> String {
    let path = from_path.trim();
    if !path.starts_with('/') || path.starts_with("//") {
        return String::new();
    }
    let base = base_path.trim_end_matches('/');
    if base.is_empty() || path == base || path.starts_with(&format!("{base}/")) {
        path.to_string()
    } else {
        format!("{base}{path}")
    }
}

/// 设备类型 key → 中文名。
fn device_label(key: &str) -> &'static str {
    match key {
        "desktop" => "桌面端",
        "mobile" => "移动端",
        "tablet" => "平板",
        "bot" => "爬虫",
        _ => "其他",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_domain_extracted_from_url() {
        assert_eq!(site_domain_of("https://hancic.site/"), "hancic.site");
        assert_eq!(
            site_domain_of("http://blog.example.com/path"),
            "blog.example.com"
        );
        assert_eq!(site_domain_of("https://hancic.site:8080/x"), "hancic.site");
        assert_eq!(site_domain_of(""), "");
    }

    #[test]
    fn device_labels_cover_all_keys() {
        assert_eq!(device_label("desktop"), "桌面端");
        assert_eq!(device_label("mobile"), "移动端");
        assert_eq!(device_label("tablet"), "平板");
        assert_eq!(device_label("bot"), "爬虫");
        assert_eq!(device_label("whatever"), "其他");
    }
}
