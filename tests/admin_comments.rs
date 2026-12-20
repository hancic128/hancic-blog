//! 后台「评论审核」页集成测试。
//!
//! 用一个本地 mock remark42 服务验证：页面能渲染待审/已发布评论；批准/删除
//! 动作会带 Basic Auth 正确转发到 remark42 管理 API（且 CSRF/会话鉴权仍生效）。
//! 需要验证的细节（尤其是 `/last` 包含待审评论）只属于 remark42，mock 直接返回
//! 固定数据；真实 remark42 的行为已在本机实测。

mod common;

use axum::Router;
use axum::extract::{OriginalUri, Path, State};
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use axum::response::Json;
use axum::routing::{delete, get, put};
use common::{extract_csrf, login_admin, start_server_with_cfg, test_config};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

/// mock remark42 记录的调用（`METHOD uri auth=<header>`）。
#[derive(Clone, Default)]
struct MockState {
    calls: Arc<Mutex<Vec<String>>>,
}

fn push_call(st: &MockState, method: &str, uri: &str, headers: &HeaderMap) {
    let auth = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    st.calls
        .lock()
        .unwrap()
        .push(format!("{method} {uri} auth={auth}"));
}

async fn mock_last(
    State(st): State<MockState>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
) -> Json<Vec<Value>> {
    push_call(&st, "GET", &uri.to_string(), &headers);
    Json(vec![
        json!({
            "id": "pending-1",
            "orig": "待审内容-测试",
            "text": "<p>待审内容-测试</p>",
            "user": { "name": "张三", "id": "anonymous_zhangsan" },
            "locator": { "site": "site-test", "url": "https://example.test/post/abc" },
            "time": "2026-12-18T09:00:00+08:00",
            "title": "测试文章",
            "pendingApproval": true
        }),
        json!({
            "id": "published-1",
            "orig": "已发布内容-测试",
            "text": "<p>已发布内容-测试</p>",
            "user": { "name": "李四", "id": "anonymous_lisi" },
            "locator": { "site": "site-test", "url": "https://example.test/post/abc" },
            "time": "2026-12-18T08:00:00+08:00",
            "title": "测试文章",
            "pendingApproval": false
        }),
    ])
}

async fn mock_approve(
    State(st): State<MockState>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
) -> Json<Value> {
    push_call(&st, "PUT", &uri.to_string(), &headers);
    Json(json!({ "id": id, "approved": true }))
}

async fn mock_delete(
    State(st): State<MockState>,
    headers: HeaderMap,
    OriginalUri(uri): OriginalUri,
    Path(id): Path<String>,
) -> Json<Value> {
    push_call(&st, "DELETE", &uri.to_string(), &headers);
    Json(json!({ "id": id }))
}

/// 起一个只应答三个管理接口的 mock remark42，返回地址与调用记录。
async fn start_mock() -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let state = MockState::default();
    let calls = state.calls.clone();
    let app = Router::new()
        .route("/api/v1/last/{max}", get(mock_last))
        .route("/api/v1/admin/comment/{id}/approve", put(mock_approve))
        .route("/api/v1/admin/comment/{id}", delete(mock_delete))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (addr, calls)
}

