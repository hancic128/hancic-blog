//! 文章订阅（RSS / Atom）集成测试：订阅源输出、范围过滤、开关联动、主题入口与订阅页。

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
    content: &str,
    status: PostStatus,
    post_type: PostType,
    category_id: Option<i64>,
    column_id: Option<i64>,
    tags: Vec<String>,
) -> String {
    posts::create_post(
        pool,
        NewPost {
            title: title.into(),
            content_md: content.into(),
            excerpt: None,
            slug: None,
            status,
            post_type,
            category_id,
            column_id,
            tags,
        },
    )
    .await
    .unwrap()
    .uuid
}

/// 取文章的 canonical slug（订阅源条目链接用 slug 地址，不再是 uuid）。
async fn slug_of(pool: &db::Db, uuid: &str) -> String {
    posts::get_post_by_uuid(pool, uuid)
        .await
        .unwrap()
        .unwrap()
        .slug
}

fn content_type(headers: &HeaderMap) -> String {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string()
}

#[tokio::test]
async fn rss_and_atom_feeds_render_absolute_links_and_escaped_content() {
    let (app, pool) = test_app("feeds-basic").await;
    let uuid = create_post(
        &pool,
        "订阅测试 <文章> & 符号",
        "## 二级标题\n\n正文包含 **加粗** 与 `代码`。",
        PostStatus::Published,
        PostType::Post,
        None,
        None,
        vec![],
    )
    .await;

    // RSS 2.0
    let (status, headers, body) = get(&app, "/feed.xml").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        content_type(&headers).starts_with("application/rss+xml"),
        "RSS content-type: {}",
        content_type(&headers)
    );
    assert_eq!(
        headers
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("public, max-age=1800")
    );
    assert!(body.contains("<rss version=\"2.0\""));
    assert!(body.contains("<title>我的博客</title>"));
    assert!(body.contains("<link>https://example.test/</link>"));
    assert!(body.contains(
        "<atom:link href=\"https://example.test/feed.xml\" rel=\"self\" type=\"application/rss+xml\"/>"
    ));
    // 标题与摘要做 XML 转义
    assert!(
        body.contains("<title>订阅测试 &lt;文章&gt; &amp; 符号</title>"),
        "RSS 标题应转义: {body}"
    );
    // 条目链接为绝对 URL（site_url + /post/{slug}，canonical 已切到 slug）
    let slug = slug_of(&pool, &uuid).await;
    assert!(body.contains(&format!("<link>https://example.test/post/{slug}</link>")));
    assert!(body.contains(&format!(
        "<guid isPermaLink=\"true\">https://example.test/post/{slug}</guid>"
    )));
    // 正文以 CDATA 输出渲染后的 HTML
    assert!(body.contains("<content:encoded><![CDATA["));
    assert!(body.contains("<h2"));
    assert!(body.contains("<strong>加粗</strong>"));
    assert!(body.contains("<pubDate>"));

    // Atom 1.0
    let (status, headers, body) = get(&app, "/atom.xml").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        content_type(&headers).starts_with("application/atom+xml"),
        "Atom content-type: {}",
        content_type(&headers)
    );
    assert!(body.contains("<feed xmlns=\"http://www.w3.org/2005/Atom\" xml:lang=\"zh-CN\">"));
    assert!(body.contains("<id>https://example.test/atom.xml</id>"));
    assert!(body.contains("<title>订阅测试 &lt;文章&gt; &amp; 符号</title>"));
    assert!(body.contains(&format!(
        "<link href=\"https://example.test/post/{slug}\" rel=\"alternate\" type=\"text/html\"/>"
    )));
    assert!(body.contains(&format!("<id>https://example.test/post/{slug}</id>")));
    assert!(body.contains("<published>"));
    assert!(body.contains("<updated>"));
    assert!(body.contains("<summary type=\"html\">"));
    assert!(body.contains("<content type=\"html\">"));
    // Atom 的 HTML 正文是转义后的文本
    assert!(body.contains("&lt;h2"));

    // 不存在的 slug → 404
    for uri in [
        "/category/nope/feed.xml",
        "/category/nope/atom.xml",
        "/column/nope/feed.xml",
        "/column/nope/atom.xml",
        "/tag/nope/feed.xml",
        "/tag/nope/atom.xml",
    ] {
        let (status, _, _) = get(&app, uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri} 应 404");
    }
}

