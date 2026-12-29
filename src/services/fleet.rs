//! 伪装机器人「车队」识别：靠**访问行为分布**而不是 UA 文本抓机器人。
//!
//! 有一类机器人不用自己的 UA，而是**冒充普通浏览器**（伪装成 iPhone Safari、
//! 轮换 Chrome 版本号）。它们躲过 UA 关键字匹配，却躲不过行为特征：
//!
//! - 同一个 UA 出现在**大量不同 IP** 上（真人换设备/换网络不会这样密集）；
//! - 横跨**多个国家**（真人不会在一天内从多国访问同一个博客）；
//! - **几乎不带 referer**（真人从搜索 / 社交点进来基本都带 referer）；
//! - **全天均匀分布**（真人有作息：凌晨少、晚上多；脚本 24 小时等量）。
//!
//! 四条同时成立才判为「疑似伪装车队」。判定结果**不直接改口径**——
//! 只有同时满足「UA 本身就不像真人浏览器」（结构特征缺失或版本早已过时）
//! 的候选才会被自动标记；其余候选只在后台列出，等人工确认。
//!
//! 人工确认过的 UA 落在 `bot_ua_rules` 表（`source = 'manual'`），
//! 之后新来的同 UA 访问在**写入时**就会被直接判成机器人。

use crate::db::Db;
use crate::error::AppResult;
use serde::Serialize;
use sqlx::Row;

/// 候选 UA 的最小命中数（低于此值无法谈「车队」）。
pub const MIN_HITS: i64 = 30;
/// 候选 UA 的最小不同 IP 数。
pub const MIN_IPS: i64 = 10;
/// 候选 UA 的最小不同国家数。
pub const MIN_COUNTRIES: i64 = 3;
/// 无 referer 占比下限（真人从站内跳转/搜索进来大多带 referer）。
pub const MIN_NO_REFERRER_RATIO: f64 = 0.8;
/// 覆盖的「小时」下限（真人作息会让凌晨几乎为 0）。
pub const MIN_HOURS: usize = 12;
/// 单小时最大占比上限（真人访问会向晚间集中）。
pub const MAX_HOUR_SHARE: f64 = 0.35;

/// 疑似伪装车队的候选 UA。
#[derive(Debug, Clone, Serialize)]
pub struct FleetCandidate {
    /// UA 原文。
    pub ua: String,
    /// 命中次数。
    pub hits: i64,
    /// 不同 IP 数。
    pub ips: i64,
    /// 不同国家数。
    pub countries: i64,
    /// 无 referer 占比（0–1）。
    pub no_referer_ratio: f64,
    /// 无 referer 占比（0–100，保留一位小数）——模板直接用，避免在模板里算术。
    pub no_referer_pct: f64,
    /// 覆盖的小时数（0–24）。
    pub hours_covered: usize,
    /// 单小时最大占比（0–1）。
    pub max_hour_share: f64,
    /// UA 文本是否已「不像真人浏览器」（结构特征缺失 / 版本过时）。
    pub implausible: bool,
    /// 是否已被自动标记为机器人（`bot_ua_rules` 里已有记录）。
    pub marked: bool,
}

impl FleetCandidate {
    /// 是否满足「疑似伪装车队」的全部行为条件。
    pub fn is_fleet(&self) -> bool {
        self.hits >= MIN_HITS
            && self.ips >= MIN_IPS
            && self.countries >= MIN_COUNTRIES
            && self.no_referer_ratio >= MIN_NO_REFERRER_RATIO
            && self.hours_covered >= MIN_HOURS
            && self.max_hour_share <= MAX_HOUR_SHARE
    }
}

