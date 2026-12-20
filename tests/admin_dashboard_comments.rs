//! 仪表盘评论统计测试：mock remark42 验证「总评论」卡片、评论趋势、评论排行。
//!
//! 评论不在博客的 SQLite 里，仪表盘的评论数据来自 remark42 管理 API
//! （`GET /api/v1/last/1000`）；排行里的每条评论数来自公共计数接口
//! （`POST /api/v1/counts`）。这里用本地 mock 锁住博客侧的取数/口径/渲染：
//! - 只统计已发布评论（pending 不计入总数、趋势、排行）
//! - 评论按线程 URL（`site_url + /post/{uuid}`）映射回文章
//! - 仪表盘排行标题链接指向博客阅读页，不再指向后台编辑页

mod common;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::routing::{get, post};
use chrono::{SecondsFormat, Utc};
use common::{login_admin, start_server_with_cfg, test_config};
use hancic::models::{PostStatus, PostType};
use hancic::services::posts;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct Mock {
    last: Arc<Vec<Value>>,
    counts: Arc<HashMap<String, i64>>,
    calls: Arc<Mutex<Vec<String>>>,
}

async fn mock_last(State(st): State<Mock>) -> Json<Vec<Value>> {
    st.calls.lock().unwrap().push("GET /api/v1/last/1000".into());
    Json((*st.last).clone())
}

async fn mock_counts(
    State(st): State<Mock>,
    Json(urls): Json<Vec<String>>,
) -> Json<Vec<Value>> {
    st.calls.lock().unwrap().push("POST /api/v1/counts".into());
    Json(
        urls.iter()
            .map(|u| json!({ "url": u, "count": st.counts.get(u).copied().unwrap_or(0) }))
            .collect(),
    )
}

fn comment(url: &str, text: &str, pending: bool, time: &str) -> Value {
    json!({
        "id": format!("id-{text}"),
        "locator": { "site": "site-test", "url": url },
        "time": time,
        "pendingApproval": pending,
        "orig": text,
        "text": format!("<p>{text}</p>"),
        "user": { "name": "读者", "id": "anonymous_x" },
        "title": "测试"
    })
}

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
    let mut cfg = test_config("admin-dashboard-comments");
    let pool = hancic::db::init(&cfg.data_dir).await.unwrap();
    hancic::auth::set_password(&pool, common::TEST_PASSWORD)
        .await
        .unwrap();

    let post_a = make_post(&pool, "仪表盘评论文章甲", "dash-comments-a").await;
    let post_b = make_post(&pool, "仪表盘评论文章乙", "dash-comments-b").await;
    let url_a = format!("https://example.test/post/{}", post_a.uuid);
    let url_b = format!("https://example.test/post/{}", post_b.uuid);
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);

    let last = vec![
        comment(&url_a, "甲评论一", false, &now),
        comment(&url_a, "甲评论二", false, &now),
        comment(&url_b, "乙评论一", false, &now),
        comment(&url_b, "乙待审评论", true, &now), // 待审：不计入任何统计
    ];
    let mut counts = HashMap::new();
    counts.insert(url_a.clone(), 2);
    counts.insert(url_b.clone(), 1);

    let mock = Mock {
        last: Arc::new(last),
        counts: Arc::new(counts),
        calls: Arc::new(Mutex::new(Vec::new())),
    };
    let app = Router::new()
        .route("/api/v1/last/{max}", get(mock_last))
        .route("/api/v1/counts", post(mock_counts))
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    cfg.comments_api_url = format!("http://{mock_addr}");
    cfg.comments_site_id = "site-test".into();
    cfg.comments_admin_passwd = "mock-pass".into();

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
        html.contains(r#"href="/post/"#),
        "排行标题应链接到博客阅读页: {html}"
    );
    assert!(
        html.contains(&format!(r#"href="/post/{}""#, post_a.uuid)),
        "甲的链接应指向阅读页: {html}"
    );
    assert!(
        !html.contains(&format!("/admin/posts/{}/edit", post_a.id)),
        "排行不应再指向后台编辑页: {html}"
    );

    let calls = mock.calls.lock().unwrap().clone();
    assert!(
        calls.iter().any(|c| c == "GET /api/v1/last/1000"),
        "仪表盘应拉取 remark42 最近评论: {calls:?}"
    );
}