#[tokio::test]
async fn feeds_are_scoped_and_only_include_published_posts() {
    let (app, pool) = test_app("feeds-scope").await;
    let tech = taxonomy::create_category(&pool, "技术", "tech", 0)
        .await
        .unwrap();
    let outdoor = taxonomy::create_category(&pool, "户外", "outdoor", 1)
        .await
        .unwrap();
    let col = columns::create_column(&pool, "专栏甲", "col-a", 0, "描述")
        .await
        .unwrap();

    let tech_uuid = create_post(
        &pool,
        "技术专栏文章",
        "正文",
        PostStatus::Published,
        PostType::Post,
        Some(tech.id),
        Some(col.id),
        vec!["rust".into()],
    )
    .await;
    let outdoor_uuid = create_post(
        &pool,
        "户外分类文章",
        "正文",
        PostStatus::Published,
        PostType::Post,
        Some(outdoor.id),
        None,
        vec!["徒步".into()],
    )
    .await;
    create_post(
        &pool,
        "独立页面不应进订阅",
        "正文",
        PostStatus::Published,
        PostType::Page,
        Some(tech.id),
        Some(col.id),
        vec!["rust".into()],
    )
    .await;
    create_post(
        &pool,
        "草稿不应进订阅",
        "正文",
        PostStatus::Draft,
        PostType::Post,
        Some(tech.id),
        Some(col.id),
        vec!["rust".into()],
    )
    .await;

    // 全站：两条已发布普通文章，不含页面 / 草稿
    let (status, _, body) = get(&app, "/feed.xml").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("技术专栏文章"));
    assert!(body.contains("户外分类文章"));
    assert!(!body.contains("独立页面不应进订阅"));
    assert!(!body.contains("草稿不应进订阅"));

    // 分类：仅该分类的已发布文章，频道标题/主页/自链接指向分类
    let (status, _, body) = get(&app, "/category/tech/feed.xml").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("技术专栏文章"));
    assert!(!body.contains("户外分类文章"));
    assert!(body.contains("<title>我的博客 · 分类：技术</title>"));
    assert!(body.contains("<link>https://example.test/category/tech</link>"));
    assert!(
        body.contains(
            "<atom:link href=\"https://example.test/category/tech/feed.xml\" rel=\"self\""
        )
    );
    let tech_slug = slug_of(&pool, &tech_uuid).await;
    let outdoor_slug = slug_of(&pool, &outdoor_uuid).await;
    assert!(body.contains(&format!("https://example.test/post/{tech_slug}")));
    assert!(!body.contains(&format!("https://example.test/post/{outdoor_slug}")));

    // 分类 Atom 同样过滤
    let (status, _, body) = get(&app, "/category/tech/atom.xml").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<title>我的博客 · 分类：技术</title>"));
    assert!(body.contains("<id>https://example.test/category/tech/atom.xml</id>"));
    assert!(body.contains("技术专栏文章"));
    assert!(!body.contains("户外分类文章"));

    // 专栏
    let (status, _, body) = get(&app, "/column/col-a/feed.xml").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("技术专栏文章"));
    assert!(!body.contains("户外分类文章"));
    assert!(body.contains("<title>我的博客 · 专栏：专栏甲</title>"));
    assert!(body.contains("<link>https://example.test/column/col-a</link>"));
    assert!(
        body.contains(
            "<atom:link href=\"https://example.test/column/col-a/feed.xml\" rel=\"self\""
        )
    );

    // 标签订阅已移除：不再提供标签订阅源，订阅页也不再列出标签
    for uri in ["/tag/rust/feed.xml", "/tag/rust/atom.xml"] {
        let (status, _, _) = get(&app, uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri} 应 404");
    }
    let (status, _, html) = get(&app, "/subscribe").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !html.contains("/tag/rust/feed.xml"),
        "订阅页不应再列出标签订阅"
    );
}

