//! 评论本地索引（仪表盘统计用）与 remark42 同步。
//!
//! 背景：remark42 没有「按时间范围统计全站评论」的接口，`/last/{limit}` 最多只返回
//! 最近 1000 条（`lastLimit`）。评论量一大，仪表盘的总评论数 / 评论趋势 / 评论排行
//! 就会失真。这里把 remark42 的评论**最小字段**同步进博客自己的 SQLite：
//!
//! ```sql
//! comment_index(id, url, post_id, created_at, pending)
//! ```
//!
//! 索引是**派生数据**，只为了聚合查询（总数 / 按天 / 按文章），不含评论正文；
//! remark42 仍是评论的唯一真源，后台审核页仍实时走 remark42 API。
//!
//! 同步策略（后台任务，默认每 300 秒；`comments_sync_interval_secs`，0 = 关闭）：
//! - **全量**：`GET /api/v1/admin/export?site=...&mode=stream`（管理员 Basic Auth）。
//!   流式 NDJSON：第一行是 meta（`version/users/posts`），之后每行一条评论。
//!   写入临时表后一次性换表（WAL 下读者看到的是旧快照，不会读到半成品）。
//!   - 用于：首次同步、距上次全量超过 6 小时、增量发现可能溢出（返回满 1000 条）。
//! - **增量**：`GET /api/v1/last/1000?site=...&since=<游标毫秒>`（管理员视角，含待审）。
//!   只同步新评论（upsert）；若恰好返回 1000 条，无法确认是否还有更早的新评论，
//!   直接退回全量同步，保证不丢。
//! - 游标保存在 settings（`comment_index_cursor_ms` = 已见评论的最大时间毫秒），
//!   首次全量后推进；删除/审批等状态变化不改变评论时间，因此靠定期全量对齐，
//!   同时后台审核页的批准/删除会即时更新本地索引。
//!
//! 时间统一存 UTC 秒级 `YYYY-MM-DDTHH:MM:SSZ`，与站内日期范围边界可直接字符串比较。
//! 同步失败只记录日志并写入 `comment_index_last_error`，不影响博客其它功能；
//! 下次定时任务自动重试。

use crate::config::Config;
use crate::db::Db;
use crate::models::Post;
use crate::services::{posts, timezone};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde::Deserialize;
use std::collections::HashMap;
use std::time::Duration;

/// `/last/{limit}` 的上限（remark42 的 lastLimit）。
const LAST_LIMIT: u32 = 1000;
/// 距上次全量同步超过这个时长就做一次全量对齐（删除 / 审批状态变化靠它兜底）。
const FULL_SYNC_INTERVAL_SECS: i64 = 6 * 3600;
/// 批量写入临时表的条数（每条一次事务 → 500 条一批，避免长事务）。
const INSERT_BATCH: usize = 500;
/// settings 键：已同步到的评论时间游标（毫秒时间戳）。
const KEY_CURSOR: &str = "comment_index_cursor_ms";
/// settings 键：上次全量同步时间（Unix 秒）。
const KEY_FULL_AT: &str = "comment_index_full_sync_at";
/// settings 键：上次同步时间（Unix 秒，不论全量/增量）。
const KEY_LAST_AT: &str = "comment_index_last_sync_at";
/// settings 键：最近一次同步失败的原因（成功后清空）。
const KEY_ERROR: &str = "comment_index_last_error";

/// 同步结果（日志/测试用）。
#[derive(Debug, Clone)]
pub struct SyncOutcome {
    pub mode: &'static str,
    pub comments: usize,
    pub pending: usize,
}

#[derive(Debug, Deserialize, Default)]
struct Locator {
    #[serde(default)]
    url: String,
}

/// remark42 导出/`last` 的评论记录（meta 行所有字段缺省，解析时 id 为 None 跳过）。
#[derive(Debug, Deserialize, Default)]
struct Record {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    locator: Option<Locator>,
    #[serde(default)]
    time: Option<String>,
    #[serde(default, rename = "pendingApproval")]
    pending: bool,
    #[serde(default, rename = "delete")]
    deleted: bool,
}

