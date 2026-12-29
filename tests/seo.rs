//! SEO 与 AI 可引用性集成测试：robots.txt / sitemap.xml / llms.txt、
//! 页面 `<title>` / meta description / JSON-LD、AI 引荐与 AI 爬虫统计。

mod common;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use common::test_app;
use hancic::db;
use hancic::models::{PostStatus, PostType};
use hancic::services::posts::{self, NewPost};
use hancic::services::{columns, settings, taxonomy};
use tower::ServiceExt;

async fn get(app: &axum::Router, uri: &str) -> (StatusCode, HeaderMap, String) {
    let res = app
        .clone()
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = axum::body::to_bytes(res.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap()
        .to_vec();
    (
        status,
        headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

#[allow(clippy::too_many_arguments)]
async fn create_post(
    pool: &db::Db,
    title: &str,
    slug: &str,
    status: PostStatus,
    post_type: PostType,
) -> hancic::models::Post {
    posts::create_post(
        pool,
        NewPost {
            title: title.into(),
            content_md: "正文内容".into(),
            excerpt: None,
            slug: Some(slug.into()),
            status,
            post_type,
            category_id: None,
            column_id: None,
            tags: vec![],
        },
    )
    .await
    .unwrap()
}

fn content_type(headers: &HeaderMap) -> &str {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
}

#[tokio::test]
async fn robots_txt_allows_ai_crawlers_and_points_to_sitemap() {
    let (app, _pool) = test_app("seo-robots").await;
    let (status, headers, body) = get(&app, "/robots.txt").await;
    assert_eq!(status, StatusCode::OK);
    assert!(content_type(&headers).starts_with("text/plain"));

    assert!(body.contains("User-agent: *"));
    assert!(body.contains("Allow: /"));
    for path in ["/admin", "/api/", "/search", "/subscribe/"] {
        assert!(
            body.contains(&format!("Disallow: {path}")),
            "robots 应屏蔽 {path}: {body}"
        );
    }
    // AI 搜索 / 抓取器显式放行（独立 User-agent 组，必须重复 Allow 与 Disallow）
    for ua in [
        "GPTBot",
        "OAI-SearchBot",
        "ChatGPT-User",
        "ClaudeBot",
        "Claude-User",
        "PerplexityBot",
        "Perplexity-User",
        "Google-Extended",
        "CCBot",
        "Bytespider",
        "meta-externalagent",
    ] {
        assert!(
            body.contains(&format!("User-agent: {ua}\n")),
            "robots 应显式放行 {ua}: {body}"
        );
    }
    assert!(body.contains("Sitemap: https://example.test/sitemap.xml"));
}

#[tokio::test]
async fn sitemap_lists_canonical_slug_urls_with_lastmod() {
    let (app, pool) = test_app("seo-sitemap").await;
    let cat = taxonomy::create_category(&pool, "技术", "tech", 0)
        .await
        .unwrap();
    let col = columns::create_column(&pool, "专栏甲", "col-a", 0, "专栏描述")
        .await
        .unwrap();
    let published = posts::create_post(
        &pool,
        NewPost {
            title: "已发布文章".into(),
            content_md: "正文".into(),
            excerpt: None,
            slug: Some("hello-seo".into()),
            status: PostStatus::Published,
            post_type: PostType::Post,
            category_id: Some(cat.id),
            column_id: Some(col.id),
            tags: vec!["rust".into()],
        },
    )
    .await
    .unwrap();
    create_post(&pool, "关于", "about", PostStatus::Published, PostType::Page).await;
    let draft = create_post(&pool, "草稿文章", "draft-seo", PostStatus::Draft, PostType::Post).await;

    let (status, headers, body) = get(&app, "/sitemap.xml").await;
    assert_eq!(status, StatusCode::OK);
    assert!(content_type(&headers).starts_with("application/xml"));
    assert!(body.contains("<?xml"));

    // 文章：canonical 的 slug 地址 + lastmod
    assert!(body.contains("<loc>https://example.test/post/hello-seo</loc>"));
    assert!(!body.contains(&published.uuid), "sitemap 不应出现 UUID 地址");
    assert!(body.contains("<lastmod>"));
    // 独立页：关于页统一 /about（不与 /page/about 重复）
    assert!(body.contains("<loc>https://example.test/about</loc>"));
    assert!(!body.contains("<loc>https://example.test/page/about</loc>"));
    // 分类 / 专栏 / 标签
    assert!(body.contains("<loc>https://example.test/category/tech</loc>"));
    assert!(body.contains("<loc>https://example.test/column/col-a</loc>"));
    assert!(body.contains("<loc>https://example.test/tag/rust</loc>"));
    // 固定入口页
    for path in ["/archives", "/columns", "/moments", "/trails"] {
        assert!(
            body.contains(&format!("<loc>https://example.test{path}</loc>")),
            "sitemap 应含入口页 {path}"
        );
    }
    // 草稿不进 sitemap
    assert!(!body.contains("draft-seo"), "草稿不应进入 sitemap");
    assert!(!body.contains(&draft.uuid));
}

#[tokio::test]
async fn llms_txt_lists_site_index_for_ai() {
    let (app, pool) = test_app("seo-llms").await;
    let cat = taxonomy::create_category(&pool, "技术", "tech", 0)
        .await
        .unwrap();
    let _ = cat;
    posts::create_post(
        &pool,
        NewPost {
            title: "LLM 文章".into(),
            content_md: "正文".into(),
            excerpt: Some("这是摘要".into()),
            slug: Some("llm-post".into()),
            status: PostStatus::Published,
            post_type: PostType::Post,
            category_id: None,
            column_id: None,
            tags: vec![],
        },
    )
    .await
    .unwrap();
    create_post(&pool, "关于", "about", PostStatus::Published, PostType::Page).await;

    let (status, headers, body) = get(&app, "/llms.txt").await;
    assert_eq!(status, StatusCode::OK);
    assert!(content_type(&headers).starts_with("text/plain"));
    assert!(body.starts_with("# 我的博客"), "llms.txt 以站名标题开头: {body}");
    assert!(body.contains("## 分类"));
    assert!(body.contains("- [技术](https://example.test/category/tech)"));
    assert!(body.contains("## 文章"));
    assert!(
        body.contains("- [LLM 文章](https://example.test/post/llm-post): 这是摘要"),
        "文章条目应指向 canonical slug 地址并带摘要: {body}"
    );
    assert!(body.contains("## 页面"));
    assert!(body.contains("- [关于](https://example.test/about)"));
    assert!(body.contains("## 订阅"));
    assert!(body.contains("https://example.test/feed.xml"));
    assert!(body.contains("https://example.test/atom.xml"));
}

#[tokio::test]
async fn post_page_exposes_title_description_and_blog_posting_json_ld() {
    let (app, pool) = test_app("seo-post-meta").await;
    let cat = taxonomy::create_category(&pool, "技术", "tech", 0)
        .await
        .unwrap();
    posts::create_post(
        &pool,
        NewPost {
            title: "SEO 文章".into(),
            content_md: "正文内容".into(),
            excerpt: Some("文章摘要".into()),
            slug: Some("seo-post".into()),
            status: PostStatus::Published,
            post_type: PostType::Post,
            category_id: Some(cat.id),
            column_id: None,
            tags: vec!["rust".into()],
        },
    )
    .await
    .unwrap();

    let (status, _, html) = get(&app, "/post/seo-post").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("<title>SEO 文章 · 我的博客</title>"), "文章标题应为 page_title");
    assert!(
        html.contains(r#"<meta name="description" content="文章摘要">"#),
        "应输出页面 meta description"
    );
    assert!(html.contains(
        r#"<link rel="canonical" href="https://example.test/post/seo-post">"#
    ));
    assert!(html.contains(r#"<script type="application/ld+json">"#));
    assert!(html.contains(r#""@type":"BlogPosting""#));
    assert!(html.contains(r#""headline":"SEO 文章""#));
    assert!(html.contains(r#""url":"https://example.test/post/seo-post""#));
    assert!(html.contains(r#""articleSection":"技术""#));
    assert!(html.contains(r#""keywords":"rust""#));
    assert!(html.contains(r#""wordCount":"#));
    assert!(html.contains(r#""datePublished":"#));
}

#[tokio::test]
async fn homepage_has_site_title_and_website_json_ld() {
    let (app, _pool) = test_app("seo-home").await;
    let (status, _, html) = get(&app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("<title>我的博客</title>"));
    assert!(html.contains(r#""@type":"WebSite""#));
    assert!(html.contains(r#""name":"我的博客""#));
}

#[tokio::test]
async fn page_and_taxonomy_pages_have_own_title_and_description() {
    let (app, pool) = test_app("seo-page-meta").await;
    taxonomy::create_category(&pool, "技术", "tech", 0)
        .await
        .unwrap();
    create_post(&pool, "关于", "about", PostStatus::Published, PostType::Page).await;

    let (status, _, html) = get(&app, "/about").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("<title>关于 · 我的博客</title>"));
    assert!(html.contains(r#""@type":"WebPage""#));

    let (status, _, html) = get(&app, "/category/tech").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("<title>分类：技术 · 我的博客</title>"));
    assert!(html.contains(r#"<meta name="description" content="「技术」分类下的全部文章。">"#));

    let (status, _, html) = get(&app, "/archives").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("<title>文章归档 · 我的博客</title>"));
}

#[tokio::test]
async fn search_page_is_noindex() {
    let (app, _pool) = test_app("seo-search").await;
    let (status, _, html) = get(&app, "/search?q=rust").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains(r#"<meta name="robots" content="noindex, follow">"#));
    assert!(html.contains("<title>搜索：rust · 我的博客</title>"));
}

/// Google Search Console 的 HTML 标记验证：后台配置 content 值后，
/// 首页与文章页 head 都输出 google-site-verification meta；未配置时不输出。
#[tokio::test]
async fn google_site_verification_meta_rendered_only_when_configured() {
    let (app, pool) = test_app("seo-google-verify").await;
    let (status, _, html) = get(&app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !html.contains("google-site-verification"),
        "未配置验证码时不应输出 meta: {html}"
    );

    let token = "1De0rOgg5qU-kawtj2y-f8ubCC28awBEmS9cs_8oNOY";
    settings::set(&pool, "google_site_verification", token)
        .await
        .unwrap();
    let (status, _, html) = get(&app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        html.contains(&format!(
            r#"<meta name="google-site-verification" content="{token}">"#
        )),
        "配置后首页应输出 google-site-verification meta: {html}"
    );
}

#[test]
fn ai_assistant_referers_are_classified() {
    use hancic::services::stats::classify_referer;
    assert_eq!(classify_referer("https://chatgpt.com/"), "ai_chatgpt");
    assert_eq!(classify_referer("https://chat.openai.com/c/abc"), "ai_chatgpt");
    assert_eq!(classify_referer("https://www.perplexity.ai/search?q=x"), "ai_perplexity");
    assert_eq!(classify_referer("https://claude.ai/chat/123"), "ai_claude");
    assert_eq!(classify_referer("https://gemini.google.com/app"), "ai_gemini");
    assert_eq!(classify_referer("https://copilot.microsoft.com/"), "ai_copilot");
    assert_eq!(classify_referer("https://chat.deepseek.com/"), "ai_deepseek");
    assert_eq!(classify_referer("https://www.doubao.com/chat/"), "ai_doubao");
    assert_eq!(classify_referer("https://www.kimi.com/"), "ai_kimi");
    assert_eq!(classify_referer("https://yuanbao.tencent.com/"), "ai_yuanbao");
    assert_eq!(classify_referer("https://chat.qwen.ai/"), "ai_qwen");
    assert_eq!(classify_referer("https://grok.com/"), "ai_grok");
    // 非 AI：搜索 / 直接访问 / 相似域名
    assert_eq!(classify_referer("https://www.google.com/search?q=x"), "google");
    assert_eq!(classify_referer("https://www.bing.com/search?q=x"), "bing");
    assert_eq!(classify_referer(""), "direct");
    assert_eq!(classify_referer("https://notchatgpt.com/"), "other");
}

/// 写入一条访问记录（与 admin_analytics 测试同一路径）。
async fn insert_view(
    pool: &db::Db,
    post_id: i64,
    ip: &str,
    ua: &str,
    referer: &str,
) {
    let ua_info = hancic::services::ua::parse(ua);
    let ref_info = hancic::services::referer::parse(referer);
    let visitor_id = hancic::db::visitor_fingerprint(ip, ua);
    sqlx::query(
        "INSERT INTO page_views(post_id, ip, ua, referer, source, country, province, city,
                                device, browser, os, ref_domain, ref_path, search_query, visitor_id, bucket)
         VALUES (?, ?, ?, ?, ?, '', '', '', ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(post_id)
    .bind(ip)
    .bind(ua)
    .bind(referer)
    .bind(hancic::services::stats::classify_referer(referer))
    .bind(ua_info.device_type.as_str())
    .bind(&ua_info.browser)
    .bind(&ua_info.os)
    .bind(&ref_info.domain)
    .bind(&ref_info.path)
    .bind(&ref_info.search_query)
    .bind(&visitor_id)
    .bind(ua_info.bucket.as_str())
    .execute(pool)
    .await
    .unwrap();
}

const UA_DESKTOP: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

#[tokio::test]
async fn ai_stats_counts_ai_referrals_and_ai_crawlers_separately() {
    let (_app, pool) = test_app("seo-ai-stats").await;
    let post = create_post(&pool, "统计文章", "ai-stats", PostStatus::Published, PostType::Post)
        .await
        .id;

    // AI 助手引荐（真实访客）：计入 referral_views
    for (ip, referer) in [
        ("1.1.1.1", "https://chatgpt.com/"),
        ("2.2.2.2", "https://www.perplexity.ai/"),
        ("3.3.3.3", "https://claude.ai/chat/abc"),
    ] {
        insert_view(&pool, post, ip, UA_DESKTOP, referer).await;
    }
    // 普通搜索 / 外链：不计入 AI 引荐
    insert_view(&pool, post, "4.4.4.4", UA_DESKTOP, "https://www.google.com/search?q=x").await;
    insert_view(&pool, post, "5.5.5.5", UA_DESKTOP, "https://example.org/").await;

    // AI 爬虫：计入 crawler_views
    for (ip, ua) in [
        ("6.6.6.6", "Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko; compatible; GPTBot/1.2; +https://openai.com/gptbot)"),
        ("7.7.7.7", "Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko; compatible; ClaudeBot/1.0; +claudebot@anthropic.com)"),
        ("8.8.8.8", "Mozilla/5.0 (compatible; PerplexityBot/1.0; +https://perplexity.ai/perplexitybot)"),
    ] {
        insert_view(&pool, post, ip, ua, "").await;
    }
    // 普通爬虫：不计入 AI 爬虫统计
    insert_view(
        &pool,
        post,
        "9.9.9.9",
        "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)",
        "",
    )
    .await;

    let tz = hancic::services::timezone::site_timezone(&pool).await;
    let stats = hancic::services::analytics::ai_stats(&pool, None, None, &tz)
        .await
        .unwrap();
    assert_eq!(stats.referral_views, 3, "AI 引荐应计 3 次真实访问");
    assert_eq!(stats.crawler_views, 3, "AI 爬虫应计 3 次抓取");
}

/// canonical 改成 slug 后，评论线程 URL 仍固定为历史 UUID 地址（已存评论不丢）。
#[tokio::test]
async fn comment_thread_url_stays_on_uuid_while_canonical_is_slug() {
    let mut cfg = common::test_config("seo-comment-thread");
    cfg.comments_site_id = "example.test".into();
    common::copy_recursive(
        &format!("{}/themes", env!("CARGO_MANIFEST_DIR")),
        &cfg.data_dir.join("themes"),
    );
    let pool = db::init(&cfg.data_dir).await.unwrap();
    settings::set(&pool, "comments_enabled", "1").await.unwrap();
    let app = hancic::app(cfg).await.unwrap();
    let post = create_post(&pool, "评论文章", "comment-post", PostStatus::Published, PostType::Post).await;

    let (status, _, html) = get(&app, "/post/comment-post").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains(
        r#"<link rel="canonical" href="https://example.test/post/comment-post">"#
    ));
    assert!(
        html.contains(&format!(
            r#"data-url="https://example.test/post/{}""#,
            post.uuid
        )),
        "评论线程 URL 应固定为历史 UUID 地址: {html}"
    );
    assert!(
        html.contains("if (root.dataset.url) remark_config.url = root.dataset.url;"),
        "remark_config.url 应使用服务端注入的线程 URL"
    );
}
