//! 评论本地索引同步测试：mock remark42 的全量导出 / 增量最近评论。
//!
//! 覆盖：
//! - 全量导出（NDJSON，首行 meta）写入 comment_index；已删除评论跳过；待审保留 pending=1
//! - 评论按 `/post/{uuid}` 映射 post_id；未知/已删文章仍计入总数（post_id 为空）
//! - 索引游标推进到包括已删除评论在内的最大时间
//! - 增量同步 upsert 新评论；游标推进
//! - 仪表盘查询（总数 / 按文章计数 / 评论排行）只统计 pending=0

mod common;

use axum::Json;
use axum::Router;
use axum::extract::{OriginalUri, Query, State};
use axum::response::IntoResponse;
use axum::routing::get;
use chrono::DateTime;
use hancic::models::{PostStatus, PostType};
use hancic::services::{comment_index, posts, settings};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct Mock {
    export: String,
    last: Arc<Mutex<Vec<Value>>>,
    calls: Arc<Mutex<Vec<String>>>,
}

async fn mock_export(State(st): State<Mock>) -> impl IntoResponse {
    st.calls.lock().unwrap().push("export".into());
    (
        [("content-type", "application/x-ndjson")],
        (*st.export).clone(),
    )
}

async fn mock_last(
    State(st): State<Mock>,
    Query(params): Query<HashMap<String, String>>,
    OriginalUri(uri): OriginalUri,
) -> Json<Vec<Value>> {
    st.calls.lock().unwrap().push(format!("last {uri}"));
    let since = params
        .get("since")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    let list = st.last.lock().unwrap().clone();
    Json(
        list.into_iter()
            .filter(|c| {
                c.get("time")
                    .and_then(|t| t.as_str())
                    .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
                    .map(|dt| dt.timestamp_millis() >= since)
                    .unwrap_or(true)
            })
            .collect(),
    )
}

fn export_line(id: &str, url: &str, time: &str, pending: bool, deleted: bool) -> String {
    let mut v = json!({
        "id": id,
        "locator": { "site": "site-test", "url": url },
        "time": time,
        "pendingApproval": pending,
    });
    if deleted {
        v["delete"] = json!(true);
    }
    serde_json::to_string(&v).unwrap()
}

fn last_comment(id: &str, url: &str, time: &str, pending: bool) -> Value {
    json!({
        "id": id,
        "locator": { "site": "site-test", "url": url },
        "time": time,
        "pendingApproval": pending,
    })
}

