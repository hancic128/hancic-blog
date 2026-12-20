//! 后台「订阅管理」独立菜单页集成测试：页面渲染 / 设置保存与校验 / 密钥只写不回显 /
//! REST API 脱敏 / 测试发送 / 删除订阅者。

mod common;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use axum::routing::post;
use common::{extract_csrf, login_admin, start_server_with_cfg, test_config};
use hancic::db::{self, Db};
use hancic::services::settings;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

async fn start_admin_server(tag: &str) -> (SocketAddr, reqwest::Client, Db) {
    let cfg = test_config(tag);
    let pool = db::init(&cfg.data_dir).await.unwrap();
    hancic::auth::set_password(&pool, common::TEST_PASSWORD)
        .await
        .unwrap();
    let (addr, client) = start_server_with_cfg(cfg).await;
    assert!(login_admin(&client, &addr).await);
    (addr, client, pool)
}

type MockCapture = Arc<Mutex<Vec<String>>>;

async fn spawn_mock(response: &'static str) -> (String, MockCapture) {
    let captured: MockCapture = Arc::new(Mutex::new(Vec::new()));
    let state = (captured.clone(), response);
    let app = axum::Router::new()
        .route("/", post(mock_handler))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{addr}/"), captured)
}

async fn mock_handler(
    State((captured, response)): State<(MockCapture, &'static str)>,
    _headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    captured
        .lock()
        .unwrap()
        .push(String::from_utf8_lossy(&body).into_owned());
    ([("content-type", "application/json")], response)
}

fn pct_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn form_value<'a>(pairs: &'a [(String, String)], key: &str) -> &'a str {
    pairs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
        .unwrap_or("")
}

fn parse_aliyun_form(body: &str) -> Vec<(String, String)> {
    body.split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(k, v)| (pct_decode(k), pct_decode(v)))
        .collect()
}

fn location(res: &reqwest::Response) -> String {
    res.headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string()
}

