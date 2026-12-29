//! 流量分桶（traffic bucket）集成测试。
//!
//! 覆盖这次统计口径修正的核心行为：
//! - **爬虫不再计入文章阅读数**（`posts.views`），改记到 `posts.bot_views`；
//! - **AI 代真人取页**（`ChatGPT-User` 等）算真实阅读——它是真人点的，
//!   与 `GPTBot`（机器自己抓）性质相反，必须分开；
//! - **自家机器互访**（忽略名单）既不是读者也不是爬虫，任何口径都不计入；
//! - 后台「仅真人 / 含爬虫」切换可用，REST API 同理。

mod common;
use chrono_tz::Tz;
use common::{login_admin, start_server, test_app};
use hancic::ipregion::Searcher;
use hancic::models::{PostStatus, PostType};
use hancic::services::stats::TrafficMode;
use hancic::services::{posts, settings, stats};

/// 桌面 Chrome UA（真人）。
const UA_HUMAN: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";
/// SEO 工具爬虫 UA。
const UA_SEO: &str = "Mozilla/5.0 (compatible; SemrushBot/7~bl; +http://www.semrush.com/bot.html)";
/// 搜索引擎爬虫 UA。
const UA_SEARCH: &str = "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)";
/// AI 助手代真人取页 UA（真人点了 ChatGPT 里的「打开原文」）。
const UA_AI_USER: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36; ChatGPT-User/1.0";
/// AI 训练爬虫 UA（机器自己抓）。
const UA_AI_CRAWLER: &str = "Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko); compatible; GPTBot/1.2; +https://openai.com/gptbot";

/// 造一篇已发布文章，返回 id。
async fn seed_post(pool: &hancic::db::Db, slug: &str) -> i64 {
    posts::create_post(
        pool,
        posts::NewPost {
            title: "分桶测试".into(),
            content_md: "正文".into(),
            excerpt: None,
            slug: Some(slug.into()),
            status: PostStatus::Published,
            post_type: PostType::Post,
            category_id: None,
            column_id: None,
            tags: vec![],
        },
    )
    .await
    .unwrap()
    .id
}

/// 记一次访问（走真实写入路径）。
async fn view(pool: &hancic::db::Db, post_id: i64, ip: &str, ua: &str, searcher: &Searcher) {
    stats::record_view(pool, post_id, ip, ua, "", searcher)
        .await
        .unwrap();
}

/// 读某篇文章的 `views` / `bot_views`。
async fn views_of(pool: &hancic::db::Db, post_id: i64) -> (i64, i64) {
    let row: (i64, i64) = sqlx::query_as("SELECT views, bot_views FROM posts WHERE id = ?")
        .bind(post_id)
        .fetch_one(pool)
        .await
        .unwrap();
    row
}

/// 读某篇文章的访问分桶（key → 次数）。
async fn buckets_of(pool: &hancic::db::Db, post_id: i64) -> Vec<(String, i64)> {
    sqlx::query_as::<_, (String, i64)>(
        "SELECT bucket, COUNT(*) FROM page_views WHERE post_id = ? GROUP BY bucket",
    )
    .bind(post_id)
    .fetch_all(pool)
    .await
    .unwrap()
}

/// 爬虫访问不计入文章阅读数，只进 `bot_views`。
#[tokio::test]
async fn bot_views_do_not_inflate_post_views() {
    let (_app, pool) = test_app("traffic-bot-views").await;
    let searcher = Searcher::new(&common::xdb_path()).unwrap();
    let post = seed_post(&pool, "traffic-bot").await;

    // 2 次真人 + 1 次 SEO 工具 + 1 次搜索引擎 + 1 次 AI 训练爬虫
    view(&pool, post, "1.1.1.1", UA_HUMAN, &searcher).await;
    view(&pool, post, "2.2.2.2", UA_HUMAN, &searcher).await;
    view(&pool, post, "3.3.3.3", UA_SEO, &searcher).await;
    view(&pool, post, "4.4.4.4", UA_SEARCH, &searcher).await;
    view(&pool, post, "5.5.5.5", UA_AI_CRAWLER, &searcher).await;

    let (views, bot_views) = views_of(&pool, post).await;
    assert_eq!(views, 2, "文章阅读数只应记真人：2");
    assert_eq!(bot_views, 3, "爬虫访问应单独记到 bot_views：3");

    // 分桶：三个机器人各归自己的桶
    let buckets = buckets_of(&pool, post).await;
    let get = |k: &str| {
        buckets
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, c)| *c)
            .unwrap_or(0)
    };
    assert_eq!(get("human"), 2);
    assert_eq!(get("seo_tool"), 1);
    assert_eq!(get("search"), 1);
    assert_eq!(get("ai_crawler"), 1);
}

