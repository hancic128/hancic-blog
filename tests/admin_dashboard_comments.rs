//! 仪表盘评论统计测试：本地 comment_index 驱动总评论卡片、评论趋势、评论排行。
//!
//! 评论统计不再依赖 remark42 的 `/last`（最多 1000 条），而是读取后台同步任务维护的
//! 本地索引 `comment_index`；这里直接写入索引数据，锁住博客侧的口径与渲染：
//! - 只统计已发布评论（pending=1 不计入总数、趋势、排行）
//! - 索引行带 post_id；评论排行 join posts 只算已发布文章
//! - 仪表盘排行标题链接指向博客阅读页，不再指向后台编辑页

mod common;

use chrono::Utc;
use common::{login_admin, start_server_with_cfg, test_config};
use hancic::models::{PostStatus, PostType};
use hancic::services::posts;
use serde_json::Value;

async fn make_post(
    pool: &hancic::db::Db,
    title: &str,
    slug: &str,
) -> hancic::models::Post {
    posts::create_post(
        pool,
        posts::NewPost {
            title: title.into(),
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
}

#[tokio::test]
async fn dashboard_comment_stats_and_ranking() {
    let cfg = test_config("admin-dashboard-comments");
    let pool = hancic::db::init(&cfg.data_dir).await.unwrap();
    hancic::auth::set_password(&pool, common::TEST_PASSWORD)
        .await
        .unwrap();

    let post_a = make_post(&pool, "仪表盘评论文章甲", "dash-comments-a").await;
    let post_b = make_post(&pool, "仪表盘评论文章乙", "dash-comments-b").await;
    let url_a = format!("https://example.test/post/{}", post_a.uuid);
    let url_b = format!("https://example.test/post/{}", post_b.uuid);
    let now = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();

    async fn insert_comment(
        pool: &hancic::db::Db,
        id: &str,
        url: &str,
        post_id: i64,
        created_at: &str,
        pending: bool,
    ) {
        sqlx::query(
            "INSERT INTO comment_index(id, url, post_id, created_at, pending) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(url)
        .bind(post_id)
        .bind(created_at)
        .bind(if pending { 1_i64 } else { 0_i64 })
        .execute(pool)
        .await
        .unwrap();
    }
    insert_comment(&pool, "a1", &url_a, post_a.id, &now, false).await;
    insert_comment(&pool, "a2", &url_a, post_a.id, &now, false).await;
    insert_comment(&pool, "b1", &url_b, post_b.id, &now, false).await;
    insert_comment(&pool, "b2", &url_b, post_b.id, &now, true).await; // 待审：不计入

    let (addr, client) = start_server_with_cfg(cfg).await;
    assert!(login_admin(&client, &addr).await);
    let base = format!("http://{addr}");

    // 1. 默认仪表盘：总评论卡片 = 3（待审不计），趋势 comments 之和 = 3
    let html = client
        .get(format!("{base}/admin"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains("总评论"), "仪表盘应有总评论卡片: {html}");
    assert!(
        html.contains(r#"<div class="stat-num">3</div>"#),
        "总评论应为 3（4 条评论去掉 1 条待审）: {html}"
    );
    let chart_start = html
        .find("window.chartData = ")
        .map(|i| i + "window.chartData = ".len())
        .expect("仪表盘应输出 chartData");
    let chart_json = html[chart_start..]
        .split("</script>")
        .next()
        .unwrap()
        .trim()
        .trim_end_matches(';');
    let chart: Value = serde_json::from_str(chart_json).unwrap();
    let comments = chart["comments"].as_array().expect("趋势应含评论序列");
    let sum: i64 = comments.iter().filter_map(|v| v.as_i64()).sum();
    assert_eq!(sum, 3, "评论趋势应含 3 条已发布评论: {comments:?}");

    // 2. 评论量排行：甲（2 条评论）排在乙（1 条）之前
    let html = client
        .get(format!("{base}/admin?metric=comments"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let pos_a = html.find("仪表盘评论文章甲").expect("排行应含甲");
    let pos_b = html.find("仪表盘评论文章乙").expect("排行应含乙");
    assert!(pos_a < pos_b, "评论量排行应按评论数降序: {html}");
    assert!(
        html.contains(&format!(r#"href="/post/{}""#, post_a.uuid)),
        "甲的链接应指向阅读页: {html}"
    );
    assert!(
        !html.contains(&format!("/admin/posts/{}/edit", post_a.id)),
        "排行不应再指向后台编辑页: {html}"
    );
}