#[derive(Debug, Clone)]
struct RowData {
    id: String,
    url: String,
    post_id: Option<i64>,
    created_at: String,
    pending: bool,
}

/// 评论系统配置齐全（API + site + 管理口令）才同步。
fn credentials(config: &Config) -> Option<(String, String, String)> {
    let api = config
        .comments_api_url
        .trim()
        .trim_end_matches('/')
        .to_string();
    let site = config.comments_site_id.trim().to_string();
    let pass = config.comments_admin_passwd.trim().to_string();
    if api.is_empty() || site.is_empty() || pass.is_empty() {
        None
    } else {
        Some((api, site, pass))
    }
}

fn client(timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(timeout)
        .connect_timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| format!("创建 HTTP 客户端失败: {e}"))
}

async fn get_i64(db: &Db, key: &str) -> Option<i64> {
    sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = ?")
        .bind(key)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .and_then(|s| s.parse::<i64>().ok())
}

async fn set_setting(db: &Db, key: &str, value: &str) {
    if let Err(e) = sqlx::query(
        "INSERT INTO settings(key, value) VALUES (?, ?) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(key)
    .bind(value)
    .execute(db)
    .await
    {
        tracing::warn!("写入 settings[{key}] 失败: {e}");
    }
}

/// 当前文章表的 uuid → id 映射（评论 URL 里是 `/post/{uuid}`）。
async fn post_map(db: &Db) -> HashMap<String, i64> {
    match sqlx::query_as::<_, (i64, String)>(
        "SELECT id, uuid FROM posts WHERE uuid IS NOT NULL AND uuid != ''",
    )
    .fetch_all(db)
    .await
    {
        Ok(rows) => rows.into_iter().map(|(id, uuid)| (uuid, id)).collect(),
        Err(e) => {
            tracing::warn!("读取文章映射失败: {e}");
            HashMap::new()
        }
    }
}

/// 从 remark42 线程 URL 取文章 uuid：`.../post/{uuid}`（可带部署子路径）。
pub fn post_uuid_from_thread_url(url: &str) -> Option<&str> {
    let rest = url.split("/post/").nth(1)?;
    let uuid = rest.split(['/', '?', '#']).next()?;
    (!uuid.is_empty()).then_some(uuid)
}

fn resolve_post_id(map: &HashMap<String, i64>, url: &str) -> Option<i64> {
    post_uuid_from_thread_url(url).and_then(|uuid| map.get(uuid).copied())
}

/// 解析一条记录的时间：返回 (秒级 UTC 字符串, 毫秒时间戳)。
fn parse_record_time(raw: &str) -> Option<(String, i64)> {
    let dt = DateTime::parse_from_rfc3339(raw).ok()?;
    let utc = dt.with_timezone(&Utc);
    Some((
        utc.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        utc.timestamp_millis(),
    ))
}

/// 把导出记录转成索引行（跳过 meta / 已删除 / 缺失时间）。
fn record_row(
    rec: &Record,
    map: &HashMap<String, i64>,
    max_ms: &mut Option<i64>,
) -> Option<RowData> {
    let id = rec.id.as_deref()?.trim();
    if id.is_empty() {
        return None;
    }
    let time = rec.time.as_deref()?;
    let (created_at, ms) = parse_record_time(time)?;
    // 游标要推进到包括已删除评论的最大时间，否则已删除的最新评论会让增量永远重扫。
    *max_ms = Some((*max_ms).map_or(ms, |cur| cur.max(ms)));
    if rec.deleted {
        return None;
    }
    let url = rec
        .locator
        .as_ref()
        .map(|l| l.url.trim().to_string())
        .unwrap_or_default();
    if url.is_empty() {
        return None;
    }
    Some(RowData {
        id: id.to_string(),
        post_id: resolve_post_id(map, &url),
        url,
        created_at,
        pending: rec.pending,
    })
}

/// 全量同步：流式读取 remark42 原生导出，重建 `comment_index`。
pub async fn full_sync(db: &Db, config: &Config) -> Result<SyncOutcome, String> {
    let (api, site, pass) = credentials(config).ok_or("评论系统未配置（COMMENTS_*）")?;
    let client = client(Duration::from_secs(900))?;
    let mut res = client
        .get(format!("{api}/api/v1/admin/export"))
        .query(&[("site", site.as_str()), ("mode", "stream")])
        .basic_auth("admin", Some(pass.as_str()))
        .send()
        .await
        .map_err(|e| format!("请求 remark42 导出失败: {e}"))?;
    let status = res.status();
    if !status.is_success() {
        let body = res.text().await.unwrap_or_default();
        let snippet: String = body.trim().chars().take(160).collect();
        return Err(format!(
            "remark42 导出返回 HTTP {}{}",
            status.as_u16(),
            if snippet.is_empty() {
                String::new()
            } else {
                format!(": {snippet}")
            }
        ));
    }

    let map = post_map(db).await;
    // 先建临时表；整个导出期间真正的 comment_index 不受影响。
    sqlx::raw_sql(
        "DROP TABLE IF EXISTS comment_index_stage;
         CREATE TABLE comment_index_stage (
           id         TEXT PRIMARY KEY,
           url        TEXT NOT NULL,
           post_id    INTEGER,
           created_at TEXT NOT NULL,
           pending    INTEGER NOT NULL DEFAULT 0
         );",
    )
    .execute(db)
    .await
    .map_err(|e| format!("创建评论索引临时表失败: {e}"))?;

    let mut buffer: Vec<u8> = Vec::new();
    let mut batch: Vec<RowData> = Vec::new();
    let mut max_ms: Option<i64> = None;
    let mut total = 0usize;
    let mut pending = 0usize;

    // 处理一行（含可能跨 chunk 的半行由外层拼好）
    async fn consume(
        db: &Db,
        line: &[u8],
        map: &HashMap<String, i64>,
        batch: &mut Vec<RowData>,
        max_ms: &mut Option<i64>,
        total: &mut usize,
        pending: &mut usize,
    ) -> Result<(), String> {
        if line.iter().all(|b| b.is_ascii_whitespace()) {
            return Ok(());
        }
        let rec: Record =
            serde_json::from_slice(line).map_err(|e| format!("解析 remark42 导出记录失败: {e}"))?;
        if let Some(row) = record_row(&rec, map, max_ms) {
            if row.pending {
                *pending += 1;
            }
            *total += 1;
            batch.push(row);
            if batch.len() >= INSERT_BATCH {
                flush_stage(db, batch).await?;
            }
        }
        Ok(())
    }

    loop {
        let chunk = res
            .chunk()
            .await
            .map_err(|e| format!("读取 remark42 导出流失败: {e}"))?;
        let Some(chunk) = chunk else { break };
        buffer.extend_from_slice(&chunk);
        // 逐行消费；records 是 JSON 行（内部换行已转义），按 \n 切分安全。
        while let Some(pos) = buffer.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = buffer.drain(..=pos).collect();
            consume(
                db,
                &line[..line.len().saturating_sub(1)],
                &map,
                &mut batch,
                &mut max_ms,
                &mut total,
                &mut pending,
            )
            .await?;
        }
    }
    if !buffer.is_empty() {
        consume(
            db,
            &buffer,
            &map,
            &mut batch,
            &mut max_ms,
            &mut total,
            &mut pending,
        )
        .await?;
    }
    flush_stage(db, &mut batch).await?;

    // 换表：全部在一个短事务里完成（WAL 下读者看到旧快照，直到 commit）。
    let swap = async {
        let mut tx = db.begin().await.map_err(|e| format!("开始换表事务失败: {e}"))?;
        sqlx::raw_sql(
            "DROP TABLE IF EXISTS comment_index_old;
             ALTER TABLE comment_index RENAME TO comment_index_old;
             ALTER TABLE comment_index_stage RENAME TO comment_index;
             DROP TABLE comment_index_old;",
        )
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("评论索引换表失败: {e}"))?;
        sqlx::raw_sql(
            "CREATE INDEX IF NOT EXISTS idx_comment_index_created ON comment_index(created_at);
             CREATE INDEX IF NOT EXISTS idx_comment_index_post ON comment_index(post_id);
             CREATE INDEX IF NOT EXISTS idx_comment_index_pending_created
               ON comment_index(pending, created_at);",
        )
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("重建评论索引索引失败: {e}"))?;
        tx.commit()
            .await
            .map_err(|e| format!("提交评论索引换表失败: {e}"))
    };
    if let Err(e) = swap.await {
        // 换表失败时临时表可能还在；清理掉，保留旧索引。
        let _ = sqlx::raw_sql("DROP TABLE IF EXISTS comment_index_stage")
            .execute(db)
            .await;
        return Err(e);
    }

    let now = Utc::now().timestamp();
    set_setting(db, KEY_CURSOR, &max_ms.unwrap_or(0).to_string()).await;
    set_setting(db, KEY_FULL_AT, &now.to_string()).await;
    set_setting(db, KEY_LAST_AT, &now.to_string()).await;
    set_setting(db, KEY_ERROR, "").await;
    Ok(SyncOutcome {
        mode: "full",
        comments: total,
        pending,
    })
}