/// AI 助手代真人取页是**真实阅读**，与机器自己抓的 AI 爬虫分开。
#[tokio::test]
async fn ai_user_agent_counts_as_real_reader() {
    let (_app, pool) = test_app("traffic-ai-user").await;
    let searcher = Searcher::new(&common::xdb_path()).unwrap();
    let post = seed_post(&pool, "traffic-ai-user").await;

    view(&pool, post, "1.1.1.1", UA_AI_USER, &searcher).await;
    view(&pool, post, "2.2.2.2", UA_AI_CRAWLER, &searcher).await;

    let (views, bot_views) = views_of(&pool, post).await;
    assert_eq!(views, 1, "ChatGPT-User 是真人点的，应计入阅读");
    assert_eq!(bot_views, 1, "GPTBot 是机器抓的，应算爬虫");

    let buckets = buckets_of(&pool, post).await;
    assert!(
        buckets.iter().any(|(k, c)| k == "ai_user" && *c == 1),
        "应归入 ai_user 桶: {buckets:?}"
    );
    assert!(
        buckets.iter().any(|(k, c)| k == "ai_crawler" && *c == 1),
        "应归入 ai_crawler 桶: {buckets:?}"
    );
}

/// 「仅真人 / 含爬虫」两种口径：默认只算真人，切开关后含机器人。
#[tokio::test]
async fn traffic_mode_switches_between_humans_and_bots() {
    let (_app, pool) = test_app("traffic-mode").await;
    let searcher = Searcher::new(&common::xdb_path()).unwrap();
    let post = seed_post(&pool, "traffic-mode").await;
    let tz = Tz::Asia__Shanghai;

    view(&pool, post, "1.1.1.1", UA_HUMAN, &searcher).await;
    view(&pool, post, "2.2.2.2", UA_HUMAN, &searcher).await;
    view(&pool, post, "3.3.3.3", UA_HUMAN, &searcher).await;
    view(&pool, post, "4.4.4.4", UA_SEO, &searcher).await;
    view(&pool, post, "5.5.5.5", UA_SEARCH, &searcher).await;

    let humans = stats::summary(&pool, None, None, &tz, TrafficMode::Human)
        .await
        .unwrap();
    assert_eq!(humans.total_views, 3, "仅真人口径应为 3");

    let all = stats::summary(&pool, None, None, &tz, TrafficMode::All)
        .await
        .unwrap();
    assert_eq!(all.total_views, 5, "含爬虫口径应为 5");

    // 分桶构成表：真人 + 各类机器人都在
    let buckets = stats::by_bucket(&pool, None, None, &tz).await.unwrap();
    let human = buckets.iter().find(|b| b.key == "human").unwrap();
    assert_eq!(human.count, 3);
    assert!(human.is_human, "human 桶应计入真人阅读");
    let seo = buckets.iter().find(|b| b.key == "seo_tool").unwrap();
    assert_eq!(seo.count, 1);
    assert!(!seo.is_human, "SEO 工具桶不应计入真人阅读");
}