async fn make_post(pool: &hancic::db::Db, title: &str, slug: &str) -> hancic::models::Post {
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
async fn comment_index_full_and_incremental_sync() {
    let mut cfg = common::test_config("comment-index-sync");
    cfg.comments_sync_interval_secs = 0;
    let pool = hancic::db::init(&cfg.data_dir).await.unwrap();
    let post_a = make_post(&pool, "索引文章甲", "idx-a").await;
    let post_b = make_post(&pool, "索引文章乙", "idx-b").await;
    let url_a = format!("https://example.test/post/{}", post_a.uuid);
    let url_b = format!("https://example.test/post/{}", post_b.uuid);

    let t1 = "2026-12-18T10:00:00Z";
    let t2 = "2026-12-18T11:00:00Z";
    let t3 = "2026-12-18T12:00:00Z";
    let t4 = "2026-12-18T13:00:00Z";
    let t5 = "2026-12-18T14:00:00Z"; // 已删除（游标仍应推进到这里）
    let meta = json!({"version": 1, "site": "site-test", "users": [], "posts": []}).to_string();
    let export = format!(
        "{meta}\n{}\n{}\n{}\n{}\n{}\n",
        export_line("a1", &url_a, t1, false, false),
        export_line("a2", &url_a, t2, false, false),
        export_line("b1", &url_b, t3, false, false),
        export_line("b2", &url_b, t4, true, false), // 待审
        export_line("a3", &url_a, t5, false, true), // 已删除：不入索引
    );

    let mock = Mock {
        export,
        last: Arc::new(Mutex::new(Vec::new())),
        calls: Arc::new(Mutex::new(Vec::new())),
    };
    let app = Router::new()
        .route("/api/v1/admin/export", get(mock_export))
        .route("/api/v1/last/{limit}", get(mock_last))
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    cfg.comments_api_url = format!("http://{mock_addr}");
    cfg.comments_site_id = "site-test".into();
    cfg.comments_admin_passwd = "mock-pass".into();

    // 1. 全量同步
    let out = comment_index::full_sync(&pool, &cfg).await.unwrap();
    assert_eq!(out.mode, "full");
    assert_eq!(out.comments, 4, "4 条未删除评论（含待审 1 条）");
    assert_eq!(out.pending, 1);

    assert_eq!(comment_index::total_approved(&pool).await, 3);
    assert_eq!(
        comment_index::counts_for_posts(&pool, &[post_a.id, post_b.id]).await,
        HashMap::from([(post_a.id, 2), (post_b.id, 1)]),
        "待审评论不计入文章评论数"
    );
    let top = comment_index::top_posts(&pool, 10).await;
    assert_eq!(top.len(), 2);
    assert_eq!(top[0].0.id, post_a.id, "评论多的文章应排第一");
    assert_eq!(top[0].1, 2);
    assert_eq!(top[1].0.id, post_b.id);
    assert_eq!(top[1].1, 1);

    // 游标必须推进到包括已删除评论在内的最大时间（t5）
    let cursor = settings::get(&pool, "comment_index_cursor_ms")
        .await
        .unwrap()
        .expect("应写入游标");
    let t5_ms = DateTime::parse_from_rfc3339(t5).unwrap().timestamp_millis();
    assert_eq!(cursor.parse::<i64>().unwrap(), t5_ms);

    // 2. 增量：新增一条已发布评论（甲）+ 一条待审（乙）
    let t6 = "2026-12-18T15:00:00Z";
    let t7 = "2026-12-18T16:00:00Z";
    *mock.last.lock().unwrap() = vec![
        last_comment("a4", &url_a, t6, false),
        last_comment("b3", &url_b, t7, true),
    ];
    let out = comment_index::sync_once(&pool, &cfg).await.unwrap();
    assert_eq!(out.mode, "incremental");
    assert_eq!(out.comments, 2);
    assert_eq!(out.pending, 1);

    assert_eq!(comment_index::total_approved(&pool).await, 4);
    assert_eq!(
        comment_index::counts_for_posts(&pool, &[post_a.id, post_b.id]).await,
        HashMap::from([(post_a.id, 3), (post_b.id, 1)])
    );
    let top = comment_index::top_posts(&pool, 10).await;
    assert_eq!(top[0].0.id, post_a.id);
    assert_eq!(top[0].1, 3);

    let calls = mock.calls.lock().unwrap().clone();
    assert!(calls.iter().any(|c| c.as_str() == "export"), "应调用导出: {calls:?}");
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("last ") && c.contains("since=")),
        "增量应带 since 参数: {calls:?}"
    );
    assert!(
        calls
            .iter()
            .any(|c| c.contains("site=site-test")),
        "请求应带 site: {calls:?}"
    );
}

/// `/last` 返回满 1000 条时，增量无法确认是否还有更多，必须退回全量。
#[tokio::test]
async fn incremental_overflow_falls_back_to_full_sync() {
    let cfg = common::test_config("comment-index-overflow");
    let pool = hancic::db::init(&cfg.data_dir).await.unwrap();
    let full_export = format!(
        "{}\n{}\n",
        json!({"version": 1, "site": "site-test", "users": [], "posts": []}),
        export_line("old", "https://example.test/post/missing", "2026-12-18T10:00:00Z", false, false)
    );
    let mock = Mock {
        export: full_export,
        last: Arc::new(Mutex::new(Vec::new())),
        calls: Arc::new(Mutex::new(Vec::new())),
    };
    // 先造一个可用的游标（上一次全量）
    let app = Router::new()
        .route("/api/v1/admin/export", get(mock_export))
        .route("/api/v1/last/{limit}", get(mock_last))
        .with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let mut cfg = cfg;
    cfg.comments_api_url = format!("http://{mock_addr}");
    cfg.comments_site_id = "site-test".into();
    cfg.comments_admin_passwd = "mock-pass".into();
    // 先全量建立游标
    comment_index::full_sync(&pool, &cfg).await.unwrap();
    let before = mock.calls.lock().unwrap().iter().filter(|c| c.as_str() == "export").count();
    // 让增量返回 1000 条（满页）
    let t = "2026-12-18T11:00:00Z";
    *mock.last.lock().unwrap() = (0..1000)
        .map(|i| last_comment(&format!("x{i}"), "https://example.test/post/missing", t, false))
        .collect();
    let out = comment_index::sync_once(&pool, &cfg).await.unwrap();
    assert_eq!(out.mode, "full", "满页增量应退回全量同步");
    let after = mock.calls.lock().unwrap().iter().filter(|c| c.as_str() == "export").count();
    assert_eq!(after, before + 1, "应再次调用全量导出");
}