/// 批量写入临时表（事务按批提交，避免长时间持有写锁）。
async fn flush_stage(db: &Db, batch: &mut Vec<RowData>) -> Result<(), String> {
    if batch.is_empty() {
        return Ok(());
    }
    let mut tx = db
        .begin()
        .await
        .map_err(|e| format!("开始评论索引入库事务失败: {e}"))?;
    for r in batch.iter() {
        sqlx::query(
            "INSERT OR REPLACE INTO comment_index_stage
               (id, url, post_id, created_at, pending)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&r.id)
        .bind(&r.url)
        .bind(r.post_id)
        .bind(&r.created_at)
        .bind(if r.pending { 1_i64 } else { 0_i64 })
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("写入评论索引临时表失败: {e}"))?;
    }
    tx.commit()
        .await
        .map_err(|e| format!("提交评论索引临时表失败: {e}"))?;
    batch.clear();
    Ok(())
}

/// 增量同步：拉 `since` 之后的新评论。返回 `Ok(None)` 表示可能溢出了 1000 条上限，
/// 调用方应改为全量同步。
pub async fn incremental_sync(
    db: &Db,
    config: &Config,
    cursor_ms: i64,
) -> Result<Option<SyncOutcome>, String> {
    let (api, site, pass) = credentials(config).ok_or("评论系统未配置（COMMENTS_*）")?;
    let client = client(Duration::from_secs(15))?;
    // since 是毫秒时间戳、严格大于；减 1ms 把边界评论也带上（upsert 幂等）。
    let since = if cursor_ms > 0 {
        cursor_ms.saturating_sub(1)
    } else {
        0
    };
    let since_str = since.to_string();
    let res = client
        .get(format!("{api}/api/v1/last/{LAST_LIMIT}"))
        .query(&[("site", site.as_str()), ("since", since_str.as_str())])
        .basic_auth("admin", Some(pass.as_str()))
        .send()
        .await
        .map_err(|e| format!("请求 remark42 最近评论失败: {e}"))?;
    let status = res.status();
    if !status.is_success() {
        let body = res.text().await.unwrap_or_default();
        let snippet: String = body.trim().chars().take(160).collect();
        return Err(format!(
            "remark42 最近评论返回 HTTP {}{}",
            status.as_u16(),
            if snippet.is_empty() {
                String::new()
            } else {
                format!(": {snippet}")
            }
        ));
    }
    let body = res
        .text()
        .await
        .map_err(|e| format!("读取 remark42 最近评论失败: {e}"))?;
    let records: Vec<Record> = serde_json::from_str(&body)
        .map_err(|e| format!("解析 remark42 最近评论失败: {e}"))?;
    if records.len() as u32 >= LAST_LIMIT {
        // 满页：无法确认是否还有更早的新评论；退回全量，保证不丢。
        return Ok(None);
    }

    let map = post_map(db).await;
    let mut max_ms: Option<i64> = None;
    let mut rows: Vec<RowData> = Vec::new();
    let mut pending = 0usize;
    for rec in &records {
        if let Some(row) = record_row(rec, &map, &mut max_ms) {
            if row.pending {
                pending += 1;
            }
            rows.push(row);
        }
    }
    let mut tx = db
        .begin()
        .await
        .map_err(|e| format!("开始评论索引增量事务失败: {e}"))?;
    for r in &rows {
        sqlx::query(
            "INSERT INTO comment_index(id, url, post_id, created_at, pending)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
               url = excluded.url,
               post_id = excluded.post_id,
               created_at = excluded.created_at,
               pending = excluded.pending",
        )
        .bind(&r.id)
        .bind(&r.url)
        .bind(r.post_id)
        .bind(&r.created_at)
        .bind(if r.pending { 1_i64 } else { 0_i64 })
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("写入评论索引失败: {e}"))?;
    }
    tx.commit()
        .await
        .map_err(|e| format!("提交评论索引增量事务失败: {e}"))?;

    if let Some(ms) = max_ms {
        set_setting(db, KEY_CURSOR, &ms.to_string()).await;
    }
    set_setting(db, KEY_LAST_AT, &Utc::now().timestamp().to_string()).await;
    set_setting(db, KEY_ERROR, "").await;
    Ok(Some(SyncOutcome {
        mode: "incremental",
        comments: rows.len(),
        pending,
    }))
}