#[tokio::test]
async fn comments_admin_page_and_actions() {
    let (mock_addr, mock_calls) = start_mock().await;

    let mut cfg = test_config("admin-comments");
    cfg.comments_api_url = format!("http://{mock_addr}");
    cfg.comments_site_id = "site-test".into();
    cfg.comments_admin_passwd = "remark42-test-pass-123".into();
    // 本测试不启动后台同步任务（直接调用计数函数）
    cfg.comments_sync_interval_secs = 0;

    let pool = hancic::db::init(&cfg.data_dir).await.unwrap();
    hancic::auth::set_password(&pool, common::TEST_PASSWORD)
        .await
        .unwrap();
    let (addr, client) = start_server_with_cfg(cfg).await;
    assert!(login_admin(&client, &addr).await);
    let base = format!("http://{addr}");

    // 1. 页面：待审 / 已发布内容 + 侧栏入口 + 密码不落到页面
    let html = client
        .get(format!("{base}/admin/comments"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains("评论审核"), "页面标题应存在");
    assert!(html.contains("待审评论"), "应有待审区块");
    assert!(html.contains("待审内容-测试"), "应显示待审评论原文");
    assert!(html.contains("已发布内容-测试"), "应显示已发布评论原文");
    assert!(
        html.contains(r#"href="/admin/comments""#),
        "侧栏应有评论审核入口"
    );
    assert!(
        !html.contains("remark42-test-pass-123"),
        "页面不应出现 remark42 管理口令"
    );
    let calls = mock_calls.lock().unwrap().clone();
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("GET /api/v1/last/1000?site=site-test auth=Basic ")
                && c.ends_with("YWRtaW46cmVtYXJrNDItdGVzdC1wYXNzLTEyMw==")),
        "应带 Basic Auth 调 /last（admin:pw）: {calls:?}"
    );

    // 0. 评论开关表单存在于评论页（从站点设置迁移而来）
    assert!(html.contains("name=\"comments_enabled\""), "评论页应有评论开关: {html}");
    assert!(html.contains("action=\"/admin/comments/toggle\""), "评论页应有开关表单: {html}");

    // 0b. 评论开关：POST /admin/comments/toggle 写入 settings.comments_enabled（默认 0）
    let toggle_csrf = extract_csrf(&html);
    assert_eq!(
        hancic::services::settings::get(&pool, "comments_enabled")
            .await
            .unwrap()
            .as_deref(),
        Some("0")
    );
    let res = client
        .post(format!("{base}/admin/comments/toggle"))
        .form(&[("comments_enabled", "1"), ("csrf", toggle_csrf.as_str())])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302, "开启评论开关应 302 回评论页");
    assert_eq!(
        hancic::services::settings::get(&pool, "comments_enabled")
            .await
            .unwrap()
            .as_deref(),
        Some("1")
    );
    // 页面重新加载后开关为选中态
    let html = client
        .get(format!("{base}/admin/comments"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        html.contains("name=\"comments_enabled\" value=\"1\" checked"),
        "开启后评论区开关应选中: {html}"
    );

    // 2. 批准：带 CSRF → 302 回本页；转发 PUT 到 remark42
    let csrf = extract_csrf(&html);
    let res = client
        .post(format!("{base}/admin/comments/approve"))
        .form(&[
            ("csrf", csrf.as_str()),
            ("id", "pending-1"),
            ("url", "https://example.test/post/abc"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302, "批准后应 302 回列表页");
    let loc = res
        .headers()
        .get(reqwest::header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(loc.starts_with("/admin/comments?msg="), "跳回应带成功提示: {loc}");
    let calls = mock_calls.lock().unwrap().clone();
    assert!(
        calls.iter().any(|c| {
            c.starts_with("PUT /api/v1/admin/comment/pending-1/approve?")
                && c.contains("site=site-test")
                && c.contains("approved=1")
                && c.ends_with("YWRtaW46cmVtYXJrNDItdGVzdC1wYXNzLTEyMw==")
        }),
        "批准应转发到 remark42 的 approve（带 Basic Auth）: {calls:?}"
    );

    // 3. 删除：同样（带着测试 csrf 与 URL）
    let res = client
        .post(format!("{base}/admin/comments/delete"))
        .form(&[
            ("csrf", csrf.as_str()),
            ("id", "published-1"),
            ("url", "https://example.test/post/abc"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302, "删除后应 302 回列表页");
    let calls = mock_calls.lock().unwrap().clone();
    assert!(
        calls.iter().any(|c| {
            c.starts_with("DELETE /api/v1/admin/comment/published-1?")
                && c.contains("site=site-test")
                && c.ends_with("YWRtaW46cmVtYXJrNDItdGVzdC1wYXNzLTEyMw==")
        }),
        "删除应转发到 remark42 的 DELETE（带 Basic Auth）: {calls:?}"
    );

    // 4. 错误 CSRF 动作应被拒绝（不产生对外调用）
    let res = client
        .post(format!("{base}/admin/comments/approve"))
        .form(&[("csrf", "bad-csrf"), ("id", "pending-1"), ("url", "https://example.test/post/abc")])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
    let loc = res
        .headers()
        .get(reqwest::header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(loc.starts_with("/admin/comments?err="), "CSRF 失败应带 err: {loc}");
    let calls_after = mock_calls.lock().unwrap().clone();
    assert_eq!(
        calls_after.len(),
        calls.len(),
        "CSRF 失败不应再调 remark42: {calls_after:?}"
    );
}
