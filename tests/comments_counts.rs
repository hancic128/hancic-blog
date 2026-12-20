//! 评论计数服务测试：用 mock remark42 验证线程 URL 构造与批量/单篇计数。
//!
//! 真实 remark42 的公共计数接口行为已手工验证；这里只锁住博客侧契约：
//! - 线程 URL = site_url + /post/{uuid}（与评论组件 window.location.origin+pathname 一致）
//! - 批量 POST /api/v1/counts?site=... 带 JSON URL 数组
//! - 单篇 GET /api/v1/count?site=...&url=...
//! - 返回的 count 映射到 Post.id；非配置时回落 0

mod common;

use axum::Json;
use axum::Router;
use axum::extract::{OriginalUri, State};
use axum::routing::{get, post};
use hancic::models::{PostStatus, PostType};
use hancic::services::posts::{self, NewPost};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct Mock {
    calls: Arc<Mutex<Vec<String>>>,
    urls: Arc<Mutex<Vec<String>>>,
}

async fn mock_counts(
    State(st): State<Mock>,
    OriginalUri(uri): OriginalUri,
    Json(urls): Json<Vec<String>>,
) -> Json<Vec<Value>> {
    st.calls.lock().unwrap().push(format!("POST {uri}"));
    *st.urls.lock().unwrap() = urls.clone();
    Json(
        urls.iter()
            .map(|u| json!({ "url": u, "count": 7 }))
            .collect(),
    )
}

async fn mock_count(State(st): State<Mock>, OriginalUri(uri): OriginalUri) -> Json<Value> {
    st.calls.lock().unwrap().push(format!("GET {uri}"));
    Json(json!({ "count": 7 }))
}

#[tokio::test]
async fn comment_counts_use_post_thread_url() {
    let state = Mock::default();
    let app = Router::new()
        .route("/api/v1/counts", post(mock_counts))
        .route("/api/v1/count", get(mock_count))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let mut cfg = common::test_config("comments-counts");
    let pool = hancic::db::init(&cfg.data_dir).await.unwrap();
    let post = posts::create_post(
        &pool,
        NewPost {
            title: "评论计数测试".into(),
            content_md: "正文".into(),
            excerpt: None,
            slug: None,
            status: PostStatus::Published,
            post_type: PostType::Post,
            category_id: None,
            column_id: None,
            tags: vec![],
        },
    )
    .await
    .unwrap();
    cfg.comments_api_url = format!("http://{mock_addr}");
    cfg.comments_site_id = "site-test".into();
    // 本测试不启动后台同步任务（直接调用计数函数）
    cfg.comments_sync_interval_secs = 0;
    // 评论总开关默认关闭（comments_enabled=0），需显式开启才会请求 remark42
    hancic::services::settings::set(&pool, "comments_enabled", "1")
        .await
        .unwrap();

    let counts = hancic::services::comments::counts_for_posts(&pool, &cfg, &[&post]).await;
    assert_eq!(counts.get(&post.id), Some(&7), "批量计数应映射回 Post.id");

    let expected_url = format!("https://example.test/post/{}", post.uuid);
    let called_urls = state.urls.lock().unwrap().clone();
    assert_eq!(
        called_urls,
        vec![expected_url.clone()],
        "线程 URL 应与评论组件 origin+pathname 一致"
    );
    let calls = state.calls.lock().unwrap().clone();
    assert!(
        calls
            .iter()
            .any(|c| c == "POST /api/v1/counts?site=site-test"),
        "批量计数应带 site 查询参数: {calls:?}"
    );

    assert_eq!(
        hancic::services::comments::count_for_post(&pool, &cfg, &post).await,
        7,
        "单篇计数应解析 count"
    );
    let calls = state.calls.lock().unwrap().clone();
    assert!(
        calls.iter().any(|c| {
            c.starts_with("GET /api/v1/count?site=site-test&url=")
                && c.contains(&url_encode(&expected_url))
        }),
        "单篇计数应带编码后的线程 URL: {calls:?}"
    );
}

#[tokio::test]
async fn comment_counts_disabled_skips_remark42() {
    let state = Mock::default();
    let app = Router::new()
        .route("/api/v1/counts", post(mock_counts))
        .route("/api/v1/count", get(mock_count))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mock_addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let mut cfg = common::test_config("comments-counts-disabled");
    let pool = hancic::db::init(&cfg.data_dir).await.unwrap();
    let post = posts::create_post(
        &pool,
        NewPost {
            title: "评论关闭测试".into(),
            content_md: "正文".into(),
            excerpt: None,
            slug: None,
            status: PostStatus::Published,
            post_type: PostType::Post,
            category_id: None,
            column_id: None,
            tags: vec![],
        },
    )
    .await
    .unwrap();
    cfg.comments_api_url = format!("http://{mock_addr}");
    cfg.comments_site_id = "site-test".into();
    // 不开启 comments_enabled：默认 0，计数一律 0 且不请求 remark42
    assert!(!hancic::services::comments::enabled(&pool).await);

    let counts = hancic::services::comments::counts_for_posts(&pool, &cfg, &[&post]).await;
    assert_eq!(counts.get(&post.id), Some(&0));
    assert_eq!(
        hancic::services::comments::count_for_post(&pool, &cfg, &post).await,
        0
    );
    assert!(
        state.calls.lock().unwrap().is_empty(),
        "关闭时应跳过 remark42 请求: {:?}",
        state.calls.lock().unwrap()
    );
}

/// 与 URL 编码查询参数比较用的最小百分号编码（reqwest 的 serde_urlencoded 行为）。
fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