/// 同步一次：决定全量还是增量，并记录失败原因（不向外抛给定时任务）。
pub async fn sync_once(db: &Db, config: &Config) -> Result<SyncOutcome, String> {
    let result = sync_once_inner(db, config).await;
    if let Err(e) = &result {
        set_setting(db, KEY_ERROR, e).await;
    }
    result
}

async fn sync_once_inner(db: &Db, config: &Config) -> Result<SyncOutcome, String> {
    let _ = credentials(config).ok_or("评论系统未配置（COMMENTS_*）")?;
    let now = Utc::now().timestamp();
    let cursor = get_i64(db, KEY_CURSOR).await;
    let last_full = get_i64(db, KEY_FULL_AT).await.unwrap_or(0);
    let need_full =
        cursor.is_none() || last_full == 0 || now.saturating_sub(last_full) >= FULL_SYNC_INTERVAL_SECS;
    if need_full {
        return full_sync(db, config).await;
    }
    match incremental_sync(db, config, cursor.unwrap_or(0)).await? {
        Some(outcome) => Ok(outcome),
        None => full_sync(db, config).await,
    }
}

/// 启动后台同步任务（默认 300 秒一次；`comments_sync_interval_secs == 0` 或未配置评论时不动）。
pub fn spawn_sync(config: std::sync::Arc<Config>, db: Db) {
    if config.comments_sync_interval_secs == 0 || credentials(&config).is_none() {
        return;
    }
    let interval_secs = config.comments_sync_interval_secs.max(30);
    // 用独立线程 + 独立 runtime 承载同步任务：避免把 `&Config` / `&Db` 的借用
    // 生命周期塞进主 runtime 的 Send 检查（rustc 对 async fn 跨 await 的引用会报
    // "implementation of Send is not general enough"）。同步本身 I/O 密集，无碍。
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let rt = match rt {
            Ok(rt) => rt,
            Err(e) => {
                tracing::warn!("无法启动评论索引同步线程: {e}");
                return;
            }
        };
        rt.block_on(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));
            loop {
                ticker.tick().await;
                match sync_once(&db, &config).await {
                    Ok(o) => tracing::info!(
                        "评论索引同步完成: mode={} comments={} pending={}",
                        o.mode,
                        o.comments,
                        o.pending
                    ),
                    Err(e) => tracing::warn!("评论索引同步失败（下轮重试）: {e}"),
                }
            }
        });
    });
}

