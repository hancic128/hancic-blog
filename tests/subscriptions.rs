//! 邮件订阅集成测试：阿里云 / 腾讯云发信请求、双重确认、退订、发文通知范围匹配、
//! 去重、每日上限与发布钩子。

mod common;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use axum::routing::post;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chrono::{Duration, SecondsFormat, Utc};
use common::{extract_csrf, start_server_with_cfg, test_config};
use hancic::db::{self, Db};
use hancic::models::{PostStatus, PostType};
use hancic::services::posts::{self, NewPost};
use hancic::services::{columns, settings, subscriptions, taxonomy};
use std::sync::{Arc, Mutex};

// ---------- 模拟邮件推送服务（同一端点同时兼容阿里云表单与腾讯云 JSON） ----------

#[derive(Clone)]
struct Captured {
    headers: HeaderMap,
    body: String,
}

type MockCapture = Arc<Mutex<Vec<Captured>>>;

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
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    captured.lock().unwrap().push(Captured {
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    });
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
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 解析阿里云表单编码请求体为键值对（键值均做百分号解码）。
fn parse_aliyun_form(body: &str) -> Vec<(String, String)> {
    body.split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(k, v)| (pct_decode(k), pct_decode(v)))
        .collect()
}

fn form_value<'a>(pairs: &'a [(String, String)], key: &str) -> &'a str {
    pairs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
        .unwrap_or("")
}

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