/// 自家机器的互访：既不是读者也不是爬虫，任何口径都不计入。
#[tokio::test]
async fn ignored_ips_are_self_traffic_not_traffic() {
    let (_app, pool) = test_app("traffic-self").await;
    let searcher = Searcher::new(&common::xdb_path()).unwrap();
    let post = seed_post(&pool, "traffic-self").await;
    let tz = Tz::Asia__Shanghai;

    // 配置忽略名单后再访问
    settings::set(&pool, stats::IGNORE_IPS_KEY, "111.202.149.0/24")
        .await
        .unwrap();

    view(&pool, post, "1.1.1.1", UA_HUMAN, &searcher).await;
    view(&pool, post, "111.202.149.7", UA_HUMAN, &searcher).await;

    let (views, bot_views) = views_of(&pool, post).await;
    assert_eq!(views, 1, "自家机器的互访不计入阅读");
    assert_eq!(bot_views, 0, "自家机器的互访也不算爬虫");

    let buckets = buckets_of(&pool, post).await;
    assert!(
        buckets.iter().any(|(k, c)| k == "self" && *c == 1),
        "应归入 self 桶: {buckets:?}"
    );

    // 两种口径都不计入
    let humans = stats::summary(&pool, None, None, &tz, TrafficMode::Human)
        .await
        .unwrap();
    let all = stats::summary(&pool, None, None, &tz, TrafficMode::All)
        .await
        .unwrap();
    assert_eq!(humans.total_views, 1, "仅真人口径应排除自家互访");
    assert_eq!(all.total_views, 1, "含爬虫口径同样排除自家互访");
}