// ---------- 仪表盘查询 ----------

/// 已发布评论总数（pending=0）。
pub async fn total_approved(db: &Db) -> i64 {
    sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM comment_index WHERE pending = 0")
        .fetch_one(db)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!("读取评论总数失败: {e}");
            0
        })
}

/// 按站点时区自然日分组统计已发布评论（与阅读/点赞趋势同口径）。
/// 返回 `(date, count)`；`from`/`to` 为站点时区日期，非法日期视为不设限。
pub async fn daily_approved(
    db: &Db,
    from: Option<&str>,
    to: Option<&str>,
    tz: &Tz,
) -> Vec<(String, i64)> {
    let (lower, upper) = timezone::local_day_utc_bounds(from, to, tz);
    let mut sql = String::from("SELECT created_at FROM comment_index WHERE pending = 0");
    let mut binds: Vec<String> = Vec::new();
    if let Some(l) = lower {
        sql.push_str(" AND created_at >= ?");
        binds.push(l);
    }
    if let Some(u) = upper {
        sql.push_str(" AND created_at < ?");
        binds.push(u);
    }
    sql.push_str(" ORDER BY created_at");
    let mut q = sqlx::query_as::<_, (String,)>(&sql);
    for b in &binds {
        q = q.bind(b);
    }
    let rows = match q.fetch_all(db).await {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("读取评论趋势失败: {e}");
            return Vec::new();
        }
    };
    let mut by_day: Vec<(String, i64)> = Vec::new();
    for (raw,) in rows {
        let parsed = chrono::NaiveDateTime::parse_from_str(
            raw.trim_end_matches('Z'),
            "%Y-%m-%dT%H:%M:%S",
        );
        let Ok(ndt) = parsed else { continue };
        let utc_dt = DateTime::<Utc>::from_naive_utc_and_offset(ndt, Utc);
        let day = utc_dt.with_timezone(tz).format("%Y-%m-%d").to_string();
        match by_day.last_mut() {
            Some((d, c)) if *d == day => *c += 1,
            _ => by_day.push((day, 1)),
        }
    }
    by_day
}