#[tokio::test]
async fn feed_limits_to_30_most_recent_posts() {
    let (app, pool) = test_app("feeds-limit").await;
    for i in 0..31 {
        create_post(
            &pool,
            &format!("批量文章 {i:02}"),
            "正文",
            PostStatus::Published,
            PostType::Post,
            None,
            None,
            vec![],
        )
        .await;
    }
    let (status, _, rss) = get(&app, "/feed.xml").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rss.matches("<item>").count(), 30, "RSS 应最多 30 条");
    let (status, _, atom) = get(&app, "/atom.xml").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(atom.matches("<entry>").count(), 30, "Atom 应最多 30 条");
}

/// 后台总开关 rss_enabled：关闭后订阅源与订阅页 404，主题不再渲染订阅入口。
#[tokio::test]
async fn rss_toggle_hides_theme_entries_and_disables_feeds() {
    let (app, pool) = test_app("feeds-toggle").await;
    let cat = taxonomy::create_category(&pool, "技术", "tech", 0)
        .await
        .unwrap();
    create_post(
        &pool,
        "开关测试文章",
        "正文",
        PostStatus::Published,
        PostType::Post,
        Some(cat.id),
        None,
        vec!["rust".into()],
    )
    .await;

    // 默认开启：首页 <head> 有订阅源自动发现，右侧栏「最热专栏」上方有订阅入口
    let (status, _, html) = get(&app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains(
        "<link rel=\"alternate\" type=\"application/rss+xml\" title=\"我的博客 · RSS\" href=\"/feed.xml\">"
    ));
    assert!(html.contains(
        "<link rel=\"alternate\" type=\"application/atom+xml\" title=\"我的博客 · Atom\" href=\"/atom.xml\">"
    ));
    assert!(
        !html.contains("footer-feed"),
        "页脚不再重复渲染订阅按钮（与侧栏按钮重复，已移除）"
    );
    // 首页右侧栏在「最热专栏」上方有订阅按钮
    let side_pos = html
        .find("class=\"side-subscribe\"")
        .expect("首页应有侧栏订阅按钮");
    let card_pos = html.find("class=\"side-card\"").expect("首页应有侧栏卡片");
    assert!(side_pos < card_pos, "订阅按钮应在侧栏卡片（最热专栏）上方");

    // 分类页额外给出该分类的订阅源
    let (status, _, html) = get(&app, "/category/tech").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("href=\"/category/tech/feed.xml\""));
    assert!(html.contains("href=\"/category/tech/atom.xml\""));

    // 订阅页列出各范围订阅源
    let (status, _, html) = get(&app, "/subscribe").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("https://example.test/feed.xml"));
    assert!(html.contains("https://example.test/atom.xml"));
    assert!(html.contains("https://example.test/category/tech/feed.xml"));
    assert!(html.contains("https://example.test/category/tech"));
    assert!(
        !html.contains("https://example.test/tag/rust/feed.xml"),
        "订阅页不应再列出标签订阅"
    );

    // 关闭总开关
    settings::set(&pool, "rss_enabled", "0").await.unwrap();

    for uri in [
        "/feed.xml",
        "/atom.xml",
        "/category/tech/feed.xml",
        "/category/tech/atom.xml",
        "/subscribe",
    ] {
        let (status, _, _) = get(&app, uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "关闭后 {uri} 应 404");
    }

    let (status, _, html) = get(&app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !html.contains("application/rss+xml"),
        "关闭后不应渲染订阅源自动发现"
    );
    assert!(
        !html.contains("href=\"/subscribe\""),
        "关闭后不应渲染侧栏订阅入口"
    );
    assert!(
        !html.contains("side-subscribe"),
        "关闭后不应渲染侧栏订阅按钮"
    );
    let (status, _, html) = get(&app, "/category/tech").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !html.contains("/category/tech/feed.xml"),
        "关闭后分类页不应渲染该分类订阅源"
    );
}