/// 后台访问分析页：默认「仅真人」，`?bots=1` 切到「含爬虫」。
#[tokio::test]
async fn analytics_page_switches_traffic_mode() {
    let (addr, client, pool) = start_server("admin-traffic-mode").await;
    hancic::auth::set_password(&pool, common::TEST_PASSWORD)
        .await
        .unwrap();
    assert!(login_admin(&client, &addr).await);
    let base = format!("http://{addr}");

    let searcher = Searcher::new(&common::xdb_path()).unwrap();
    let post = seed_post(&pool, "traffic-page").await;
    view(&pool, post, "1.1.1.1", UA_HUMAN, &searcher).await;
    view(&pool, post, "2.2.2.2", UA_HUMAN, &searcher).await;
    view(&pool, post, "3.3.3.3", UA_SEO, &searcher).await;

    // 默认口径：真实阅读 = 2（爬虫被剔除）
    let html = client
        .get(format!("{base}/admin/analytics"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        html.contains(r#"<div class="stat-num">2</div>"#),
        "默认口径真实阅读应为 2: {html}"
    );
    assert!(
        html.contains("真实阅读（已剔除爬虫）"),
        "默认应显示「仅真人」口径标签"
    );
    assert!(html.contains("访问构成"), "应含「访问构成」分桶板块");
    assert!(html.contains("伪装机器人"), "应含伪装机器人板块");

    // 切到含爬虫：访问量 = 3
    let html = client
        .get(format!("{base}/admin/analytics?bots=1"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        html.contains(r#"<div class="stat-num">3</div>"#),
        "含爬虫口径访问量应为 3: {html}"
    );
    assert!(
        html.contains("访问量（含爬虫）"),
        "应显示「含爬虫」口径标签"
    );
}

/// REST API：默认只统计真人，`include_bots=1` 才含爬虫。
#[tokio::test]
async fn analytics_api_respects_include_bots() {
    let (addr, client, pool) = start_server("api-traffic-mode").await;
    hancic::auth::set_password(&pool, common::TEST_PASSWORD)
        .await
        .unwrap();
    assert!(login_admin(&client, &addr).await);
    let base = format!("http://{addr}");

    let searcher = Searcher::new(&common::xdb_path()).unwrap();
    let post = seed_post(&pool, "traffic-api").await;
    view(&pool, post, "1.1.1.1", UA_HUMAN, &searcher).await;
    view(&pool, post, "2.2.2.2", UA_HUMAN, &searcher).await;
    view(&pool, post, "3.3.3.3", UA_SEO, &searcher).await;

    let body: serde_json::Value = client
        .get(format!("{base}/api/analytics"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(body["data"]["summary"]["total_views"], 2);
    // 分桶构成始终完整返回
    let buckets = body["data"]["buckets"].as_array().unwrap();
    assert!(
        buckets
            .iter()
            .any(|b| b["key"] == "seo_tool" && b["count"] == 1),
        "分桶应含 seo_tool: {buckets:?}"
    );

    let body: serde_json::Value = client
        .get(format!("{base}/api/analytics?include_bots=1"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(body["data"]["summary"]["total_views"], 3);
}

/// 伪装机器人车队：靠**行为分布**识别（多 IP + 多国家 + 无 referer + 全天均匀），
/// 识别后改判为爬虫，文章阅读数同步回落。
///
/// 注意：伪装 UA 在**写入时**是保守判定（看起来像真 Safari 就先算真人），
/// 真正的判据是行为——这正是「伪装」与「真浏览器」的唯一可靠区别。
#[tokio::test]
async fn fake_fleet_is_detected_by_behaviour_and_reclassified() {
    let (_app, pool) = test_app("traffic-fleet-mark").await;
    let post = seed_post(&pool, "traffic-fleet").await;

    // 一个「看起来像 iPhone Safari 13.2.3、实际是伪装车队」的 UA
    const UA_FAKE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 13_2_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/13.0.3 Mobile/15E148 Safari/604.1";

    // 40 次访问：20 个不同 IP、3 个国家、24 小时均匀分布、无 referer
    const COUNTRIES: [&str; 3] = ["中国", "美国", "俄罗斯"];
    for i in 0..40 {
        let ip = format!("10.0.{}.{}", i / 4, i % 4);
        let hour = i % 24;
        let created_at = format!("2026-08-{:02}T{:02}:00:00Z", (i % 28) + 1, hour);
        insert_raw_view(&pool, post, &ip, UA_FAKE, COUNTRIES[i % 3], &created_at).await;
    }

    // 写入时保守判定为真人（UA 结构上像真 Safari）
    let buckets = buckets_of(&pool, post).await;
    assert!(
        buckets.iter().any(|(k, c)| k == "human" && *c == 40),
        "写入时应保守判定为真人: {buckets:?}"
    );
    let (views, bot_views) = views_of(&pool, post).await;
    // 这批记录是直接写库的（绕过写入路径），所以 posts.views 尚未被累加
    assert_eq!(views, 0);
    assert_eq!(bot_views, 0);

    // 行为识别：命中「多 IP + 多国家 + 无 referer + 全天均匀」
    let candidates = hancic::services::fleet::detect(&pool).await.unwrap();
    let fake = candidates
        .iter()
        .find(|c| c.ua == UA_FAKE)
        .expect("应识别出伪装车队");
    assert!(fake.is_fleet(), "应满足车队判定条件: {fake:?}");
    assert!(
        fake.implausible,
        "iOS 13 / Safari 13 的 UA 应属「不像真人浏览器」"
    );
    assert!(fake.ips >= 10, "不同 IP 数应达标: {}", fake.ips);
    assert!(fake.countries >= 3, "国家数应达标: {}", fake.countries);
    assert!(
        fake.hours_covered >= 12,
        "覆盖小时数应达标: {}",
        fake.hours_covered
    );

    // 自动标记：历史访问改判为爬虫，文章阅读数同步回落
    hancic::services::fleet::mark_as_bot_auto(&pool, UA_FAKE, "自动识别")
        .await
        .unwrap();
    let buckets = buckets_of(&pool, post).await;
    assert!(
        buckets.iter().any(|(k, c)| k == "fake" && *c == 40),
        "标记后应改判为 fake 桶: {buckets:?}"
    );
    let (views, bot_views) = views_of(&pool, post).await;
    assert_eq!(views, 0, "文章阅读数应回落");
    assert_eq!(bot_views, 40, "爬虫量应记到 bot_views");

    // 取消标记 → 改判回按 UA 解析的桶，阅读数同步回来
    hancic::services::fleet::unmark(&pool, UA_FAKE)
        .await
        .unwrap();
    let buckets = buckets_of(&pool, post).await;
    assert!(
        buckets.iter().any(|(k, c)| k == "human" && *c == 40),
        "取消标记后应改判回真人: {buckets:?}"
    );
    let (views, bot_views) = views_of(&pool, post).await;
    assert_eq!(views, 40, "阅读数应同步恢复");
    assert_eq!(bot_views, 0);
}

/// 直接写一条访问记录（可指定国家与时间），用于构造行为分布。
async fn insert_raw_view(
    pool: &hancic::db::Db,
    post_id: i64,
    ip: &str,
    ua: &str,
    country: &str,
    created_at: &str,
) {
    let ua_info = hancic::services::ua::parse(ua);
    sqlx::query(
        "INSERT INTO page_views(post_id, ip, ua, referer, source, country, province, city,
                                device, browser, os, ref_domain, ref_path, search_query, visitor_id, bucket, created_at)
         VALUES (?, ?, ?, '', 'direct', ?, '', '', ?, ?, ?, '', '', '', ?, ?, ?)",
    )
    .bind(post_id)
    .bind(ip)
    .bind(ua)
    .bind(country)
    .bind(ua_info.device_type.as_str())
    .bind(&ua_info.browser)
    .bind(&ua_info.os)
    .bind(hancic::db::visitor_fingerprint(ip, ua))
    .bind(ua_info.bucket.as_str())
    .bind(created_at)
    .execute(pool)
    .await
    .unwrap();
}

/// 升级路径：旧库里的 `page_views` 没有分桶、`posts.views` 是「所有访问数」，
/// 升级后必须重新分桶并按新口径重算阅读数——否则升级后数字仍然是错的。
#[tokio::test]
async fn upgrade_reclassifies_history_and_recomputes_views() {
    let dir = common::temp_data_dir("traffic-upgrade");
    let pool = hancic::db::init(&dir).await.unwrap();
    let searcher = Searcher::new(&common::xdb_path()).unwrap();
    let post = seed_post(&pool, "traffic-upgrade").await;

    // 走真实写入路径：1 次真人 + 1 次 SEO 工具爬虫
    view(&pool, post, "1.1.1.1", UA_HUMAN, &searcher).await;
    view(&pool, post, "2.2.2.2", UA_SEO, &searcher).await;

    // 模拟旧库状态：没有分桶、阅读数是「所有访问数」
    sqlx::query("UPDATE page_views SET bucket = ''")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE posts SET views = 2, bot_views = 0 WHERE id = ?")
        .bind(post)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM settings WHERE key = 'traffic.views_recomputed'")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;

    // 升级：重新初始化（迁移重跑）
    let pool = hancic::db::init(&dir).await.unwrap();
    let buckets = buckets_of(&pool, post).await;
    assert!(
        buckets.iter().any(|(k, c)| k == "human" && *c == 1),
        "历史访问应重新分桶为 human: {buckets:?}"
    );
    assert!(
        buckets.iter().any(|(k, c)| k == "seo_tool" && *c == 1),
        "历史访问应重新分桶为 seo_tool: {buckets:?}"
    );
    let (views, bot_views) = views_of(&pool, post).await;
    assert_eq!(views, 1, "阅读数应按新口径重算为 1（只有真人）");
    assert_eq!(bot_views, 1, "爬虫量应单独记到 bot_views");
}

/// 标记为爬虫的 UA：**之后新来的**同 UA 访问也不再计入阅读数。
#[tokio::test]
async fn marked_ua_applies_to_new_visits() {
    let (_app, pool) = test_app("traffic-marked-new").await;
    let searcher = Searcher::new(&common::xdb_path()).unwrap();
    let post = seed_post(&pool, "traffic-marked-new").await;

    // 一个结构上完全合法的 iPhone Safari UA（关键字匹配抓不到）
    const UA_SPOOF: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 13_2_3 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/13.0.3 Mobile/15E148 Safari/604.1";
    view(&pool, post, "1.1.1.1", UA_SPOOF, &searcher).await;
    let (views, bot_views) = views_of(&pool, post).await;
    assert_eq!(views, 1, "标记前按真人计");
    assert_eq!(bot_views, 0);

    // 人工标记为爬虫
    hancic::services::fleet::mark_as_bot(&pool, UA_SPOOF, "人工确认")
        .await
        .unwrap();

    // 标记后新来的同 UA 访问不再计入阅读
    view(&pool, post, "2.2.2.2", UA_SPOOF, &searcher).await;
    let (views, bot_views) = views_of(&pool, post).await;
    assert_eq!(views, 0, "标记后新访问不再计入阅读（历史访问已改判）");
    assert_eq!(bot_views, 2, "两次访问都归为爬虫");
}