/// 找出疑似伪装车队的候选 UA（只返回满足行为条件的候选）。
pub async fn detect(db: &Db) -> AppResult<Vec<FleetCandidate>> {
    // 1) 先按 UA 聚合出「多 IP / 多国家 / 少 referer」的粗筛结果
    let rows = sqlx::query(
        "SELECT ua,
                COUNT(*) AS hits,
                COUNT(DISTINCT ip) AS ips,
                COUNT(DISTINCT country) AS countries,
                SUM(CASE WHEN ref_domain = '' THEN 1 ELSE 0 END) AS no_ref
         FROM page_views
         WHERE bucket IN ('human','ai_user','unknown') AND ua != ''
         GROUP BY ua
         HAVING hits >= ? AND ips >= ? AND countries >= ?
         ORDER BY hits DESC",
    )
    .bind(MIN_HITS)
    .bind(MIN_IPS)
    .bind(MIN_COUNTRIES)
    .fetch_all(db)
    .await?;

    let mut coarse: Vec<(String, i64, i64, i64, f64)> = Vec::new();
    for row in &rows {
        let hits: i64 = row.get("hits");
        let no_ref: i64 = row.get("no_ref");
        coarse.push((
            row.get::<String, _>("ua"),
            hits,
            row.get("ips"),
            row.get("countries"),
            no_ref as f64 / hits.max(1) as f64,
        ));
    }
    if coarse.is_empty() {
        return Ok(Vec::new());
    }

    // 2) 逐个候选统计「小时分布」：真人有作息，脚本 24 小时等量
    let mut out: Vec<FleetCandidate> = Vec::new();
    for (ua, hits, ips, countries, no_referer_ratio) in coarse {
        let (hours_covered, max_hour_share) = hour_distribution(db, &ua).await?;
        let marked = is_marked(db, &ua).await?;
        let candidate = FleetCandidate {
            implausible: crate::services::ua::is_implausible_ua(&ua),
            ua,
            hits,
            ips,
            countries,
            no_referer_ratio,
            no_referer_pct: (no_referer_ratio * 1000.0).round() / 10.0,
            hours_covered,
            max_hour_share,
            marked,
        };
        if candidate.is_fleet() {
            out.push(candidate);
        }
    }
    Ok(out)
}

/// 统计某个 UA 的「小时分布」：返回 (覆盖的小时数, 单小时最大占比)。
///
/// 用 UTC 小时即可判断作息（时区平移不改变「是否全天均匀」这一性质）。
async fn hour_distribution(db: &Db, ua: &str) -> AppResult<(usize, f64)> {
    let rows = sqlx::query("SELECT created_at FROM page_views WHERE ua = ?")
        .bind(ua)
        .fetch_all(db)
        .await?;
    let mut hours = [0i64; 24];
    let mut total = 0i64;
    for row in &rows {
        let raw: String = row.get("created_at");
        // created_at 形如 `2026-08-09T13:04:05Z`：第 11..13 段是小时
        if let Some(hour) = raw.get(11..13).and_then(|h| h.parse::<usize>().ok()) {
            if hour < 24 {
                hours[hour] += 1;
                total += 1;
            }
        }
    }
    if total == 0 {
        return Ok((0, 0.0));
    }
    let covered = hours.iter().filter(|c| **c > 0).count();
    let max = hours.iter().copied().max().unwrap_or(0);
    Ok((covered, max as f64 / total as f64))
}

/// 该 UA 是否已在 `bot_ua_rules` 中（已被标记为机器人）。
pub async fn is_marked(db: &Db, ua: &str) -> AppResult<bool> {
    let n: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM bot_ua_rules WHERE ua = ?")
        .bind(ua)
        .fetch_one(db)
        .await?;
    Ok(n.0 > 0)
}

/// 把某个 UA 标记为机器人：写入规则表，并把已有访问行改判为 `fake` 桶。
pub async fn mark_as_bot(db: &Db, ua: &str, reason: &str) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO bot_ua_rules(ua, reason, source) VALUES (?, ?, 'manual')
         ON CONFLICT(ua) DO UPDATE SET reason = excluded.reason",
    )
    .bind(ua)
    .bind(reason)
    .execute(db)
    .await?;
    reclassify(db, ua).await?;
    Ok(())
}

/// 自动标记（来源 `auto`）：与手动标记同样的效果，但记下判定理由。
pub async fn mark_as_bot_auto(db: &Db, ua: &str, reason: &str) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO bot_ua_rules(ua, reason, source) VALUES (?, ?, 'auto')
         ON CONFLICT(ua) DO UPDATE SET reason = excluded.reason",
    )
    .bind(ua)
    .bind(reason)
    .execute(db)
    .await?;
    reclassify(db, ua).await?;
    Ok(())
}

