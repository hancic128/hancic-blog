use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use std::path::Path;
use std::str::FromStr;
use uuid::Uuid;

pub type Db = SqlitePool;

const MIGRATION_001: &str = include_str!("../migrations/001_init.sql");

/// 专栏表（幂等，重复执行无副作用）。
const MIGRATION_002: &str = r#"
CREATE TABLE IF NOT EXISTS columns (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  slug       TEXT NOT NULL UNIQUE,
  name       TEXT NOT NULL,
  sort_order INTEGER NOT NULL DEFAULT 0
);
"#;

/// 徒步轨迹表（幂等，重复执行无副作用）。
///
/// 存元数据与统计：GPX 原文件与完整坐标 JSON 落在运行时 `data/trails/`（gitignore），
/// `simplified` 为抽稀后坐标 JSON `[[lat,lon],...]`（总览地图直接嵌入，不读文件）。
/// `sha256` 为 GPX 文件内容哈希（上传去重用，由 `ensure_trail_sha256` 补齐）。
const MIGRATION_003: &str = r#"
CREATE TABLE IF NOT EXISTS trails (
  id                INTEGER PRIMARY KEY AUTOINCREMENT,
  name              TEXT NOT NULL,
  description       TEXT NOT NULL DEFAULT '',
  file_path         TEXT NOT NULL,
  started_at        TEXT,
  distance_m        REAL,
  elevation_gain_m  REAL,
  elevation_loss_m  REAL,
  moving_seconds    INTEGER,
  avg_speed_kmh     REAL,
  max_elevation_m   REAL,
  min_elevation_m   REAL,
  start_lat         REAL,
  start_lon         REAL,
  end_lat           REAL,
  end_lon           REAL,
  simplified        TEXT NOT NULL DEFAULT '[]',
  point_count       INTEGER NOT NULL DEFAULT 0,
  created_at        TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now')),
  updated_at        TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);
"#;

/// 邮件订阅表（幂等，重复执行无副作用）。
///
/// - `subscribers`：订阅者（双重确认，`pending` → `active`，退订置 `unsubscribed`）。
///   `scope` 形如 `all` / `category:{slug}` / `column:{slug}`；同一邮箱 + 范围唯一。
///   `token` 为确认令牌，`unsubscribe_token` 为退订令牌（随机 hex，均唯一）。
/// - `subscriber_deliveries`：发文通知发送记录（sent / failed），用于后台查看与
///   每日发送上限计数；不设外键，删除订阅者后仍保留历史记录（冗余存 `email`）。
const MIGRATION_004: &str = r#"
CREATE TABLE IF NOT EXISTS subscribers (
  id                INTEGER PRIMARY KEY AUTOINCREMENT,
  email             TEXT NOT NULL,
  scope             TEXT NOT NULL DEFAULT 'all',
  status            TEXT NOT NULL DEFAULT 'pending',
  token             TEXT NOT NULL UNIQUE,
  unsubscribe_token TEXT NOT NULL UNIQUE,
  created_at        TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now')),
  confirmed_at      TEXT,
  unsubscribed_at   TEXT,
  UNIQUE(email, scope)
);

CREATE TABLE IF NOT EXISTS subscriber_deliveries (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  subscriber_id INTEGER NOT NULL,
  post_id       INTEGER NOT NULL,
  email         TEXT NOT NULL,
  status        TEXT NOT NULL,
  error         TEXT NOT NULL DEFAULT '',
  created_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);

CREATE INDEX IF NOT EXISTS idx_subscribers_scope_status ON subscribers(scope, status);
CREATE INDEX IF NOT EXISTS idx_subscriber_deliveries_post ON subscriber_deliveries(post_id);
CREATE INDEX IF NOT EXISTS idx_subscriber_deliveries_created ON subscriber_deliveries(created_at);
"#;

