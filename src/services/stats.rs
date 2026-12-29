//! 阅读统计服务：page_views 写入（含 ip2region 地区）、汇总、排行与清理。

use crate::db::Db;
use crate::error::AppResult;
use crate::ipregion::{Region, Searcher};
use crate::models::{Post, PostStatus, PostType};
use chrono::{DateTime, NaiveDateTime, Utc};
use chrono_tz::Tz;
use serde::Serialize;
use sqlx::{FromRow, Row};
use std::net::IpAddr;
use std::str::FromStr;

/// 每日阅读量（date 为 `YYYY-MM-DD`，UTC）。
#[derive(Debug, Clone, Serialize)]
pub struct DailyCount {
    pub date: String,
    pub count: i64,
}

/// 统计口径：只算真人，还是连机器人一起算。
///
/// 博客的访问量被机器人撑大（SEO 工具、AI 爬虫、扫描器、伪装车队……），
/// 后台默认只展示**真人阅读**，需要排查时可切到「含爬虫」看原始 PV。
/// 自家机器的互访（忽略名单）任何口径下都不计入。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrafficMode {
    /// 只算真人阅读（`human` + `ai_user`）。
    Human,
    /// 连机器人一起算（`human` + 各类机器人，不含自家互访）。
    All,
}

impl TrafficMode {
    /// 解析后台 / API 的查询参数（`bots=1` 表示含爬虫）。
    pub fn from_query(value: Option<&str>) -> Self {
        match value {
            Some("1") | Some("all") | Some("true") => Self::All,
            _ => Self::Human,
        }
    }

    /// 是否含爬虫。
    pub fn include_bots(self) -> bool {
        matches!(self, Self::All)
    }

    /// 拼出 WHERE 条件片段（`alias` 为表别名，可为空串）。
    pub fn condition(self, alias: &str) -> String {
        match self {
            Self::Human => crate::services::ua::human_condition(alias),
            Self::All => crate::services::ua::all_condition(alias),
        }
    }
}

/// 流量分桶聚合行（后台「访问构成」表）。
#[derive(Debug, Clone, Serialize)]
pub struct BucketStat {
    /// 桶 key（`page_views.bucket` 的值）。
    pub key: String,
    /// 桶中文名。
    pub label: &'static str,
    /// 访问次数。
    pub count: i64,
    /// 是否计入真实阅读。
    pub is_human: bool,
}

/// 阅读汇总：总量 + 每日趋势。
#[derive(Debug, Clone, Serialize)]
pub struct StatsSummary {
    pub total_views: i64,
    pub total_posts: i64,
    pub total_moments: i64,
    pub total_attachments: i64,
    pub trend: Vec<DailyCount>,
}

/// 地区聚合行（按 country/province/city 分组）。
#[derive(Debug, Clone)]
pub struct RegionStat {
    pub country: String,
    pub province: String,
    pub city: String,
    pub count: i64,
}

/// 跳转来源聚合行（按 source 分类分组）。
#[derive(Debug, Clone)]
pub struct SourceStat {
    pub source: String,
    pub count: i64,
}

/// 跳转来源分类：按 referer 域名识别平台。key 存库（`classify_referer` 返回值），
/// AI 助手引荐来源：命中返回 `ai_*` 来源 key（后台按 `ai_` 前缀汇总成「AI 来源」）。
/// 按 host 精确匹配域名或其子域，避免 substring 误伤（如 `meta.ai` 撞上别的域名）。
fn ai_referer_source(host: &str) -> Option<&'static str> {
    const AI_HOSTS: &[(&str, &[&str])] = &[
        ("ai_chatgpt", &["chatgpt.com", "chat.openai.com"]),
        ("ai_perplexity", &["perplexity.ai"]),
        ("ai_claude", &["claude.ai"]),
        ("ai_copilot", &["copilot.microsoft.com", "copilot.cloud.microsoft"]),
        ("ai_gemini", &["gemini.google.com"]),
        ("ai_deepseek", &["chat.deepseek.com", "deepseek.com"]),
        ("ai_doubao", &["doubao.com"]),
        ("ai_kimi", &["kimi.moonshot.cn", "kimi.com"]),
        ("ai_yuanbao", &["yuanbao.tencent.com"]),
        ("ai_qwen", &["chat.qwen.ai", "tongyi.aliyun.com"]),
        ("ai_grok", &["grok.com"]),
        ("ai_meta", &["meta.ai"]),
        ("ai_mistral", &["chat.mistral.ai"]),
        ("ai_poe", &["poe.com"]),
    ];
    AI_HOSTS.iter().find_map(|(key, hosts)| {
        hosts
            .iter()
            .any(|h| host == *h || host.ends_with(&format!(".{h}")))
            .then_some(*key)
    })
}