async fn page_csrf(client: &reqwest::Client, base: &str) -> String {
    let html = client
        .get(format!("{base}/admin/subscriptions"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    extract_csrf(&html)
}

/// 独立菜单页渲染：导航高亮、各区块齐全；站点设置页不再含订阅开关；未登录跳登录。
#[tokio::test]
async fn subscriptions_page_renders_as_standalone_menu() {
    let (addr, client, _pool) = start_admin_server("admin-sub-page").await;
    let base = format!("http://{addr}");

    let html = client
        .get(format!("{base}/admin/subscriptions"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains("<h1>订阅管理</h1>"), "应有页面标题: {html}");
    assert!(html.contains("订阅开关"));
    assert!(html.contains("邮件推送服务"));
    assert!(html.contains("阿里云邮件推送（DirectMail）"));
    assert!(html.contains("腾讯云邮件推送（SES）"));
    assert!(html.contains("发送测试邮件"));
    for field in [
        "name=\"rss_enabled\"",
        "name=\"email_sub_enabled\"",
        "name=\"email_provider\"",
        "name=\"email_access_key_id\"",
        "name=\"email_access_key_secret\"",
        "name=\"email_from\"",
        "name=\"email_from_name\"",
        "name=\"email_region\"",
        "name=\"email_endpoint\"",
        "name=\"email_daily_limit\"",
    ] {
        assert!(html.contains(field), "订阅管理页应含字段 {field}");
    }
    // 左侧导航含独立菜单项且当前高亮
    assert!(html.contains("订阅管理"));
    assert!(
        html.contains("active") && html.contains("/admin/subscriptions"),
        "导航应包含订阅管理入口"
    );

    // 站点设置页不再有订阅区块
    let html = client
        .get(format!("{base}/admin/settings"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains("<h1>站点设置</h1>"));
    assert!(
        !html.contains("name=\"rss_enabled\""),
        "站点设置页不应再含订阅开关"
    );
    assert!(
        !html.contains("<h2>订阅</h2>"),
        "站点设置页不应再含订阅区块"
    );

    // 未登录访问 → 302 到登录页
    let anon = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let res = anon
        .get(format!("{base}/admin/subscriptions"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
    assert_eq!(location(&res), "/admin/login");
}

/// 保存订阅设置：字段落库、密钥只写不回显（留空保持原值）、非法值被拒。
#[tokio::test]
async fn save_settings_keeps_secret_write_only_and_validates() {
    let (addr, client, pool) = start_admin_server("admin-sub-save").await;
    let base = format!("http://{addr}");
    let csrf = page_csrf(&client, &base).await;

    let res = client
        .post(format!("{base}/admin/subscriptions/settings"))
        .form(&[
            ("csrf", csrf.as_str()),
            ("rss_enabled", "0"),
            ("email_sub_enabled", "1"),
            ("email_provider", "tencent_ses"),
            ("email_access_key_id", "my-id"),
            ("email_access_key_secret", "supersecret"),
            ("email_from", "noreply@example.com"),
            ("email_from_name", "测试博客"),
            ("email_region", "ap-shanghai"),
            ("email_endpoint", ""),
            ("email_daily_limit", "50"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
    assert!(location(&res).contains("msg="), "保存成功应带 msg 跳回");

    for (key, expect) in [
        ("rss_enabled", "0"),
        ("email_sub_enabled", "1"),
        ("email_provider", "tencent_ses"),
        ("email_access_key_id", "my-id"),
        ("email_access_key_secret", "supersecret"),
        ("email_from", "noreply@example.com"),
        ("email_from_name", "测试博客"),
        ("email_region", "ap-shanghai"),
        ("email_daily_limit", "50"),
    ] {
        assert_eq!(
            settings::get(&pool, key).await.unwrap().as_deref(),
            Some(expect),
            "{key} 应落库为 {expect}"
        );
    }

    // 页面不回显密钥，只提示已设置
    let html = client
        .get(format!("{base}/admin/subscriptions?msg=ok"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(!html.contains("supersecret"), "页面不得回显密钥");
    assert!(html.contains("已设置，留空保持不变"));
    assert!(html.contains("my-id"));
    assert!(html.contains("测试博客"));

    // 密钥留空 → 保持原值；其余字段正常更新
    let res = client
        .post(format!("{base}/admin/subscriptions/settings"))
        .form(&[
            ("csrf", csrf.as_str()),
            ("rss_enabled", "1"),
            ("email_sub_enabled", "1"),
            ("email_provider", "tencent_ses"),
            ("email_access_key_id", "my-id-2"),
            ("email_access_key_secret", ""),
            ("email_from", "noreply@example.com"),
            ("email_from_name", "新名称"),
            ("email_region", "ap-shanghai"),
            ("email_endpoint", ""),
            ("email_daily_limit", "60"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
    assert!(location(&res).contains("msg="));
    assert_eq!(
        settings::get(&pool, "email_access_key_secret")
            .await
            .unwrap()
            .as_deref(),
        Some("supersecret"),
        "留空提交不应覆盖密钥"
    );
    assert_eq!(
        settings::get(&pool, "email_from_name")
            .await
            .unwrap()
            .as_deref(),
        Some("新名称")
    );
    assert_eq!(
        settings::get(&pool, "rss_enabled")
            .await
            .unwrap()
            .as_deref(),
        Some("1")
    );

    // 非法值 → 跳回 err 且不落库
    let cases = [
        ("rss_enabled", "2", "RSS 订阅开关不合法"),
        ("email_sub_enabled", "yes", "邮件订阅开关不合法"),
        ("email_provider", "bogus", "邮件推送服务商不合法"),
        ("email_from", "not-an-email", "发件人邮箱格式不合法"),
        ("email_daily_limit", "0", "每日发送上限"),
        ("email_endpoint", "ftp://x", "接口地址"),
    ];
    for (key, value, expect) in cases {
        let res = client
            .post(format!("{base}/admin/subscriptions/settings"))
            .form(&[("csrf", csrf.as_str()), (key, value)])
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 302);
        let loc = pct_decode(&location(&res));
        assert!(
            loc.contains("err=") && loc.contains(expect),
            "{key}={value} 应校验失败并提示 {expect}，实际: {loc}"
        );
    }
    assert_eq!(
        settings::get(&pool, "rss_enabled")
            .await
            .unwrap()
            .as_deref(),
        Some("1"),
        "非法提交不应落库"
    );
    assert_eq!(
        settings::get(&pool, "email_provider")
            .await
            .unwrap()
            .as_deref(),
        Some("tencent_ses")
    );
    assert_eq!(
        settings::get(&pool, "email_daily_limit")
            .await
            .unwrap()
            .as_deref(),
        Some("60")
    );

    // CSRF 校验
    let res = client
        .post(format!("{base}/admin/subscriptions/settings"))
        .form(&[("rss_enabled", "0")])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
    assert!(pct_decode(&location(&res)).contains("err="));
    assert_eq!(
        settings::get(&pool, "rss_enabled")
            .await
            .unwrap()
            .as_deref(),
        Some("1")
    );
}

/// REST /api/settings 读取与更新响应均脱敏邮件密钥；rss_enabled 仍可经 API 修改与校验。
#[tokio::test]
async fn api_settings_redacts_email_secret() {
    let (addr, client, pool) = start_admin_server("admin-sub-api-redact").await;
    let base = format!("http://{addr}");
    settings::set(&pool, "email_access_key_secret", "topsecret")
        .await
        .unwrap();

    let res = client
        .get(format!("{base}/api/settings"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let text = res.text().await.unwrap();
    assert!(!text.contains("topsecret"), "API 响应不得包含密钥: {text}");
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["data"]["email_access_key_secret"], "********");
    assert!(v["data"]["site_name"].is_string());

    let res = client
        .patch(format!("{base}/api/settings"))
        .json(&serde_json::json!({ "rss_enabled": "0" }))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let text = res.text().await.unwrap();
    assert!(!text.contains("topsecret"));
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["data"]["email_access_key_secret"], "********");
    assert_eq!(
        settings::get(&pool, "rss_enabled")
            .await
            .unwrap()
            .as_deref(),
        Some("0")
    );
    assert_eq!(
        settings::get(&pool, "email_access_key_secret")
            .await
            .unwrap()
            .as_deref(),
        Some("topsecret"),
        "API 更新不应影响密钥"
    );

    // 非法 rss 值仍被校验拒绝
    let res = client
        .patch(format!("{base}/api/settings"))
        .json(&serde_json::json!({ "rss_enabled": "2" }))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 400);
}

/// 测试发送：用已保存配置发出测试邮件；无效邮箱 / 配置不完整给出提示。
#[tokio::test]
async fn test_send_uses_saved_config() {
    let (endpoint, captured) = spawn_mock(r#"{"RequestId":"req-1"}"#).await;
    let (addr, client, pool) = start_admin_server("admin-sub-test-send").await;
    let base = format!("http://{addr}");
    let csrf = page_csrf(&client, &base).await;

    let res = client
        .post(format!("{base}/admin/subscriptions/settings"))
        .form(&[
            ("csrf", csrf.as_str()),
            ("rss_enabled", "1"),
            ("email_sub_enabled", "1"),
            ("email_provider", "aliyun_directmail"),
            ("email_access_key_id", "id"),
            ("email_access_key_secret", "secret"),
            ("email_from", "noreply@example.com"),
            ("email_from_name", "测试博客"),
            ("email_region", ""),
            ("email_endpoint", endpoint.as_str()),
            ("email_daily_limit", "100"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
    assert!(location(&res).contains("msg="));

    let res = client
        .post(format!("{base}/admin/subscriptions/test"))
        .form(&[("csrf", csrf.as_str()), ("to", "me@example.com")])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
    assert!(
        pct_decode(&location(&res)).contains("测试邮件已发送"),
        "实际: {}",
        location(&res)
    );
    let reqs = captured.lock().unwrap().clone();
    assert_eq!(reqs.len(), 1);
    let pairs = parse_aliyun_form(&reqs[0]);
    assert_eq!(form_value(&pairs, "ToAddress"), "me@example.com");
    assert!(form_value(&pairs, "Subject").contains("邮件推送测试"));
    assert_eq!(form_value(&pairs, "FromAlias"), "测试博客");
    assert!(
        form_value(&pairs, "HtmlBody")
            .contains("https://example.test/theme/modern/static/brand/avatar.png"),
        "测试邮件正文应带品牌头像"
    );

    // 无效收件邮箱
    let res = client
        .post(format!("{base}/admin/subscriptions/test"))
        .form(&[("csrf", csrf.as_str()), ("to", "bad-email")])
        .send()
        .await
        .unwrap();
    assert!(pct_decode(&location(&res)).contains("有效"));
    assert_eq!(captured.lock().unwrap().len(), 1);

    // 清空凭据后 → 提示配置不完整
    settings::set(&pool, "email_access_key_secret", "")
        .await
        .unwrap();
    let res = client
        .post(format!("{base}/admin/subscriptions/test"))
        .form(&[("csrf", csrf.as_str()), ("to", "me@example.com")])
        .send()
        .await
        .unwrap();
    assert!(pct_decode(&location(&res)).contains("配置不完整"));
    assert_eq!(captured.lock().unwrap().len(), 1);
}

/// 订阅者列表与删除。
#[tokio::test]
async fn delete_subscriber_from_admin() {
    let (addr, client, pool) = start_admin_server("admin-sub-delete").await;
    let base = format!("http://{addr}");
    let res = sqlx::query(
        "INSERT INTO subscribers(email, scope, status, token, unsubscribe_token) \
         VALUES ('reader@example.com', 'all', 'active', 'tok-1', 'unsub-1')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let id = res.last_insert_rowid();

    let html = client
        .get(format!("{base}/admin/subscriptions"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains("reader@example.com"));
    assert!(html.contains("已确认"));
    let csrf = extract_csrf(&html);

    let res = client
        .post(format!("{base}/admin/subscriptions/{id}/delete"))
        .form(&[("csrf", csrf.as_str())])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
    assert!(
        pct_decode(&location(&res)).contains("订阅者已删除"),
        "实际: {}",
        pct_decode(&location(&res))
    );
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM subscribers WHERE id = ?")
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);

    // 不存在的 id 也走提示，不报 500
    let res = client
        .post(format!("{base}/admin/subscriptions/99999/delete"))
        .form(&[("csrf", csrf.as_str())])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
}