/// 批量取文章评论数：`post.id -> 已发布评论数`（缺失按 0）。
pub async fn counts_for_posts(db: &Db, ids: &[i64]) -> HashMap<i64, i64> {
    let mut out: HashMap<i64, i64> = ids.iter().map(|id| (*id, 0)).collect();
    if ids.is_empty() {
        return out;
    }
    let placeholders = std::iter::repeat_n("?", ids.len())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT post_id, COUNT(*) FROM comment_index
         WHERE pending = 0 AND post_id IN ({placeholders})
         GROUP BY post_id"
    );
    let mut q = sqlx::query_as::<_, (i64, i64)>(&sql);
    for id in ids {
        q = q.bind(id);
    }
    match q.fetch_all(db).await {
        Ok(rows) => {
            for (id, count) in rows {
                out.insert(id, count);
            }
        }
        Err(e) => tracing::warn!("读取文章评论数失败: {e}"),
    }
    out
}

/// 按评论数排行：已发布文章、按已发布评论数降序（并列按 post.id 升序）。
pub async fn top_posts(db: &Db, limit: i64) -> Vec<(Post, i64)> {
    let rows: Vec<(i64, i64)> = match sqlx::query_as(
        "SELECT p.id, COUNT(*) AS c
         FROM comment_index ci JOIN posts p ON p.id = ci.post_id
         WHERE ci.pending = 0 AND p.status = 'published' AND p.post_type = 'post'
         GROUP BY p.id
         ORDER BY c DESC, p.id ASC
         LIMIT ?",
    )
    .bind(limit)
    .fetch_all(db)
    .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("读取评论排行失败: {e}");
            return Vec::new();
        }
    };
    let mut out = Vec::with_capacity(rows.len());
    for (id, count) in rows {
        if let Ok(Some(post)) = posts::get_post(db, id).await {
            out.push((post, count));
        }
    }
    out
}

/// 审核页批准后同步本地索引（新评论可能尚未进入索引，提交后会由下一轮同步补上）。
pub async fn mark_approved(db: &Db, id: &str) {
    if let Err(e) = sqlx::query("UPDATE comment_index SET pending = 0 WHERE id = ?")
        .bind(id)
        .execute(db)
        .await
    {
        tracing::warn!("更新本地评论索引失败: {e}");
    }
}

/// 审核页删除后从本地索引移除。
pub async fn remove_comment(db: &Db, id: &str) {
    if let Err(e) = sqlx::query("DELETE FROM comment_index WHERE id = ?")
        .bind(id)
        .execute(db)
        .await
    {
        tracing::warn!("移除本地评论索引失败: {e}");
    }
}