/// 中文名映射见 `admin::stats::source_view`；无 referer 记直接访问，未知域名归其他。
pub fn classify_referer(referer: &str) -> &'static str {
    let r = referer.to_ascii_lowercase();
    if r.is_empty() {
        return "direct";
    }
    // AI 助手引荐先判：gemini.google.com 也含 `google.`，不能被后面的 Google 搜索抢走
    let host = crate::services::referer::parse(referer).domain;
    if let Some(ai) = ai_referer_source(&host) {
        return ai;
    }
    if r.contains("mp.weixin.qq.com") || r.contains("weixin") {
        return "wechat";
    }
    if r.contains("zhihu.com") {
        return "zhihu";
    }
    if r.contains("csdn.net") {
        return "csdn";
    }
    if r.contains("juejin.cn") {
        return "juejin";
    }
    if r.contains("weibo.com") {
        return "weibo";
    }
    if r.contains("jianshu.com") {
        return "jianshu";
    }
    if r.contains("github.com") {
        return "github";
    }
    if r.contains("google.") {
        return "google";
    }
    if r.contains("bing.com") {
        return "bing";
    }
    if r.contains("baidu.com") {
        return "baidu";
    }
    "other"
}

/// 记录一次阅读：事务内写入 page_views（含解析地区与访问分析维度）并累加阅读数。
///
/// 写入时同步解析 UA 与 Referer，把设备/浏览器/系统/来源域名/来源路径/
/// 搜索关键词/访客指纹/流量分桶落到 `page_views` 的独立列——这样后台分析可以
/// 直接 `GROUP BY`，不必在 SQL 里做字符串魔法（存量数据的同口径回填见
/// `db::ensure_traffic_schema`）。
///
/// **阅读数只记真人**：`posts.views` 是文章标题旁那个「阅读 N」，
/// 爬虫每抓一次就 +1 会把它撑大几倍（实测某篇 249 次阅读里 160 次是机器人）。
/// 机器人的访问量单独记到 `posts.bot_views`，真实阅读与爬虫量一目了然。
pub async fn record_view(
    db: &Db,
    post_id: i64,
    ip: &str,
    ua: &str,
    referer: &str,
    searcher: &Searcher,
) -> AppResult<()> {
    let region = match ip.parse::<IpAddr>() {
        Ok(ip) => searcher.lookup(&ip),
        Err(_) => Region::local(),
    };
    let ua_info = crate::services::ua::parse(ua);
    let ref_info = crate::services::referer::parse(referer);
    let visitor_id = crate::db::visitor_fingerprint(ip, ua);
    // 自家机器的互访：既不是读者也不是爬虫，单列一个桶
    let ignore_spec = crate::services::settings::get(db, IGNORE_IPS_KEY)
        .await?
        .unwrap_or_default();
    // 已登记的机器人 UA（后台人工标记 / 自动识别的伪装车队）：
    // 之后新来的同 UA 访问直接算爬虫，不再计入阅读数。
    // 只在「本来会被当成真人」时才查——机器人查了也没有意义。
    let marked_bot = if ua_info.bucket.is_bot() {
        false
    } else {
        crate::services::fleet::is_marked(db, ua).await?
    };
    let bucket = if crate::services::ignore::is_ignored(&ignore_spec, ip) {
        crate::services::ua::Bucket::SelfTraffic
    } else if marked_bot {
        crate::services::ua::Bucket::Fake
    } else {
        ua_info.bucket
    };
    let mut tx = db.begin().await?;
    sqlx::query(
        "INSERT INTO page_views(post_id, ip, ua, referer, source, country, province, city,
                                device, browser, os, ref_domain, ref_path, search_query, visitor_id, bucket)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(post_id)
    .bind(ip)
    .bind(ua)
    .bind(referer)
    .bind(classify_referer(referer))
    .bind(&region.country)
    .bind(&region.province)
    .bind(&region.city)
    .bind(ua_info.device_type.as_str())
    .bind(&ua_info.browser)
    .bind(&ua_info.os)
    .bind(&ref_info.domain)
    .bind(&ref_info.path)
    .bind(&ref_info.search_query)
    .bind(&visitor_id)
    .bind(bucket.as_str())
    .execute(&mut *tx)
    .await?;
    // 阅读数只记真人；机器人的访问量单独累计，互访与未知 UA 不计入任何一栏
    if bucket.is_human() {
        sqlx::query("UPDATE posts SET views = views + 1 WHERE id = ?")
            .bind(post_id)
            .execute(&mut *tx)
            .await?;
    } else if bucket.is_bot() {
        sqlx::query("UPDATE posts SET bot_views = bot_views + 1 WHERE id = ?")
            .bind(post_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// 后台「统计忽略 IP」设置键：自家机器的 IP / 网段（逗号或换行分隔）。
pub const IGNORE_IPS_KEY: &str = "stats_ignore_ips";

/// 阅读汇总：`from`/`to` 为 `YYYY-MM-DD`（站点时区日期，当日边界，上界开区间），
/// `None` 不设限；趋势按站点时区自然日分组（TZ 由 `tz` 指定）。
/// `mode` 决定统计口径（只算真人 / 含爬虫）。
pub async fn summary(
    db: &Db,
    from: Option<&str>,
    to: Option<&str>,
    tz: &Tz,
    mode: TrafficMode,
) -> AppResult<StatsSummary> {
    let (where_sql, binds) = range_filter("created_at", from, to, tz, mode);
    let count_sql = format!("SELECT COUNT(*) FROM page_views {where_sql}");
    let mut q = sqlx::query(&count_sql);
    for b in &binds {
        q = q.bind(b);
    }
    let total_views: i64 = q.fetch_one(db).await?.get(0);
    let total_posts: i64 = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM posts")
        .fetch_one(db)
        .await?;
    let total_moments: i64 = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM moments")
        .fetch_one(db)
        .await?;
    let total_attachments: i64 = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM attachments")
        .fetch_one(db)
        .await?;
    // 趋势：取范围内 created_at 逐条按站点时区归属自然日（SQLite 无 IANA，应用层分组；
    // 个人博客量级逐行读取可接受）
    let trend_sql = format!("SELECT created_at FROM page_views {where_sql} ORDER BY created_at");
    let mut trend_q = sqlx::query(&trend_sql);
    for b in &binds {
        trend_q = trend_q.bind(b);
    }
    let trend_rows = trend_q.fetch_all(db).await?;
    let mut by_day: Vec<(String, i64)> = Vec::new();
    for row in trend_rows {
        let raw: String = row.get("created_at");
        let parsed = NaiveDateTime::parse_from_str(raw.trim_end_matches('Z'), "%Y-%m-%dT%H:%M:%S");
        let Ok(ndt) = parsed else { continue };
        let utc_dt = DateTime::<Utc>::from_naive_utc_and_offset(ndt, Utc);
        let day = utc_dt.with_timezone(tz).format("%Y-%m-%d").to_string();
        match by_day.last_mut() {
            Some((d, c)) if *d == day => *c += 1,
            _ => by_day.push((day, 1)),
        }
    }
    let trend: Vec<DailyCount> = by_day
        .into_iter()
        .map(|(date, count)| DailyCount { date, count })
        .collect();
    Ok(StatsSummary {
        total_views,
        total_posts,
        total_moments,
        total_attachments,
        trend,
    })
}

/// 全站排行指标：累计阅读量 / 累计点赞量。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RankingMetric {
    Views,
    Likes,
}

impl RankingMetric {
    pub fn from_query(value: Option<&str>) -> Self {
        match value {
            Some("likes") => Self::Likes,
            _ => Self::Views,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Views => "views",
            Self::Likes => "likes",
        }
    }
}

/// 全站累计排行：按 posts.views 或 posts.like_count 降序，只统计已发布文章。
pub async fn top_posts_by_metric(
    db: &Db,
    metric: RankingMetric,
    limit: i64,
) -> AppResult<Vec<(Post, i64)>> {
    let (value_col, order_sql) = match metric {
        RankingMetric::Views => ("p.views", "p.views DESC, p.id ASC"),
        RankingMetric::Likes => ("p.like_count", "p.like_count DESC, p.id ASC"),
    };
    let sql = format!(
        "SELECT {POST_COLUMNS}, {value_col} AS metric_value \
         FROM posts p WHERE p.status = 'published' AND p.post_type = 'post' \
         ORDER BY {order_sql} LIMIT ?"
    );
    let rows = sqlx::query(&sql).bind(limit).fetch_all(db).await?;
    Ok(rows
        .iter()
        .map(|r| {
            (
                PostStatRow::from_row(r).expect("行结构匹配").into(),
                r.get("metric_value"),
            )
        })
        .collect())
}

/// 阅读量 Top 文章（按浏览量倒序），返回 (Post, 期间浏览量)。
pub async fn top_posts(
    db: &Db,
    from: Option<&str>,
    to: Option<&str>,
    limit: i64,
    tz: &Tz,
    mode: TrafficMode,
) -> AppResult<Vec<(Post, i64)>> {
    let (where_sql, binds) = range_filter("pv.created_at", from, to, tz, mode);
    let sql = format!(
        "SELECT {POST_COLUMNS}, COUNT(pv.id) AS view_count \
         FROM posts p JOIN page_views pv ON pv.post_id = p.id \
         {where_sql} \
         GROUP BY p.id ORDER BY view_count DESC, p.id LIMIT ?"
    );
    let mut q = sqlx::query(&sql);
    for b in &binds {
        q = q.bind(b);
    }
    q = q.bind(limit);
    let rows = q.fetch_all(db).await?;
    Ok(rows
        .iter()
        .map(|r| {
            (
                PostStatRow::from_row(r).expect("行结构匹配").into(),
                r.get("view_count"),
            )
        })
        .collect())
}

/// 地区阅读量分组（按 country/province/city 汇总，浏览量倒序）。
pub async fn by_region(
    db: &Db,
    from: Option<&str>,
    to: Option<&str>,
    tz: &Tz,
    mode: TrafficMode,
) -> AppResult<Vec<RegionStat>> {
    let (where_sql, binds) = range_filter("created_at", from, to, tz, mode);
    let sql = format!(
        "SELECT country, province, city, COUNT(*) AS count \
         FROM page_views {where_sql} \
         GROUP BY country, province, city ORDER BY count DESC, country, province, city"
    );
    let mut q = sqlx::query(&sql);
    for b in &binds {
        q = q.bind(b);
    }
    let rows = q.fetch_all(db).await?;
    Ok(rows
        .iter()
        .map(|r| RegionStat {
            country: r.get("country"),
            province: r.get("province"),
            city: r.get("city"),
            count: r.get("count"),
        })
        .collect())
}

/// 跳转来源分布：按 source 分类分组，阅读降序（direct 无 referer 通常最多）。
pub async fn by_source(
    db: &Db,
    from: Option<&str>,
    to: Option<&str>,
    tz: &Tz,
    mode: TrafficMode,
) -> AppResult<Vec<SourceStat>> {
    let (where_sql, binds) = range_filter("created_at", from, to, tz, mode);
    let sql = format!(
        "SELECT source, COUNT(*) AS count \
         FROM page_views {where_sql} \
         GROUP BY source ORDER BY count DESC, source"
    );
    let mut q = sqlx::query(&sql);
    for b in &binds {
        q = q.bind(b);
    }
    let rows = q.fetch_all(db).await?;
    Ok(rows
        .iter()
        .map(|r| SourceStat {
            source: r.get("source"),
            count: r.get("count"),
        })
        .collect())
}

/// 清空阅读明细日志（page_views 表；posts.views 累计计数保留）。
pub async fn clear_logs(db: &Db) -> AppResult<()> {
    sqlx::query("DELETE FROM page_views").execute(db).await?;
    Ok(())
}

/// 把可选的 `YYYY-MM-DD` 范围 + 流量口径转成 SQL WHERE 片段与绑定值。
/// `from`/`to` 为站点时区下的自然日：下界 = 该日 00:00（本地）对应的 UTC 时刻，
/// 上界 = 次日 00:00（本地）对应的 UTC 时刻（开区间）。created_at 存 UTC ISO
/// 字符串（`YYYY-MM-DDTHH:MM:SSZ`），字典序即时间序，直接按转换后的 UTC 串比较。
///
/// 流量口径条件与时间条件用同一个表别名（`pv.created_at` → 别名 `pv`），
/// 否则 JOIN 查询里 `bucket` 会触发 SQLite 的「ambiguous column name」。
fn range_filter(
    col: &str,
    from: Option<&str>,
    to: Option<&str>,
    tz: &Tz,
    mode: TrafficMode,
) -> (String, Vec<String>) {
    let (lower, upper) = crate::services::timezone::local_day_utc_bounds(from, to, tz);
    let mut conds: Vec<String> = Vec::new();
    let mut binds: Vec<String> = Vec::new();
    if let Some(f) = lower {
        conds.push(format!("{col} >= ?"));
        binds.push(f);
    }
    if let Some(t) = upper {
        conds.push(format!("{col} < ?"));
        binds.push(t);
    }
    // 流量口径（只算真人 / 含爬虫）
    conds.push(mode.condition(alias_of(col)));
    let where_sql = if conds.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", conds.join(" AND "))
    };
    (where_sql, binds)
}

/// 从列名推断表别名：`pv.created_at` → `pv`，`created_at` → 空串。
fn alias_of(col: &str) -> &str {
    col.split_once('.').map(|(a, _)| a).unwrap_or("")
}

/// 流量分桶分布：各桶的访问次数（后台「访问构成」表）。
///
/// 始终返回**全部桶**（含计数为 0 的），这样切换口径时表格结构不变，
/// 读者能直接看出「机器人占了多少」。
pub async fn by_bucket(
    db: &Db,
    from: Option<&str>,
    to: Option<&str>,
    tz: &Tz,
) -> AppResult<Vec<BucketStat>> {
    let (where_sql, binds) = range_filter("created_at", from, to, tz, TrafficMode::All);
    let sql = format!("SELECT bucket, COUNT(*) AS c FROM page_views {where_sql} GROUP BY bucket");
    let mut q = sqlx::query(&sql);
    for b in &binds {
        q = q.bind(b);
    }
    let rows = q.fetch_all(db).await?;
    let mut counts: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    for row in &rows {
        let key: String = row.get("bucket");
        counts.insert(key, row.get("c"));
    }
    Ok(crate::services::ua::ALL_BUCKETS
        .iter()
        .map(|b| BucketStat {
            key: b.as_str().to_string(),
            label: b.label(),
            count: counts.get(b.as_str()).copied().unwrap_or(0),
            is_human: b.is_human(),
        })
        .collect())
}

/// 单篇文章的访问构成（真人阅读 / 爬虫访问 / 总访问）。
///
/// 用于后台下钻：让「这篇 249 次阅读里有 160 次是机器人」这种结论
/// 不必再靠手工查表。
pub async fn post_view_breakdown(db: &Db, post_id: i64) -> AppResult<(i64, i64, i64)> {
    let row: (i64, i64, i64) = sqlx::query_as(
        "SELECT
            COALESCE(SUM(CASE WHEN bucket IN ('human','ai_user') THEN 1 ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN bucket IN ('search','ai_crawler','seo_tool','scanner','fake','bot_other') THEN 1 ELSE 0 END), 0),
            COUNT(*)
         FROM page_views WHERE post_id = ?",
    )
    .bind(post_id)
    .fetch_one(db)
    .await?;
    Ok(row)
}

/// 重算某篇文章的 `views`（真人阅读）与 `bot_views`（爬虫访问）。
///
/// 访问分桶被改判时（人工标记伪装车队 / 取消标记）调用：文章标题旁的
/// 「阅读 N」必须跟着分桶走，否则标完爬虫，数字还是旧的。
pub async fn recompute_post_views(db: &Db, post_id: i64) -> AppResult<()> {
    let human = crate::services::ua::human_condition("pv");
    let bot = crate::services::ua::bot_condition("pv");
    sqlx::query(&format!(
        "UPDATE posts SET
            views = (SELECT COUNT(*) FROM page_views pv WHERE pv.post_id = posts.id AND {human}),
            bot_views = (SELECT COUNT(*) FROM page_views pv WHERE pv.post_id = posts.id AND {bot})
         WHERE id = ?"
    ))
    .bind(post_id)
    .execute(db)
    .await?;
    Ok(())
}

/// posts 表列（带 `p.` 前缀，与 `PostStatRow` 字段顺序一致）。
const POST_COLUMNS: &str = "p.id, p.uuid, p.slug, p.title, p.content_md, p.excerpt, p.status, \
    p.post_type, p.published_at, p.created_at, p.updated_at, p.views, p.like_count, p.category_id";

/// 排行榜行：13 个 post 字段（view_count 不在此结构内，另行 `Row::get` 读取，
/// FromRow 对结果集多余列自动忽略）。
#[derive(FromRow)]
struct PostStatRow {
    id: i64,
    uuid: String,
    slug: String,
    title: String,
    content_md: String,
    excerpt: String,
    status: String,
    post_type: String,
    published_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    views: i64,
    like_count: i64,
    category_id: Option<i64>,
}

impl From<PostStatRow> for Post {
    fn from(r: PostStatRow) -> Self {
        Post {
            id: r.id,
            uuid: r.uuid,
            slug: r.slug,
            title: r.title,
            content_md: r.content_md,
            excerpt: r.excerpt,
            status: PostStatus::from_str(&r.status).unwrap_or_default(),
            post_type: PostType::from_str(&r.post_type).unwrap_or_default(),
            published_at: r.published_at,
            created_at: r.created_at,
            updated_at: r.updated_at,
            views: r.views,
            like_count: r.like_count,
            category_id: r.category_id,
            column_id: None,
            column_sort: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::classify_referer;

    #[test]
    fn classify_wechat() {
        assert_eq!(classify_referer("https://mp.weixin.qq.com/s/abc"), "wechat");
        assert_eq!(classify_referer("https://weixin.qq.com/x"), "wechat");
    }

    #[test]
    fn classify_platforms() {
        assert_eq!(
            classify_referer("https://www.zhihu.com/question/1"),
            "zhihu"
        );
        assert_eq!(
            classify_referer("https://blog.csdn.net/abc/article/1"),
            "csdn"
        );
        assert_eq!(classify_referer("https://juejin.cn/post/1"), "juejin");
        assert_eq!(classify_referer("https://weibo.com/u/123"), "weibo");
        assert_eq!(classify_referer("https://www.jianshu.com/p/abc"), "jianshu");
        assert_eq!(
            classify_referer("https://github.com/Angryshark128/hancic-blog"),
            "github"
        );
    }

    #[test]
    fn classify_search_engines() {
        assert_eq!(
            classify_referer("https://www.google.com/search?q=x"),
            "google"
        );
        assert_eq!(classify_referer("https://cn.bing.com/search?q=x"), "bing");
        assert_eq!(classify_referer("https://www.baidu.com/s?wd=x"), "baidu");
    }

    #[test]
    fn classify_direct_and_other() {
        assert_eq!(classify_referer(""), "direct");
        assert_eq!(classify_referer("https://example.com/page"), "other");
    }
}