async fn insert_subscriber(pool: &Db, email: &str, scope: &str, status: &str) -> (i64, String) {
    let same = email.replace('@', "-");
    let scope_key = scope.replace(':', "-");
    let token = format!("tok-{same}-{scope_key}");
    let unsub = format!("unsub-{same}-{scope_key}");
    let now = now_rfc3339();
    let confirmed = (status == "active").then(|| now.clone());
    let res = sqlx::query(
        "INSERT INTO subscribers(email, scope, status, token, unsubscribe_token, created_at, confirmed_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(email)
    .bind(scope)
    .bind(status)
    .bind(&token)
    .bind(&unsub)
    .bind(&now)
    .bind(&confirmed)
    .execute(pool)
    .await
    .unwrap();
    (res.last_insert_rowid(), unsub)
}

async fn configure_aliyun(pool: &Db, endpoint: &str) {
    for (k, v) in [
        ("email_sub_enabled", "1"),
        ("email_provider", "aliyun_directmail"),
        ("email_access_key_id", "testid"),
        ("email_access_key_secret", "testsecret"),
        ("email_from", "noreply@example.com"),
        ("email_from_name", "测试博客"),
        ("email_endpoint", endpoint),
        ("email_daily_limit", "100"),
    ] {
        settings::set(pool, k, v).await.unwrap();
    }
}

async fn configure_tencent(pool: &Db, endpoint: &str, daily_limit: &str) {
    for (k, v) in [
        ("email_sub_enabled", "1"),
        ("email_provider", "tencent_ses"),
        ("email_access_key_id", "testid"),
        ("email_access_key_secret", "testkey"),
        ("email_from", "noreply@example.com"),
        ("email_endpoint", endpoint),
        ("email_daily_limit", daily_limit),
    ] {
        settings::set(pool, k, v).await.unwrap();
    }
}

async fn create_post(
    pool: &Db,
    title: &str,
    status: PostStatus,
    post_type: PostType,
    category_id: Option<i64>,
    column_id: Option<i64>,
) -> hancic::models::Post {
    posts::create_post(
        pool,
        NewPost {
            title: title.into(),
            content_md: "正文内容用于通知邮件摘要".into(),
            excerpt: None,
            slug: None,
            status,
            post_type,
            category_id,
            column_id,
            tags: vec![],
        },
    )
    .await
    .unwrap()
}

// ---------- 阿里云：订阅 → 确认 → 退订完整流程 ----------

#[tokio::test]
async fn aliyun_subscribe_confirm_and_unsubscribe_flow() {
    let (endpoint, captured) = spawn_mock(r#"{"RequestId":"req-1","EnvId":"env-1"}"#).await;
    let cfg = test_config("sub-aliyun-flow");
    let pool = db::init(&cfg.data_dir).await.unwrap();
    configure_aliyun(&pool, &endpoint).await;
    taxonomy::create_category(&pool, "技术", "tech", 0)
        .await
        .unwrap();
    let (addr, client) = start_server_with_cfg(cfg).await;
    let base = format!("http://{addr}");

    // 订阅页展示邮件订阅表单
    let html = client
        .get(format!("{base}/subscribe"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        html.contains("name=\"email\""),
        "订阅页应有邮箱输入框: {html}"
    );
    assert!(html.contains("name=\"scope\""), "订阅页应有订阅范围选择");
    assert!(
        html.contains("data-scope-group=\"category\""),
        "范围选项应包含分类分组"
    );
    assert!(html.contains("<span>技术</span>"), "分类分组应列出分类名");

    // 提交订阅 → 302 回订阅页提示查收确认邮件
    let res = client
        .post(format!("{base}/subscribe/email"))
        .form(&[
            ("email", "Reader@Example.com "),
            ("scope", "category:tech"),
            ("agree", "1"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
    let loc = res
        .headers()
        .get("location")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert_eq!(loc, "/subscribe?notice=check_email");

    // 模拟服务端已收到阿里云 SingleSendMail 表单请求
    let reqs = captured.lock().unwrap().clone();
    assert_eq!(reqs.len(), 1, "应发送一封确认邮件");
    let pairs = parse_aliyun_form(&reqs[0].body);
    assert_eq!(form_value(&pairs, "Action"), "SingleSendMail");
    assert_eq!(form_value(&pairs, "Version"), "2015-11-23");
    assert_eq!(form_value(&pairs, "AccountName"), "noreply@example.com");
    assert_eq!(form_value(&pairs, "ToAddress"), "reader@example.com");
    assert_eq!(form_value(&pairs, "FromAlias"), "测试博客");
    assert!(form_value(&pairs, "Subject").contains("请确认订阅"));
    assert!(!form_value(&pairs, "Signature").is_empty());
    let html_body = form_value(&pairs, "HtmlBody");
    assert!(
        html_body.contains("https://example.test/theme/modern/static/brand/avatar.png"),
        "确认邮件正文应带品牌头像: {html_body}"
    );
    let marker = "/subscribe/confirm?token=";
    let start = html_body.find(marker).expect("确认邮件应含确认链接") + marker.len();
    let token: String = html_body[start..]
        .chars()
        .take_while(|c| c.is_ascii_hexdigit())
        .collect();
    assert!(!token.is_empty());

    // 待确认状态（邮箱已规范化小写）
    let sub = subscriptions::get_subscriber(&pool, 1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sub.email, "reader@example.com");
    assert_eq!(sub.scope, "category:tech");
    assert_eq!(sub.status, "pending");

    // 60 秒内重复提交不再发信（防刷）
    let res = client
        .post(format!("{base}/subscribe/email"))
        .form(&[
            ("email", "reader@example.com"),
            ("scope", "category:tech"),
            ("agree", "1"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
    assert_eq!(
        res.headers().get("location").unwrap().to_str().unwrap(),
        "/subscribe?notice=check_email"
    );
    assert_eq!(
        captured.lock().unwrap().len(),
        1,
        "冷却期内不重复发确认邮件"
    );

    // 点击确认链接 → active
    let res = client
        .get(format!("{base}/subscribe/confirm?token={token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
    assert_eq!(
        res.headers().get("location").unwrap().to_str().unwrap(),
        "/subscribe?notice=confirmed"
    );
    let sub = subscriptions::get_subscriber(&pool, 1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sub.status, "active");
    assert!(sub.confirmed_at.is_some());

    // 再次点击 → 仍提示已确认
    let res = client
        .get(format!("{base}/subscribe/confirm?token={token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        res.headers().get("location").unwrap().to_str().unwrap(),
        "/subscribe?notice=confirmed"
    );

    // 已确认后重复订阅 → already，不发邮件
    let res = client
        .post(format!("{base}/subscribe/email"))
        .form(&[
            ("email", "reader@example.com"),
            ("scope", "category:tech"),
            ("agree", "1"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(
        res.headers().get("location").unwrap().to_str().unwrap(),
        "/subscribe?notice=already"
    );
    assert_eq!(captured.lock().unwrap().len(), 1);

    // 订阅页展示提示文案
    let html = client
        .get(format!("{base}/subscribe?notice=confirmed"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains("订阅成功"));

    // 退订链接
    let res = client
        .get(format!(
            "{base}/subscribe/unsubscribe?token={}",
            sub.unsubscribe_token
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
    assert_eq!(
        res.headers().get("location").unwrap().to_str().unwrap(),
        "/subscribe?notice=unsubscribed"
    );
    let sub = subscriptions::get_subscriber(&pool, 1)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sub.status, "unsubscribed");
    assert!(sub.unsubscribed_at.is_some());

    // 无效令牌
    for uri in [
        "/subscribe/confirm?token=nope",
        "/subscribe/unsubscribe?token=nope",
        "/subscribe/confirm",
    ] {
        let res = client.get(format!("{base}{uri}")).send().await.unwrap();
        assert_eq!(res.status(), 302);
        assert_eq!(
            res.headers().get("location").unwrap().to_str().unwrap(),
            "/subscribe?notice=invalid",
            "{uri} 应提示链接无效"
        );
    }
}

/// 多选订阅范围：同一分组内多选 → 一封确认邮件 → 一个链接同时激活；
/// 勾选「全部文章」时其它范围被忽略；分类与专栏互斥；确认「全部文章」后清理其它范围。
#[tokio::test]
async fn multi_select_scopes_share_one_confirmation() {
    let (endpoint, captured) = spawn_mock(r#"{"RequestId":"req-1"}"#).await;
    let cfg = test_config("sub-multi-scope");
    let pool = db::init(&cfg.data_dir).await.unwrap();
    configure_aliyun(&pool, &endpoint).await;
    taxonomy::create_category(&pool, "技术", "tech", 0)
        .await
        .unwrap();
    taxonomy::create_category(&pool, "生活", "life", 1)
        .await
        .unwrap();
    columns::create_column(&pool, "专栏甲", "col-a", 0, "描述")
        .await
        .unwrap();
    let (addr, client) = start_server_with_cfg(cfg).await;
    let base = format!("http://{addr}");

    // 订阅页范围按「全部 / 分类 / 专栏」层级渲染为复选框（组间互斥由前端脚本控制）
    let html = client
        .get(format!("{base}/subscribe"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(
        html.contains(
            "type=\"checkbox\" name=\"scope\" value=\"category:tech\" data-group=\"category\""
        ),
        "范围应渲染为带分组标记的复选框: {html}"
    );
    assert!(
        html.contains("data-scope-group=\"all\""),
        "应有全部文章分组"
    );
    assert!(
        html.contains("data-scope-group=\"category\""),
        "应有分类分组"
    );
    assert!(html.contains("data-scope-group=\"column\""), "应有专栏分组");
    assert!(
        html.contains("type=\"checkbox\" name=\"scope\" value=\"all\" data-group=\"all\" checked"),
        "默认选中全部文章"
    );

    // 同时勾选两个分类 → 只发一封确认邮件
    let res = client
        .post(format!("{base}/subscribe/email"))
        .form(&[
            ("email", "multi@example.com"),
            ("scope", "category:tech"),
            ("scope", "category:life"),
            ("agree", "1"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
    assert_eq!(
        res.headers().get("location").unwrap().to_str().unwrap(),
        "/subscribe?notice=check_email"
    );
    let reqs = captured.lock().unwrap().clone();
    assert_eq!(reqs.len(), 1, "多选范围只发一封确认邮件");
    let pairs = parse_aliyun_form(&reqs[0].body);
    let html_body = form_value(&pairs, "HtmlBody").to_string();
    assert!(html_body.contains("分类：技术"), "确认邮件应列出技术分类");
    assert!(html_body.contains("分类：生活"), "确认邮件应列出生活分类");
    let marker = "/subscribe/confirm?token=";
    let start = html_body.find(marker).expect("确认邮件应含确认链接") + marker.len();
    let token: String = html_body[start..]
        .chars()
        .take_while(|c| c.is_ascii_hexdigit())
        .collect();
    assert!(!token.is_empty());

    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT scope, status, confirm_group FROM subscribers WHERE email = 'multi@example.com' ORDER BY scope",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].0, "category:life");
    assert_eq!(rows[1].0, "category:tech");
    assert!(rows.iter().all(|r| r.1 == "pending"));
    assert!(rows.iter().all(|r| r.2 == token), "同组共用确认令牌");

    // 分类与专栏互斥：同时提交两类范围被拒绝
    let res = client
        .post(format!("{base}/subscribe/email"))
        .form(&[
            ("email", "mixed@example.com"),
            ("scope", "category:tech"),
            ("scope", "column:col-a"),
            ("agree", "1"),
        ])
        .send()
        .await
        .unwrap();
    let loc = res.headers().get("location").unwrap().to_str().unwrap();
    assert!(
        pct_decode(loc).contains("只能选择其中一类"),
        "分类与专栏应互斥: {loc}"
    );
    let mixed: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM subscribers WHERE email = 'mixed@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(mixed, 0, "被拒绝的提交不应写入订阅者");
    assert_eq!(captured.lock().unwrap().len(), 1, "被拒绝的提交不应发信");

    // 点击确认链接：两个范围一次全部激活
    let res = client
        .get(format!("{base}/subscribe/confirm?token={token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        res.headers().get("location").unwrap().to_str().unwrap(),
        "/subscribe?notice=confirmed"
    );
    let active: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM subscribers WHERE email = 'multi@example.com' AND status = 'active'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(active, 2, "两个范围应同时激活");

    // 再次点击确认链接 → 已确认
    let res = client
        .get(format!("{base}/subscribe/confirm?token={token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        res.headers().get("location").unwrap().to_str().unwrap(),
        "/subscribe?notice=confirmed"
    );

    // 勾选「全部文章」+ 其它范围：只保留全部文章
    let res = client
        .post(format!("{base}/subscribe/email"))
        .form(&[
            ("email", "multi@example.com"),
            ("scope", "all"),
            ("scope", "category:tech"),
            ("agree", "1"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(
        res.headers().get("location").unwrap().to_str().unwrap(),
        "/subscribe?notice=check_email"
    );
    let reqs = captured.lock().unwrap().clone();
    assert_eq!(reqs.len(), 2);
    let pairs = parse_aliyun_form(&reqs[1].body);
    let html_body = form_value(&pairs, "HtmlBody").to_string();
    let start = html_body.find(marker).expect("确认邮件应含确认链接") + marker.len();
    let all_token: String = html_body[start..]
        .chars()
        .take_while(|c| c.is_ascii_hexdigit())
        .collect();
    let pending_scopes: Vec<String> = sqlx::query_scalar(
        "SELECT scope FROM subscribers WHERE email = 'multi@example.com' AND status = 'pending'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(pending_scopes, vec!["all".to_string()]);

    // 确认「全部文章」后，该邮箱其它范围被清理
    let res = client
        .get(format!("{base}/subscribe/confirm?token={all_token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        res.headers().get("location").unwrap().to_str().unwrap(),
        "/subscribe?notice=confirmed"
    );
    let remaining: Vec<String> = sqlx::query_scalar(
        "SELECT scope FROM subscribers WHERE email = 'multi@example.com' ORDER BY scope",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(remaining, vec!["all".to_string()]);
}

/// 同一邮箱订阅了多个会命中文章的范围时，发文通知按邮箱去重只发一封。
#[tokio::test]
async fn notify_dedupes_same_email_across_scopes() {
    let (endpoint, captured) = spawn_mock(r#"{"Response":{"RequestId":"req-1"}}"#).await;
    let cfg = test_config("sub-dedupe-email");
    let pool = db::init(&cfg.data_dir).await.unwrap();
    configure_tencent(&pool, &endpoint, "100").await;
    let tech = taxonomy::create_category(&pool, "技术", "tech", 0)
        .await
        .unwrap();
    insert_subscriber(&pool, "dup@example.com", "all", "active").await;
    insert_subscriber(&pool, "dup@example.com", "category:tech", "active").await;
    insert_subscriber(&pool, "other@example.com", "category:tech", "active").await;
    let post = create_post(
        &pool,
        "去重测试",
        PostStatus::Published,
        PostType::Post,
        Some(tech.id),
        None,
    )
    .await;
    let summary = subscriptions::notify_post_published(&pool, &cfg, &post)
        .await
        .unwrap();
    assert_eq!(summary.matched, 2, "按邮箱去重后两个收件人");
    assert_eq!(summary.sent, 2);
    assert_eq!(captured.lock().unwrap().len(), 2);
}

// ---------- 表单校验与过期确认 ----------

#[tokio::test]
async fn subscribe_validation_errors_redirect_with_message() {
    let (endpoint, captured) = spawn_mock(r#"{"RequestId":"req-1"}"#).await;
    let cfg = test_config("sub-validation");
    let pool = db::init(&cfg.data_dir).await.unwrap();
    configure_aliyun(&pool, &endpoint).await;
    let (addr, client) = start_server_with_cfg(cfg).await;
    let base = format!("http://{addr}");

    let cases = [
        ("bad-email", "all", "1", "邮箱"),
        ("ok@example.com", "all", "0", "同意"),
        ("ok@example.com", "category:nope", "1", "订阅范围不存在"),
    ];
    for (email, scope, agree, expect) in cases {
        let res = client
            .post(format!("{base}/subscribe/email"))
            .form(&[("email", email), ("scope", scope), ("agree", agree)])
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 302);
        let loc = res
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(loc.starts_with("/subscribe?error="), "应带错误跳回: {loc}");
        assert!(
            pct_decode(&loc).contains(expect),
            "错误提示应包含 {expect}: {loc}"
        );
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM subscribers")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0, "校验失败不应写入订阅者");
    assert!(captured.lock().unwrap().is_empty(), "校验失败不应发信");

    // 未开启邮件订阅时提交 → 报错（不写库）
    settings::set(&pool, "email_sub_enabled", "0")
        .await
        .unwrap();
    let res = client
        .post(format!("{base}/subscribe/email"))
        .form(&[
            ("email", "ok@example.com"),
            ("scope", "all"),
            ("agree", "1"),
        ])
        .send()
        .await
        .unwrap();
    let loc = res.headers().get("location").unwrap().to_str().unwrap();
    assert!(pct_decode(loc).contains("邮件订阅未开启"), "{loc}");

    // 确认链接 48 小时过期
    settings::set(&pool, "email_sub_enabled", "1")
        .await
        .unwrap();
    let old = (Utc::now() - Duration::hours(49)).to_rfc3339_opts(SecondsFormat::Secs, true);
    sqlx::query(
        "INSERT INTO subscribers(email, scope, status, token, unsubscribe_token, created_at) \
         VALUES ('expired@example.com', 'all', 'pending', 'expired-token', 'expired-unsub', ?)",
    )
    .bind(&old)
    .execute(&pool)
    .await
    .unwrap();
    let res = client
        .get(format!("{base}/subscribe/confirm?token=expired-token"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        res.headers().get("location").unwrap().to_str().unwrap(),
        "/subscribe?notice=expired"
    );
}

/// 只有邮件订阅开启、RSS 关闭时订阅页仍可访问，且只显示邮件表单。
#[tokio::test]
async fn subscribe_page_available_when_only_email_enabled() {
    let cfg = test_config("sub-only-email");
    let pool = db::init(&cfg.data_dir).await.unwrap();
    settings::set(&pool, "rss_enabled", "0").await.unwrap();
    settings::set(&pool, "email_sub_enabled", "1")
        .await
        .unwrap();
    let (addr, client) = start_server_with_cfg(cfg).await;
    let base = format!("http://{addr}");
    let res = client
        .get(format!("{base}/subscribe"))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let html = res.text().await.unwrap();
    assert!(html.contains("name=\"email\""), "应显示邮件订阅表单");
    assert!(!html.contains("/feed.xml"), "RSS 关闭时不显示订阅源");
}

// ---------- 腾讯云：发文通知（范围匹配 / 去重 / 跳过状态） ----------

#[tokio::test]
async fn tencent_notify_matches_scopes_and_dedupes() {
    let (endpoint, captured) =
        spawn_mock(r#"{"Response":{"RequestId":"req-1","MessageId":"msg-1"}}"#).await;
    let cfg = test_config("sub-tencent-notify");
    let pool = db::init(&cfg.data_dir).await.unwrap();
    configure_tencent(&pool, &endpoint, "100").await;
    let tech = taxonomy::create_category(&pool, "技术", "tech", 0)
        .await
        .unwrap();
    let life = taxonomy::create_category(&pool, "生活", "life", 1)
        .await
        .unwrap();
    let col = columns::create_column(&pool, "专栏甲", "col-a", 0, "描述")
        .await
        .unwrap();

    let (_, unsub_a) = insert_subscriber(&pool, "a@example.com", "all", "active").await;
    insert_subscriber(&pool, "b@example.com", "category:tech", "active").await;
    insert_subscriber(&pool, "c@example.com", "column:col-a", "active").await;
    insert_subscriber(&pool, "d@example.com", "category:life", "active").await;
    insert_subscriber(&pool, "e@example.com", "all", "unsubscribed").await;
    insert_subscriber(&pool, "f@example.com", "all", "pending").await;

    let post = create_post(
        &pool,
        "技术专栏新文章",
        PostStatus::Published,
        PostType::Post,
        Some(tech.id),
        Some(col.id),
    )
    .await;

    let summary = subscriptions::notify_post_published(&pool, &cfg, &post)
        .await
        .unwrap();
    assert_eq!(summary.matched, 3, "全部 + 分类 + 专栏三个活跃订阅者");
    assert_eq!(summary.sent, 3);
    assert_eq!(summary.failed, 0);
    assert_eq!(summary.skipped, 0);

    let reqs = captured.lock().unwrap().clone();
    assert_eq!(reqs.len(), 3);
    let mut recipients = Vec::new();
    for r in &reqs {
        assert_eq!(
            r.headers.get("x-tc-action").unwrap().to_str().unwrap(),
            "SendEmail"
        );
        assert_eq!(
            r.headers.get("x-tc-version").unwrap().to_str().unwrap(),
            "2020-10-02"
        );
        assert_eq!(
            r.headers.get("x-tc-region").unwrap().to_str().unwrap(),
            "ap-guangzhou"
        );
        assert!(
            r.headers
                .get("authorization")
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("TC3-HMAC-SHA256 Credential=testid/")
        );
        let body: serde_json::Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(body["FromEmailAddress"], "noreply@example.com");
        let to = body["Destination"][0].as_str().unwrap().to_string();
        assert!(body["Subject"].as_str().unwrap().contains("技术专栏新文章"));
        assert!(
            body.get("Content").is_none(),
            "Simple 应在顶层（不是 Content.Simple）"
        );
        let html_b64 = body["Simple"]["Html"].as_str().unwrap();
        let html = String::from_utf8(STANDARD.decode(html_b64).unwrap()).unwrap();
        assert!(
            html.contains(&format!("/post/{}", post.uuid)),
            "邮件正文应含文章链接: {html}"
        );
        assert!(
            html.contains("/subscribe/unsubscribe?token="),
            "邮件正文应含退订链接: {html}"
        );
        assert!(
            html.contains("https://example.test/theme/modern/static/brand/avatar.png"),
            "通知邮件正文应带品牌头像: {html}"
        );
        if to == "a@example.com" {
            assert!(
                html.contains(&unsub_a),
                "全部订阅者的退订链接应是其专属令牌"
            );
        }
        recipients.push(to);
    }
    recipients.sort();
    assert_eq!(
        recipients,
        vec![
            "a@example.com".to_string(),
            "b@example.com".to_string(),
            "c@example.com".to_string()
        ]
    );

    // 发送记录：3 条成功
    let sent: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM subscriber_deliveries WHERE post_id = ? AND status = 'sent'",
    )
    .bind(post.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(sent, 3);

    // 同一文章再次触发 → 去重，不再发信
    let summary = subscriptions::notify_post_published(&pool, &cfg, &post)
        .await
        .unwrap();
    assert_eq!(summary.matched, 3);
    assert_eq!(summary.sent, 0);
    assert_eq!(summary.skipped, 3);
    assert_eq!(captured.lock().unwrap().len(), 3);

    // 页面 / 草稿不触发通知
    let page = create_post(
        &pool,
        "独立页面",
        PostStatus::Published,
        PostType::Page,
        Some(tech.id),
        Some(col.id),
    )
    .await;
    let summary = subscriptions::notify_post_published(&pool, &cfg, &page)
        .await
        .unwrap();
    assert_eq!(summary.matched, 0);
    let draft = create_post(
        &pool,
        "草稿文章",
        PostStatus::Draft,
        PostType::Post,
        Some(tech.id),
        Some(col.id),
    )
    .await;
    let summary = subscriptions::notify_post_published(&pool, &cfg, &draft)
        .await
        .unwrap();
    assert_eq!(summary.matched, 0);
    assert_eq!(captured.lock().unwrap().len(), 3);

    // 另一分类文章只命中「全部」订阅者
    let other = create_post(
        &pool,
        "生活文章",
        PostStatus::Published,
        PostType::Post,
        Some(life.id),
        None,
    )
    .await;
    let summary = subscriptions::notify_post_published(&pool, &cfg, &other)
        .await
        .unwrap();
    assert_eq!(summary.matched, 2, "全部 + 该分类订阅者");
    assert_eq!(summary.sent, 2);
    let reqs = captured.lock().unwrap().clone();
    assert_eq!(reqs.len(), 5);
    let mut emails: Vec<String> = reqs[3..]
        .iter()
        .map(|r| {
            let body: serde_json::Value = serde_json::from_str(&r.body).unwrap();
            body["Destination"][0].as_str().unwrap().to_string()
        })
        .collect();
    emails.sort();
    assert_eq!(
        emails,
        vec!["a@example.com".to_string(), "d@example.com".to_string()]
    );
}

// ---------- 腾讯云 SES：模板发送（未开通自定义发送内容权限时只能走 Template） ----------

#[tokio::test]
async fn tencent_templates_drive_confirm_notify_and_test_send() {
    let (endpoint, captured) =
        spawn_mock(r#"{"Response":{"RequestId":"req-1","MessageId":"msg-1"}}"#).await;
    let cfg = test_config("sub-tencent-template");
    let pool = db::init(&cfg.data_dir).await.unwrap();
    configure_tencent(&pool, &endpoint, "100").await;
    taxonomy::create_category(&pool, "技术", "tech", 0)
        .await
        .unwrap();
    for (k, v) in [
        ("email_from_name", "测试博客"),
        ("email_template_confirm", "245492"),
        ("email_template_notify", "245493"),
        ("email_template_test", "245494"),
    ] {
        settings::set(&pool, k, v).await.unwrap();
    }
    let (addr, client) = start_server_with_cfg(cfg.clone()).await;
    let base = format!("http://{addr}");

    // 订阅确认邮件：走模板 245492，FromEmailAddress 带发件人别名，不再带 Simple
    let res = client
        .post(format!("{base}/subscribe/email"))
        .form(&[
            ("email", "t@example.com"),
            ("scope", "category:tech"),
            ("agree", "1"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
    let reqs = captured.lock().unwrap().clone();
    assert_eq!(reqs.len(), 1, "应发送一封确认邮件");
    let body: serde_json::Value = serde_json::from_str(&reqs[0].body).unwrap();
    assert_eq!(body["FromEmailAddress"], "测试博客 <noreply@example.com>");
    assert!(body.get("Simple").is_none(), "模板模式下不应带 Simple");
    assert_eq!(body["Template"]["TemplateID"], 245492);
    assert!(
        body["Template"]["TemplateData"].is_string(),
        "TemplateData 应是 JSON 字符串"
    );
    let data: serde_json::Value =
        serde_json::from_str(body["Template"]["TemplateData"].as_str().unwrap()).unwrap();
    assert_eq!(data["site"], "我的博客");
    assert_eq!(data["label"], "分类：技术");
    let confirm_group: String =
        sqlx::query_scalar("SELECT confirm_group FROM subscribers WHERE email = 't@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(data["token"], confirm_group.as_str());
    assert_eq!(confirm_group.len(), 48);

    // 测试邮件：走模板 245494，只带 site 变量
    subscriptions::send_test_email(&pool, &cfg, "t@example.com")
        .await
        .unwrap();
    let reqs = captured.lock().unwrap().clone();
    assert_eq!(reqs.len(), 2);
    let body: serde_json::Value = serde_json::from_str(&reqs[1].body).unwrap();
    assert_eq!(body["FromEmailAddress"], "测试博客 <noreply@example.com>");
    assert!(body.get("Simple").is_none());
    assert_eq!(body["Template"]["TemplateID"], 245494);
    let data: serde_json::Value =
        serde_json::from_str(body["Template"]["TemplateData"].as_str().unwrap()).unwrap();
    assert_eq!(data["site"], "我的博客");

    // 发文通知：走模板 245493；超长摘要被裁到 TemplateData ≤ 800 字节，关键字段完好
    insert_subscriber(&pool, "reader@example.com", "all", "active").await;
    let post = posts::create_post(
        &pool,
        NewPost {
            title: "模板通知文章".into(),
            content_md: "正文内容用于通知邮件摘要".into(),
            excerpt: Some("长".repeat(500)),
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
    let summary = subscriptions::notify_post_published(&pool, &cfg, &post)
        .await
        .unwrap();
    assert_eq!(summary.sent, 1);
    let reqs = captured.lock().unwrap().clone();
    assert_eq!(reqs.len(), 3);
    let body: serde_json::Value = serde_json::from_str(&reqs[2].body).unwrap();
    assert_eq!(body["FromEmailAddress"], "测试博客 <noreply@example.com>");
    assert!(body.get("Simple").is_none());
    assert_eq!(body["Template"]["TemplateID"], 245493);
    let td = body["Template"]["TemplateData"].as_str().unwrap();
    assert!(
        td.len() <= hancic::services::email::TENCENT_TEMPLATE_DATA_MAX,
        "TemplateData 超过上限: {} 字节",
        td.len()
    );
    let data: serde_json::Value = serde_json::from_str(td).unwrap();
    assert_eq!(data["site"], "我的博客");
    assert_eq!(data["label"], "全部文章");
    assert_eq!(data["title"], "模板通知文章");
    assert_eq!(data["uuid"], post.uuid.as_str());
    let unsub: String = sqlx::query_scalar(
        "SELECT unsubscribe_token FROM subscribers WHERE email = 'reader@example.com'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(data["unsubscribe_token"], unsub.as_str());
    assert!(
        !data["summary"].as_str().unwrap().is_empty(),
        "超长摘要应保留截断后的非空前缀"
    );
}

// ---------- 每日发送上限 ----------

#[tokio::test]
async fn notify_respects_daily_limit() {
    let (endpoint, captured) = spawn_mock(r#"{"Response":{"RequestId":"req-1"}}"#).await;
    let cfg = test_config("sub-daily-limit");
    let pool = db::init(&cfg.data_dir).await.unwrap();
    configure_tencent(&pool, &endpoint, "2").await;
    for i in 0..3 {
        insert_subscriber(&pool, &format!("u{i}@example.com"), "all", "active").await;
    }
    let post = create_post(
        &pool,
        "上限测试",
        PostStatus::Published,
        PostType::Post,
        None,
        None,
    )
    .await;
    let summary = subscriptions::notify_post_published(&pool, &cfg, &post)
        .await
        .unwrap();
    assert_eq!(summary.matched, 3);
    assert_eq!(summary.sent, 2);
    assert_eq!(summary.skipped, 1);
    assert_eq!(captured.lock().unwrap().len(), 2);

    // 上限已用尽：新文章不再发送
    let post2 = create_post(
        &pool,
        "上限测试 2",
        PostStatus::Published,
        PostType::Post,
        None,
        None,
    )
    .await;
    let summary = subscriptions::notify_post_published(&pool, &cfg, &post2)
        .await
        .unwrap();
    assert_eq!(summary.matched, 3);
    assert_eq!(summary.sent, 0);
    assert_eq!(summary.skipped, 3);
    assert_eq!(captured.lock().unwrap().len(), 2);
}

// ---------- 发布钩子：后台与 REST API 发布草稿 → 异步通知 ----------

async fn wait_deliveries(pool: &Db, post_id: i64, expected: i64) {
    for _ in 0..100 {
        let n: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM subscriber_deliveries WHERE post_id = ?")
                .bind(post_id)
                .fetch_one(pool)
                .await
                .unwrap();
        if n >= expected {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("等待文章 #{post_id} 的投递记录超时");
}

#[tokio::test]
async fn publishing_via_admin_and_api_triggers_notification() {
    let (endpoint, captured) = spawn_mock(r#"{"RequestId":"req-1"}"#).await;
    let cfg = test_config("sub-publish-hooks");
    let pool = db::init(&cfg.data_dir).await.unwrap();
    hancic::auth::set_password(&pool, common::TEST_PASSWORD)
        .await
        .unwrap();
    configure_aliyun(&pool, &endpoint).await;
    insert_subscriber(&pool, "reader@example.com", "all", "active").await;
    let (addr, client) = start_server_with_cfg(cfg).await;
    let base = format!("http://{addr}");
    assert!(common::login_admin(&client, &addr).await);

    // 1) REST API 直接创建已发布文章
    let res = client
        .post(format!("{base}/api/posts"))
        .json(&serde_json::json!({
            "title": "API 发布文章",
            "content_md": "正文",
            "status": "published"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 201);
    let body: serde_json::Value = res.json().await.unwrap();
    let api_post_id = body["data"]["id"].as_i64().unwrap();
    wait_deliveries(&pool, api_post_id, 1).await;
    assert_eq!(captured.lock().unwrap().len(), 1);

    // 2) REST API 先存草稿、再 PATCH 发布 → 发布时通知
    let res = client
        .post(format!("{base}/api/posts"))
        .json(&serde_json::json!({
            "title": "API 草稿转发布",
            "content_md": "正文",
            "status": "draft"
        }))
        .send()
        .await
        .unwrap();
    let body: serde_json::Value = res.json().await.unwrap();
    let draft_id = body["data"]["id"].as_i64().unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(captured.lock().unwrap().len(), 1, "草稿不触发通知");

    let res = client
        .patch(format!("{base}/api/posts/{draft_id}"))
        .json(&serde_json::json!({ "status": "published" }))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    wait_deliveries(&pool, draft_id, 1).await;
    assert_eq!(captured.lock().unwrap().len(), 2);

    // 已发布文章再次 PATCH（非发布转换）不重复通知
    let res = client
        .patch(format!("{base}/api/posts/{draft_id}"))
        .json(&serde_json::json!({ "title": "改个标题" }))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    assert_eq!(
        captured.lock().unwrap().len(),
        2,
        "已发布文章编辑不重复通知"
    );

    // 3) 后台表单直接发布
    let html = client
        .get(format!("{base}/admin/posts/new"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let csrf = extract_csrf(&html);
    let res = client
        .post(format!("{base}/admin/posts"))
        .form(&[
            ("title", "后台发布文章"),
            ("content_md", "正文"),
            ("status", "published"),
            ("post_type", "post"),
            ("csrf", csrf.as_str()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
    let admin_post_id: i64 =
        sqlx::query_scalar("SELECT id FROM posts WHERE title = '后台发布文章'")
            .fetch_one(&pool)
            .await
            .unwrap();
    wait_deliveries(&pool, admin_post_id, 1).await;
    assert_eq!(captured.lock().unwrap().len(), 3);

    // 后台编辑草稿 → 发布（POST /admin/posts/{id}/update）
    let draft2 = create_post(
        &pool,
        "后台草稿转发布",
        PostStatus::Draft,
        PostType::Post,
        None,
        None,
    )
    .await;
    let html = client
        .get(format!("{base}/admin/posts/{}/edit", draft2.id))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let csrf = extract_csrf(&html);
    let res = client
        .post(format!("{base}/admin/posts/{}/update", draft2.id))
        .form(&[
            ("title", "后台草稿转发布"),
            ("content_md", "正文"),
            ("status", "published"),
            ("post_type", "post"),
            ("category_id", ""),
            ("column_id", ""),
            ("tags", ""),
            ("csrf", csrf.as_str()),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 302);
    wait_deliveries(&pool, draft2.id, 1).await;
    assert_eq!(captured.lock().unwrap().len(), 4);
}

/// 邮件订阅关闭或推送未配置时不发信。
#[tokio::test]
async fn notify_skips_when_disabled_or_unconfigured() {
    let cfg = test_config("sub-notify-skip");
    let pool = db::init(&cfg.data_dir).await.unwrap();
    insert_subscriber(&pool, "reader@example.com", "all", "active").await;
    let post = create_post(
        &pool,
        "跳过测试",
        PostStatus::Published,
        PostType::Post,
        None,
        None,
    )
    .await;

    // 默认关闭
    let summary = subscriptions::notify_post_published(&pool, &cfg, &post)
        .await
        .unwrap();
    assert_eq!(summary.matched, 0);

    // 开启但未配置凭据
    settings::set(&pool, "email_sub_enabled", "1")
        .await
        .unwrap();
    let summary = subscriptions::notify_post_published(&pool, &cfg, &post)
        .await
        .unwrap();
    assert_eq!(summary.matched, 0);
    assert_eq!(summary.sent, 0);

    // 配置完整但服务端返回错误 → 记 failed
    let (endpoint, _captured) =
        spawn_mock(r#"{"Code":"InvalidAccessKeyId.NotFound","Message":"bad key"}"#).await;
    configure_aliyun(&pool, &endpoint).await;
    let summary = subscriptions::notify_post_published(&pool, &cfg, &post)
        .await
        .unwrap();
    assert_eq!(summary.matched, 1);
    assert_eq!(summary.sent, 0);
    assert_eq!(summary.failed, 1);
    let (status, error): (String, String) = sqlx::query_as(
        "SELECT status, error FROM subscriber_deliveries WHERE post_id = ? ORDER BY id DESC LIMIT 1",
    )
    .bind(post.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(status, "failed");
    assert!(error.contains("InvalidAccessKeyId.NotFound"), "{error}");
}