/// 把命中该 UA 的访问行改判为 `fake` 桶（机器人），并重算受影响文章的阅读数。
async fn reclassify(db: &Db, ua: &str) -> AppResult<()> {
    // 先记下受影响的文章（改判后就没法从 bucket 找回来了）
    let post_ids: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT post_id FROM page_views
         WHERE ua = ? AND bucket IN ('human','ai_user','unknown','')",
    )
    .bind(ua)
    .fetch_all(db)
    .await?;
    sqlx::query(
        "UPDATE page_views SET bucket = 'fake', device = 'bot' WHERE ua = ? AND bucket IN ('human','ai_user','unknown','')",
    )
    .bind(ua)
    .execute(db)
    .await?;
    // 文章标题旁的「阅读 N」跟着分桶走
    for post_id in post_ids {
        crate::services::stats::recompute_post_views(db, post_id).await?;
    }
    Ok(())
}

/// 取消标记：把规则删掉，把访问行改判回按 UA 解析的桶，并重算阅读数。
pub async fn unmark(db: &Db, ua: &str) -> AppResult<()> {
    sqlx::query("DELETE FROM bot_ua_rules WHERE ua = ?")
        .bind(ua)
        .execute(db)
        .await?;
    // 改判回 UA 解析出来的桶（可能是真人，也可能是别的机器人）
    let rows: Vec<(i64, i64, String)> =
        sqlx::query_as("SELECT id, post_id, ua FROM page_views WHERE ua = ? AND bucket = 'fake'")
            .bind(ua)
            .fetch_all(db)
            .await?;
    let mut post_ids: Vec<i64> = Vec::new();
    for (id, post_id, row_ua) in &rows {
        let info = crate::services::ua::parse(row_ua);
        sqlx::query(
            "UPDATE page_views SET bucket = ?, device = ?, browser = ?, os = ? WHERE id = ?",
        )
        .bind(info.bucket.as_str())
        .bind(info.device_type.as_str())
        .bind(&info.browser)
        .bind(&info.os)
        .bind(id)
        .execute(db)
        .await?;
        if !post_ids.contains(post_id) {
            post_ids.push(*post_id);
        }
    }
    for post_id in post_ids {
        crate::services::stats::recompute_post_views(db, post_id).await?;
    }
    Ok(())
}

/// 已登记的 UA 规则（后台展示）。
#[derive(Debug, Clone, Serialize)]
pub struct RuleInfo {
    /// UA 原文。
    pub ua: String,
    /// 判定理由。
    pub reason: String,
    /// 来源：`manual`（人工登记）/ `auto`（自动识别）。
    pub source: String,
    /// 登记时间。
    pub created_at: String,
}

/// 列出已登记的 UA 规则（后台展示）。
pub async fn list_rules(db: &Db) -> AppResult<Vec<RuleInfo>> {
    let rows = sqlx::query(
        "SELECT ua, reason, source, created_at FROM bot_ua_rules ORDER BY created_at DESC, ua ASC",
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .iter()
        .map(|r| RuleInfo {
            ua: r.get("ua"),
            reason: r.get("reason"),
            source: r.get("source"),
            created_at: r.get("created_at"),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fleet_needs_all_signals() {
        let base = FleetCandidate {
            ua: "x".into(),
            hits: 100,
            ips: 20,
            countries: 5,
            no_referer_ratio: 0.95,
            no_referer_pct: 95.0,
            hours_covered: 24,
            max_hour_share: 0.1,
            implausible: true,
            marked: false,
        };
        assert!(base.is_fleet());
        // referer 齐全 → 可能是真人
        let mut c = base.clone();
        c.no_referer_ratio = 0.2;
        assert!(!c.is_fleet());
        // 只在白天活动 → 可能是真人
        let mut c = base.clone();
        c.hours_covered = 8;
        assert!(!c.is_fleet());
        // IP 不分散 → 可能是同一个人
        let mut c = base.clone();
        c.ips = 3;
        assert!(!c.is_fleet());
        // 命中量太少 → 谈不上车队
        let mut c = base.clone();
        c.hits = 10;
        assert!(!c.is_fleet());
    }
}