/// 站点部署在子路径（base_path）时，订阅源内绝对链接与订阅页链接带上前缀。
#[tokio::test]
async fn feed_links_respect_base_path() {
    let mut cfg = common::test_config("feeds-base-path");
    cfg.base_path = "/blog".into();
    common::copy_recursive(
        &format!("{}/themes", env!("CARGO_MANIFEST_DIR")),
        &cfg.data_dir.join("themes"),
    );
    let pool = db::init(&cfg.data_dir).await.unwrap();
    let uuid = create_post(
        &pool,
        "子路径文章",
        "正文",
        PostStatus::Published,
        PostType::Post,
        None,
        None,
        vec![],
    )
    .await;
    let app = hancic::app(cfg).await.unwrap();

    let slug = slug_of(&pool, &uuid).await;
    let (status, _, body) = get(&app, "/feed.xml").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(&format!("https://example.test/blog/post/{slug}")));
    assert!(body.contains("<atom:link href=\"https://example.test/blog/feed.xml\" rel=\"self\""));
    assert!(body.contains("<link>https://example.test/blog/</link>"));

    let (status, _, html) = get(&app, "/subscribe").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("https://example.test/blog/feed.xml"));
    assert!(html.contains("https://example.test/blog/atom.xml"));
}

/// 每个内置主题都渲染订阅入口（自动发现 + 侧栏订阅按钮）且订阅页可打开。
#[tokio::test]
async fn all_themes_render_feed_entries_when_enabled() {
    for theme in ["default", "economist", "medium", "modern"] {
        let cfg = common::test_config(&format!("feeds-theme-{theme}"));
        common::copy_recursive(
            &format!("{}/themes", env!("CARGO_MANIFEST_DIR")),
            &cfg.data_dir.join("themes"),
        );
        let pool = db::init(&cfg.data_dir).await.unwrap();
        settings::set(&pool, "active_theme", theme).await.unwrap();
        let cat = taxonomy::create_category(&pool, "技术", "tech", 0)
            .await
            .unwrap();
        create_post(
            &pool,
            "主题入口测试",
            "正文",
            PostStatus::Published,
            PostType::Post,
            Some(cat.id),
            None,
            vec![],
        )
        .await;
        let app = hancic::app(cfg).await.unwrap();

        let (status, _, html) = get(&app, "/").await;
        assert_eq!(status, StatusCode::OK, "主题 {theme} 首页应正常渲染");
        assert!(
            html.contains("type=\"application/rss+xml\"") && html.contains("/feed.xml"),
            "主题 {theme} 首页应有 RSS 自动发现"
        );
        assert!(
            html.contains("type=\"application/atom+xml\"") && html.contains("/atom.xml"),
            "主题 {theme} 首页应有 Atom 自动发现"
        );
        assert!(html.contains("/subscribe"), "主题 {theme} 应有订阅入口链接");

        let (status, _, html) = get(&app, "/subscribe").await;
        assert_eq!(status, StatusCode::OK, "主题 {theme} 订阅页应正常渲染");
        assert!(
            html.contains("https://example.test/feed.xml")
                && html.contains("https://example.test/category/tech/feed.xml"),
            "主题 {theme} 订阅页应列出订阅源"
        );

        let (status, _, html) = get(&app, "/category/tech").await;
        assert_eq!(status, StatusCode::OK, "主题 {theme} 分类页应正常渲染");
        assert!(
            html.contains("/category/tech/feed.xml"),
            "主题 {theme} 分类页应有该分类订阅源自动发现"
        );
    }
}