pub async fn init(data_dir: &Path) -> Result<Db, sqlx::Error> {
    std::fs::create_dir_all(data_dir).map_err(|e| sqlx::Error::Configuration(Box::new(e)))?;
    let db_path = data_dir.join("hancic.db");
    let opts = SqliteConnectOptions::from_str(&format!("sqlite://{}", db_path.display()))?
        .create_if_missing(true)
        .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
        .busy_timeout(std::time::Duration::from_secs(5))
        .foreign_keys(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(10)
        .connect_with(opts)
        .await?;
    sqlx::raw_sql(MIGRATION_001).execute(&pool).await?;
    sqlx::raw_sql(MIGRATION_002).execute(&pool).await?;
    sqlx::raw_sql(MIGRATION_003).execute(&pool).await?;
    sqlx::raw_sql(MIGRATION_004).execute(&pool).await?;
    ensure_post_uuid(&pool).await?;
    ensure_column_id(&pool).await?;
    ensure_column_sort(&pool).await?;
    ensure_column_description(&pool).await?;
    ensure_trail_sha256(&pool).await?;
    ensure_subscriber_confirm_group(&pool).await?;
    ensure_like_schema(&pool).await?;
    ensure_page_view_source(&pool).await?;
    ensure_analytics_schema(&pool).await?;
    ensure_traffic_schema(&pool).await?;
    ensure_comment_index_schema(&pool).await?;
    seed_default_settings(&pool).await?;
    Ok(pool)
}

/// 评论本地索引（仪表盘统计用）：从 remark42 导出同步的评论最小字段。
/// 索引是派生数据，可由同步任务重建；不存评论正文，也不替代 remark42。
/// - created_at 统一存 UTC 秒级 `YYYY-MM-DDTHH:MM:SSZ`（与站内日期范围边界可直接比较）
/// - pending=1 表示待审；仪表盘/排行只统计 pending=0
/// - post_id 由线程 URL 解析并缓存；映射不到（如文章已删）时为 NULL，仍计入总数/趋势
async fn ensure_comment_index_schema(pool: &Db) -> Result<(), sqlx::Error> {
    sqlx::raw_sql(
        "CREATE TABLE IF NOT EXISTS comment_index (
           id         TEXT PRIMARY KEY,
           url        TEXT NOT NULL,
           post_id    INTEGER,
           created_at TEXT NOT NULL,
           pending    INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX IF NOT EXISTS idx_comment_index_created ON comment_index(created_at);
         CREATE INDEX IF NOT EXISTS idx_comment_index_post ON comment_index(post_id);
         CREATE INDEX IF NOT EXISTS idx_comment_index_pending_created
           ON comment_index(pending, created_at);",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// trails 表加 `sha256` 列（幂等：GPX 文件内容哈希，上传去重用）。
/// 附部分唯一索引：既有旧行（NULL）不受影响，新行同哈希拒绝。
async fn ensure_trail_sha256(pool: &Db) -> Result<(), sqlx::Error> {
    let has: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM pragma_table_info('trails') WHERE name = 'sha256'")
            .fetch_one(pool)
            .await?;
    if has.0 == 0 {
        sqlx::raw_sql("ALTER TABLE trails ADD COLUMN sha256 TEXT")
            .execute(pool)
            .await?;
    }
    sqlx::raw_sql(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_trails_sha256 \
         ON trails(sha256) WHERE sha256 IS NOT NULL",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// subscribers 表加 `confirm_group` 列（幂等：多选范围一次提交共用一个确认令牌，
/// 旧行默认空串，仍按各自的 `token` 确认）。
async fn ensure_subscriber_confirm_group(pool: &Db) -> Result<(), sqlx::Error> {
    let has: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM pragma_table_info('subscribers') WHERE name = 'confirm_group'",
    )
    .fetch_one(pool)
    .await?;
    if has.0 == 0 {
        sqlx::raw_sql("ALTER TABLE subscribers ADD COLUMN confirm_group TEXT NOT NULL DEFAULT ''")
            .execute(pool)
            .await?;
    }
    sqlx::raw_sql(
        "CREATE INDEX IF NOT EXISTS idx_subscribers_confirm_group ON subscribers(confirm_group)",
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// columns 表加 `description` 列（幂等：专栏卡片总览页展示用）。
async fn ensure_column_description(pool: &Db) -> Result<(), sqlx::Error> {
    let has: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM pragma_table_info('columns') WHERE name = 'description'",
    )
    .fetch_one(pool)
    .await?;
    if has.0 == 0 {
        sqlx::raw_sql("ALTER TABLE columns ADD COLUMN description TEXT NOT NULL DEFAULT ''")
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// posts 表加 `uuid`（幂等：旧库补列，历史文章自动回填随机 UUID，并建唯一索引）。
async fn ensure_post_uuid(pool: &Db) -> Result<(), sqlx::Error> {
    let has: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM pragma_table_info('posts') WHERE name = 'uuid'")
            .fetch_one(pool)
            .await?;
    if has.0 == 0 {
        sqlx::raw_sql("ALTER TABLE posts ADD COLUMN uuid TEXT")
            .execute(pool)
            .await?;
    }
    let ids: Vec<(i64,)> = sqlx::query_as("SELECT id FROM posts WHERE uuid IS NULL OR uuid = ''")
        .fetch_all(pool)
        .await?;
    for (id,) in ids {
        sqlx::query("UPDATE posts SET uuid = ? WHERE id = ?")
            .bind(Uuid::new_v4().to_string())
            .bind(id)
            .execute(pool)
            .await?;
    }
    sqlx::raw_sql("CREATE UNIQUE INDEX IF NOT EXISTS idx_posts_uuid ON posts(uuid)")
        .execute(pool)
        .await?;
    Ok(())
}

/// posts 表加 `column_id`（幂等：已有列则跳过；SQLite ADD COLUMN 支持带
/// REFERENCES 的 NULL 列，删除专栏时关联文章自动置空）。
async fn ensure_column_id(pool: &Db) -> Result<(), sqlx::Error> {
    let has: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM pragma_table_info('posts') WHERE name = 'column_id'")
            .fetch_one(pool)
            .await?;
    if has.0 == 0 {
        sqlx::raw_sql(
            "ALTER TABLE posts ADD COLUMN column_id INTEGER REFERENCES columns(id) ON DELETE SET NULL",
        )
        .execute(pool)
        .await?;
    }
    Ok(())
}

/// posts 表加 `column_sort`（幂等：专栏内文章自定义顺序，0=未手动排序）。
async fn ensure_column_sort(pool: &Db) -> Result<(), sqlx::Error> {
    let has: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM pragma_table_info('posts') WHERE name = 'column_sort'",
    )
    .fetch_one(pool)
    .await?;
    if has.0 == 0 {
        sqlx::raw_sql("ALTER TABLE posts ADD COLUMN column_sort INTEGER NOT NULL DEFAULT 0")
            .execute(pool)
            .await?;
    }
    Ok(())
}

async fn ensure_like_schema(pool: &Db) -> Result<(), sqlx::Error> {
    sqlx::raw_sql(
        r#"
CREATE TABLE IF NOT EXISTS content_likes (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  content_type TEXT NOT NULL,
  content_id INTEGER NOT NULL,
  visitor_id TEXT NOT NULL,
  ip_hash TEXT NOT NULL DEFAULT '',
  ua_hash TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now')),
  updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now')),
  UNIQUE(content_type, content_id, visitor_id)
);
CREATE INDEX IF NOT EXISTS idx_content_likes_target ON content_likes(content_type, content_id);
"#,
    )
    .execute(pool)
    .await?;

    let has_post_like: (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM pragma_table_info('posts') WHERE name = 'like_count'")
            .fetch_one(pool)
            .await?;
    if has_post_like.0 == 0 {
        sqlx::raw_sql("ALTER TABLE posts ADD COLUMN like_count INTEGER NOT NULL DEFAULT 0")
            .execute(pool)
            .await?;
    }

    let has_moment_like: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM pragma_table_info('moments') WHERE name = 'like_count'",
    )
    .fetch_one(pool)
    .await?;
    if has_moment_like.0 == 0 {
        sqlx::raw_sql("ALTER TABLE moments ADD COLUMN like_count INTEGER NOT NULL DEFAULT 0")
            .execute(pool)
            .await?;
    }

    // 迁移历史点赞数据到 content_likes（幂等：检测迁移标记记录，存在则跳过）
    let migrated: Option<(i64,)> = sqlx::query_as(
        "SELECT COUNT(*) FROM content_likes WHERE visitor_id LIKE 'migrated-%' LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;
    if migrated.is_none() {
        // 迁移文章历史点赞
        sqlx::raw_sql(
            "INSERT INTO content_likes (content_type, content_id, visitor_id, ip_hash, ua_hash, created_at)
             SELECT 'post', id, 'migrated-' || id, '', '', datetime('now')
             FROM posts WHERE like_count > 0",
        )
        .execute(pool)
        .await?;
        // 迁移说说历史点赞
        sqlx::raw_sql(
            "INSERT INTO content_likes (content_type, content_id, visitor_id, ip_hash, ua_hash, created_at)
             SELECT 'moment', id, 'migrated-' || id, '', '', datetime('now')
             FROM moments WHERE like_count > 0",
        )
        .execute(pool)
        .await?;
    }

    Ok(())
}

/// page_views 表加 `source` 列（幂等：旧库补列，跳转来源分类，历史数据置 'other'）。
async fn ensure_page_view_source(pool: &Db) -> Result<(), sqlx::Error> {
    let has: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM pragma_table_info('page_views') WHERE name = 'source'",
    )
    .fetch_one(pool)
    .await?;
    if has.0 == 0 {
        sqlx::raw_sql("ALTER TABLE page_views ADD COLUMN source TEXT NOT NULL DEFAULT 'other'")
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// page_views 表加访问分析维度列（幂等：旧库逐列补齐）。
///
/// 新增列：
/// - `device` / `browser` / `os`：UA 解析结果（见 `services::ua`）
/// - `ref_domain` / `ref_path`：Referer 域名与路径（见 `services::referer`）
/// - `search_query`：搜索引擎关键词
/// - `visitor_id`：访客指纹（IP+UA 哈希），用于独立访客数与新老访客判定
///
/// 历史数据回填：`page_views` 早已存了 `ua` / `referer` / `ip`，故这些维度
/// 可从既有列重新解析出来——升级后**旧流量也有完整分析**，而非从升级那一刻
/// 起才有数据。回填按 id 升序分批处理，避免一次性载入全表占满内存。
async fn ensure_analytics_schema(pool: &Db) -> Result<(), sqlx::Error> {
    for (name, ddl) in [
        (
            "device",
            "ALTER TABLE page_views ADD COLUMN device TEXT NOT NULL DEFAULT ''",
        ),
        (
            "browser",
            "ALTER TABLE page_views ADD COLUMN browser TEXT NOT NULL DEFAULT ''",
        ),
        (
            "os",
            "ALTER TABLE page_views ADD COLUMN os TEXT NOT NULL DEFAULT ''",
        ),
        (
            "ref_domain",
            "ALTER TABLE page_views ADD COLUMN ref_domain TEXT NOT NULL DEFAULT ''",
        ),
        (
            "ref_path",
            "ALTER TABLE page_views ADD COLUMN ref_path TEXT NOT NULL DEFAULT ''",
        ),
        (
            "search_query",
            "ALTER TABLE page_views ADD COLUMN search_query TEXT NOT NULL DEFAULT ''",
        ),
        (
            "visitor_id",
            "ALTER TABLE page_views ADD COLUMN visitor_id TEXT NOT NULL DEFAULT ''",
        ),
    ] {
        let has: (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM pragma_table_info('page_views') WHERE name = ?")
                .bind(name)
                .fetch_one(pool)
                .await?;
        if has.0 == 0 {
            sqlx::raw_sql(ddl).execute(pool).await?;
        }
    }

    sqlx::raw_sql(
        "CREATE INDEX IF NOT EXISTS idx_page_views_device ON page_views(device);
         CREATE INDEX IF NOT EXISTS idx_page_views_visitor ON page_views(visitor_id);
         CREATE INDEX IF NOT EXISTS idx_page_views_ref_domain ON page_views(ref_domain);",
    )
    .execute(pool)
    .await?;

    backfill_analytics_rows(pool).await
}

/// 回填历史 `page_views` 的分析维度。
///
/// 只处理「维度仍为空」的行：写入路径已解析过的新行不重复计算。
async fn backfill_analytics_rows(pool: &Db) -> Result<(), sqlx::Error> {
    const BATCH: i64 = 500;
    loop {
        // 取一批待回填行（device 为空）；LIMIT 内按 id 升序保证推进
        let rows: Vec<(i64, String, String, String)> = sqlx::query_as(
            "SELECT id, ua, referer, ip FROM page_views
             WHERE device = '' ORDER BY id ASC LIMIT ?",
        )
        .bind(BATCH)
        .fetch_all(pool)
        .await?;
        if rows.is_empty() {
            break;
        }
        // 整批放进一个事务（逐条提交在 WAL 模式下意味着每条一次 fsync）
        let mut tx = pool.begin().await?;
        for (id, ua, referer, ip) in &rows {
            let info = crate::services::ua::parse(ua);
            let r = crate::services::referer::parse(referer);
            let visitor = visitor_fingerprint(ip, ua);
            sqlx::query(
                "UPDATE page_views
                 SET device = ?, browser = ?, os = ?, ref_domain = ?, ref_path = ?,
                     search_query = ?, visitor_id = ?
                 WHERE id = ?",
            )
            .bind(info.device_type.as_str())
            .bind(&info.browser)
            .bind(&info.os)
            .bind(&r.domain)
            .bind(&r.path)
            .bind(&r.search_query)
            .bind(&visitor)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        // 本批已全部置为非空，下一轮查询条件 `device = ''` 不再命中这批；
        // 若返回行数小于 BATCH 说明剩余不足一批，下一轮自然返回空并退出。
    }
    Ok(())
}

/// 流量分桶相关 schema（幂等）。
///
/// 新增：
/// - `page_views.bucket`：访问分桶（`human` / `ai_user` / `unknown` /
///   `search` / `ai_crawler` / `seo_tool` / `scanner` / `fake` / `bot_other`）；
/// - `posts.bot_views`：爬虫访问累计，与 `posts.views`（真人阅读）分开；
/// - `bot_ua_rules`：已确认的机器人 UA 规则（人工登记 / 自动识别）。
///
/// 升级后跑四件事：
/// 1. **回填分桶**：历史访问按新口径重新分桶（旧库里的 `device='bot'` 会被
///    纠正——例如 `Claude-User` 过去被当成爬虫，其实是真人）；
/// 2. **应用 UA 规则**：把 `bot_ua_rules` 里登记过的 UA 改判为机器人；
/// 3. **识别伪装车队**（每天一次）：只自动标记「本身就不像真人浏览器」的候选；
/// 4. **一次性重算 `posts.views`**：老库里 `posts.views` 是「所有访问数」，
///    爬虫全被计入了文章标题旁的「阅读 N」。这里按新口径重算一次，
///    并把爬虫量单独记到 `posts.bot_views`。
async fn ensure_traffic_schema(pool: &Db) -> Result<(), sqlx::Error> {
    for (table, name, ddl) in [
        (
            "page_views",
            "bucket",
            "ALTER TABLE page_views ADD COLUMN bucket TEXT NOT NULL DEFAULT ''",
        ),
        (
            "posts",
            "bot_views",
            "ALTER TABLE posts ADD COLUMN bot_views INTEGER NOT NULL DEFAULT 0",
        ),
    ] {
        let has: (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM pragma_table_info(?) WHERE name = ?")
                .bind(table)
                .bind(name)
                .fetch_one(pool)
                .await?;
        if has.0 == 0 {
            sqlx::raw_sql(ddl).execute(pool).await?;
        }
    }

    sqlx::raw_sql(
        "CREATE TABLE IF NOT EXISTS bot_ua_rules (
           ua         TEXT PRIMARY KEY,
           reason     TEXT NOT NULL DEFAULT '',
           source     TEXT NOT NULL DEFAULT 'manual',
           created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
         );
         CREATE INDEX IF NOT EXISTS idx_page_views_bucket ON page_views(bucket);
         CREATE INDEX IF NOT EXISTS idx_page_views_ua ON page_views(ua);",
    )
    .execute(pool)
    .await?;

    // 1) 回填分桶（所有历史行）
    backfill_bucket_rows(pool).await?;
    // 2) 应用已登记的 UA 规则（人工 / 自动识别的伪装车队）
    apply_bot_ua_rules(pool).await?;
    // 3) 识别伪装成浏览器的机器人车队（每天一次）
    detect_fake_fleets_daily(pool).await?;
    // 4) 一次性重算 posts.views（真人阅读）与 posts.bot_views（爬虫访问）
    recompute_post_views_once(pool).await?;
    Ok(())
}

/// 识别「伪装成浏览器」的机器人车队（每天最多自动跑一次）。
///
/// 只自动标记「本身就不像真人浏览器」的候选（结构特征缺失 / 版本早已过时），
/// 其余候选留给后台人工确认——避免把真实读者误判成机器人。
async fn detect_fake_fleets_daily(pool: &Db) -> Result<(), sqlx::Error> {
    let last: (Option<String>,) = sqlx::query_as("SELECT value FROM settings WHERE key = ?")
        .bind("traffic.fleet_scanned_at")
        .fetch_optional(pool)
        .await?
        .unwrap_or((None,));
    if let Some(at) = last.0.as_deref() {
        if let Ok(since) = chrono::NaiveDateTime::parse_from_str(at, "%Y-%m-%dT%H:%M:%SZ") {
            let elapsed = chrono::Utc::now().naive_utc() - since;
            if elapsed.num_hours() < 24 {
                return Ok(());
            }
        }
    }
    let candidates = crate::services::fleet::detect(pool)
        .await
        .map_err(|e| sqlx::Error::Protocol(format!("伪装车队识别失败: {e:?}")))?;
    for c in candidates {
        if c.implausible && !c.marked {
            let reason = format!(
                "自动识别：伪装浏览器 + {} 次 / {} 个 IP / {} 个国家 / 全天均匀访问",
                c.hits, c.ips, c.countries
            );
            crate::services::fleet::mark_as_bot_auto(pool, &c.ua, &reason)
                .await
                .map_err(|e| sqlx::Error::Protocol(format!("标记伪装车队失败: {e:?}")))?;
        }
    }
    sqlx::query("INSERT OR REPLACE INTO settings(key, value) VALUES (?, ?)")
        .bind("traffic.fleet_scanned_at")
        .bind(chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .execute(pool)
        .await?;
    Ok(())
}

/// 回填历史 `page_views` 的 `bucket` 列。
///
/// 按新口径重新分桶，并**纠正**旧库里被误判的 `device`：
/// 过去 `Claude-User` / `ChatGPT-User`（真人点了 AI 助手里的「打开原文」）
/// 会被算成爬虫，这里改判为 `ai_user`——它是真实阅读。
async fn backfill_bucket_rows(pool: &Db) -> Result<(), sqlx::Error> {
    const BATCH: i64 = 500;
    loop {
        let rows: Vec<(i64, String, String, String)> = sqlx::query_as(
            "SELECT id, ua, referer, ip FROM page_views
             WHERE bucket = '' ORDER BY id ASC LIMIT ?",
        )
        .bind(BATCH)
        .fetch_all(pool)
        .await?;
        if rows.is_empty() {
            break;
        }
        // 整批放进一个事务：WAL 模式下逐条提交意味着每条都 fsync 一次，
        // 几万条历史访问的升级会慢到分钟级。
        let mut tx = pool.begin().await?;
        for (id, ua, referer, ip) in &rows {
            let info = crate::services::ua::parse(ua);
            let r = crate::services::referer::parse(referer);
            let visitor = visitor_fingerprint(ip, ua);
            sqlx::query(
                "UPDATE page_views
                 SET bucket = ?, device = ?, browser = ?, os = ?, ref_domain = ?,
                     ref_path = ?, search_query = ?, visitor_id = ?
                 WHERE id = ?",
            )
            .bind(info.bucket.as_str())
            .bind(info.device_type.as_str())
            .bind(&info.browser)
            .bind(&info.os)
            .bind(&r.domain)
            .bind(&r.path)
            .bind(&r.search_query)
            .bind(&visitor)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        // 本批已全部置为非空，下一轮 `bucket = ''` 不再命中这批，自然退出。
    }
    Ok(())
}

/// 把 `bot_ua_rules` 里登记过的 UA 应用到历史访问行（改判为 `fake` 桶）。
async fn apply_bot_ua_rules(pool: &Db) -> Result<(), sqlx::Error> {
    let rules: Vec<String> = sqlx::query_scalar("SELECT ua FROM bot_ua_rules")
        .fetch_all(pool)
        .await?;
    for ua in rules {
        sqlx::query(
            "UPDATE page_views SET bucket = 'fake', device = 'bot'
             WHERE ua = ? AND bucket IN ('human','ai_user','unknown','')",
        )
        .bind(&ua)
        .execute(pool)
        .await?;
    }
    Ok(())
}

/// 一次性重算 `posts.views`（真人阅读）与 `posts.bot_views`（爬虫访问）。
///
/// 老库的 `posts.views` 是「所有访问数」——爬虫、扫描器、自家机器的互访
/// 全被计入文章标题旁的「阅读 N」。这里按新口径重算一次；用 settings 表
/// 打标记，保证只跑一次（之后由写入路径增量维护）。
async fn recompute_post_views_once(pool: &Db) -> Result<(), sqlx::Error> {
    let done: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM settings WHERE key = ?")
        .bind("traffic.views_recomputed")
        .fetch_one(pool)
        .await?;
    if done.0 > 0 {
        return Ok(());
    }
    let human = crate::services::ua::human_condition("pv");
    let bot = crate::services::ua::bot_condition("pv");
    sqlx::raw_sql(&format!(
        "UPDATE posts SET
            views = (SELECT COUNT(*) FROM page_views pv WHERE pv.post_id = posts.id AND {human}),
            bot_views = (SELECT COUNT(*) FROM page_views pv WHERE pv.post_id = posts.id AND {bot})"
    ))
    .execute(pool)
    .await?;
    sqlx::query("INSERT OR REPLACE INTO settings(key, value) VALUES (?, ?)")
        .bind("traffic.views_recomputed")
        .bind("1")
        .execute(pool)
        .await?;
    Ok(())
}

/// 访客指纹：IP + UA 的 SHA-256 哈希（截取 16 字节十六进制）。
///
/// 存哈希而非明文 IP：既能区分访客（算独立访客数），又不把原始 IP
/// 暴露在分析表里。同一访客换 UA 会被算作两个访客——这是有意的保守选择，
/// 避免用 UA 拼接做「跨设备合并」带来的误判。
pub fn visitor_fingerprint(ip: &str, ua: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(ip.trim().as_bytes());
    hasher.update(b"\n");
    hasher.update(ua.trim().as_bytes());
    let digest = hasher.finalize();
    digest[..16].iter().map(|b| format!("{b:02x}")).collect()
}

async fn seed_default_settings(pool: &Db) -> Result<(), sqlx::Error> {
    let defaults: &[(&str, &str)] = &[
        ("site_name", "我的博客"),
        ("site_desc", ""),
        (
            "site_nav",
            r#"[{"type":"home","label":"首页","url":"/"},{"type":"articles","label":"文章","url":"/archives"},{"type":"column","label":"专栏","url":"/columns"},{"type":"trail","label":"轨迹","url":"/trails"},{"type":"moments","label":"说说","url":"/moments"},{"type":"link","label":"关于","url":"/about"}]"#,
        ),
        ("site_social", r#"{}"#),
        ("active_theme", "default"),
        ("theme_mode", "auto"), // auto | light | dark
        ("timezone", "Asia/Shanghai"),
        // 页脚/友情链接/悬浮联系方式卡片（空默认，后台设置页填）
        ("footer_text", ""),
        ("friend_links", r#"[]"#),
        ("contact_enabled", "0"),
        ("contact_email", ""),
        // 站点 Logo / 社交图标（空默认，后台设置页填）
        ("site_logo", ""),
        ("social_logos", r#"{}"#),
        // 社交分享图 og:image（空默认 → 前台回退用站点 Logo）
        ("og_image", ""),
        // 前台日期展示格式：datetime = YYYY-MM-DD HH:MM（默认）/ date = 仅日期
        ("date_format", "datetime"),
        // 文章评论总开关（后台「站点设置」）：0 = 关闭（默认），1 = 开启
        ("comments_enabled", "0"),
        // 订阅（RSS / Atom）总开关（后台「订阅管理」）：1 = 开启（默认），0 = 关闭
        ("rss_enabled", "1"),
        // 邮件订阅总开关与推送服务配置（后台「订阅管理」）
        ("email_sub_enabled", "0"),
        ("email_provider", "aliyun_directmail"),
        ("email_access_key_id", ""),
        ("email_access_key_secret", ""),
        ("email_from", ""),
        ("email_from_name", ""),
        ("email_region", ""),
        ("email_endpoint", ""),
        ("email_daily_limit", "200"),
        // 腾讯云 SES 发信模板 ID（未开通自定义发送内容权限时用模板发送；留空走 Simple 直发）
        ("email_template_confirm", ""),
        ("email_template_notify", ""),
        ("email_template_test", ""),
    ];
    for (k, v) in defaults {
        sqlx::query("INSERT OR IGNORE INTO settings(key, value) VALUES (?, ?)")
            .bind(k)
            .bind(v)
            .execute(pool)
            .await?;
    }
    Ok(())
}
