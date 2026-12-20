//! SEO 与 AI 可引用性：`robots.txt` / `sitemap.xml` / `llms.txt` 与 JSON-LD 结构化数据。
//!
//! - `robots.txt`：显式放行常规爬虫与 AI 搜索/抓取器（GPTBot、OAI-SearchBot、
//!   ClaudeBot…），屏蔽后台 / API / 搜索页 / 订阅确认链接，末尾给出 Sitemap 绝对地址。
//! - `sitemap.xml`：动态生成——已发布文章（canonical 的 slug 地址）、独立页、分类、
//!   专栏、标签、轨迹与固定入口页，带 lastmod。
//! - `llms.txt`（<https://llmstxt.org>）：给大模型的站点索引，Markdown 链接列表，
//!   指向 canonical 地址与摘要。
//! - JSON-LD：文章页 BlogPosting、独立页 WebPage、首页 WebSite；由 `front` 各
//!   handler 组装后经 [`json_ld_script`] 输出到 `<head>`。

use crate::AppState;
use crate::config::Config;
use crate::db::Db;
use crate::error::AppResult;
use crate::models::{Post, PostStatus, PostType};
use crate::services::{columns, posts, settings, taxonomy, trails};
use crate::web::feed::xml_escape;
use crate::web::front::{normalized_site_url, share_summary};
use axum::Router;
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Value, json};
use std::fmt::Write as _;

/// `robots.txt` / `sitemap.xml` / `llms.txt` 路由（由 `front::routes` 合并）。
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/robots.txt", get(robots_txt))
        .route("/sitemap.xml", get(sitemap_xml))
        .route("/llms.txt", get(llms_txt))
}

/// 站点对外基地址：`site_url` 去尾斜杠 + 部署子路径（无子路径时即站点源）。
/// `site_url` 未配置时只返回 `base_path`——此时 URL 是相对路径，仍可用于测试/本地。
pub fn public_base(config: &Config) -> String {
    let origin = normalized_site_url(&config.site_url).unwrap_or_default();
    format!("{origin}{}", config.base_path.trim_end_matches('/'))
}

/// 路径百分号编码（保留 `/` 与 RFC 3986 unreserved 字符）：slug 可能含中文。
/// 也用于 308 重定向的 `Location` 头——非 ASCII 值会让 `HeaderValue` 校验失败。
pub(crate) fn encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len() * 3);
    for &b in path.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// 站内路径拼成绝对 URL（路径先做百分号编码）。
fn url(base: &str, path: &str) -> String {
    format!("{base}{}", encode_path(path))
}

/// 后台 / API / 搜索页 / 订阅确认链接：不参与搜索引擎索引。
const DISALLOW: &[&str] = &["/admin", "/api/", "/search", "/subscribe/"];

/// 显式放行的 AI 搜索 / 抓取器 UA（与 `services::ua::AI_BOT_SIGNATURES` 对应）。
const AI_CRAWLERS: &[&str] = &[
    "GPTBot",
    "OAI-SearchBot",
    "ChatGPT-User",
    "ClaudeBot",
    "Claude-User",
    "Claude-SearchBot",
    "PerplexityBot",
    "Perplexity-User",
    "Google-Extended",
    "Applebot-Extended",
    "CCBot",
    "Bytespider",
    "Amazonbot",
    "meta-externalagent",
    "cohere-ai",
    "MistralAI-User",
];

/// `/robots.txt`。
async fn robots_txt(State(state): State<AppState>) -> Response {
    let base = public_base(&state.config);
    let mut body = String::from("# robots.txt · hancic-blog\n");
    body.push_str("User-agent: *\nAllow: /\n");
    for path in DISALLOW {
        let _ = writeln!(body, "Disallow: {path}");
    }
    body.push('\n');
    body.push_str("# AI 搜索 / 抓取器：显式允许（被 AI 引用与统计的前提）\n");
    for ua in AI_CRAWLERS {
        let _ = writeln!(body, "User-agent: {ua}");
    }
    body.push_str("Allow: /\n");
    for path in DISALLOW {
        let _ = writeln!(body, "Disallow: {path}");
    }
    if !base.is_empty() {
        let _ = writeln!(body, "\nSitemap: {base}/sitemap.xml");
    }
    text_response(body)
}

fn text_response(body: String) -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=300"),
        ],
        body,
    )
        .into_response()
}

/// `/sitemap.xml`。
async fn sitemap_xml(State(state): State<AppState>) -> Response {
    match build_sitemap(&state).await {
        Ok(xml) => (
            [
                (header::CONTENT_TYPE, "application/xml; charset=utf-8"),
                (header::CACHE_CONTROL, "public, max-age=300"),
            ],
            xml,
        )
            .into_response(),
        Err(e) => e.into_response(),
    }
}

/// 分页取全部已发布内容（每页 500，直到取完）。
async fn list_all_published(db: &Db, post_type: PostType) -> AppResult<Vec<Post>> {
    const BATCH: i64 = 500;
    let mut out: Vec<Post> = Vec::new();
    let mut page = 1;
    loop {
        let (items, total) = posts::list_posts(
            db,
            posts::PostListOptions {
                status: Some(PostStatus::Published),
                post_type: Some(post_type),
                category_slug: None,
                tag_slug: None,
                column_slug: None,
                month: None,
                sort: Some(posts::PostSort {
                    field: "published_at",
                    asc: false,
                }),
                page,
                page_size: BATCH,
            },
        )
        .await?;
        let fetched = items.len();
        out.extend(items);
        if fetched == 0 || out.len() as i64 >= total {
            break;
        }
        page += 1;
    }
    Ok(out)
}

/// 内容的最后修改时间（W3C datetime，UTC）：updated_at 与发布时间取较晚者。
fn lastmod(p: &Post) -> String {
    let published = p.published_at.unwrap_or(p.created_at);
    p.updated_at
        .max(published)
        .to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// 独立页的规范路径：关于页同时挂在 `/about` 与 `/page/about`，canonical 取 `/about`。
fn page_path(p: &Post) -> String {
    if p.slug == "about" {
        "/about".to_string()
    } else {
        format!("/page/{}", p.slug)
    }
}

async fn build_sitemap(state: &AppState) -> AppResult<String> {
    let db = &state.db;
    let base = public_base(&state.config);
    let mut urls: Vec<(String, Option<String>)> = vec![
        (url(&base, "/"), None),
        (url(&base, "/archives"), None),
        (url(&base, "/columns"), None),
        (url(&base, "/moments"), None),
        (url(&base, "/trails"), None),
    ];
    for p in list_all_published(db, PostType::Post).await? {
        urls.push((url(&base, &posts::public_post_path(&p)), Some(lastmod(&p))));
    }
    for p in list_all_published(db, PostType::Page).await? {
        urls.push((url(&base, &page_path(&p)), Some(lastmod(&p))));
    }
    for c in taxonomy::list_categories(db).await? {
        urls.push((url(&base, &format!("/category/{}", c.slug)), None));
    }
    for c in columns::list_columns(db).await? {
        urls.push((url(&base, &format!("/column/{}", c.slug)), None));
    }
    for t in taxonomy::list_tags(db).await? {
        urls.push((url(&base, &format!("/tag/{}", t.slug)), None));
    }
    for t in trails::list_trails(db, trails::TrailSort::Recent).await? {
        urls.push((
            url(&base, &format!("/trails/{}", t.id)),
            t.started_at
                .map(|d| d.to_rfc3339_opts(SecondsFormat::Secs, true)),
        ));
    }
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    for (loc, lastmod) in &urls {
        out.push_str("  <url>\n");
        let _ = writeln!(out, "    <loc>{}</loc>", xml_escape(loc));
        if let Some(lm) = lastmod {
            let _ = writeln!(out, "    <lastmod>{}</lastmod>", xml_escape(lm));
        }
        out.push_str("  </url>\n");
    }
    out.push_str("</urlset>\n");
    Ok(out)
}

/// `/llms.txt`：给大模型的站点索引（llmstxt.org 约定）。
async fn llms_txt(State(state): State<AppState>) -> Response {
    match build_llms(&state).await {
        Ok(text) => text_response(text),
        Err(e) => e.into_response(),
    }
}

/// Markdown 链接文本转义（标题里可能有 `[` `]`）。
fn md_text(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('[', "\\[")
        .replace(']', "\\]")
        .replace(['\n', '\r'], " ")
}

/// 摘要压成单行（换行在 Markdown 列表项里会断开）。
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 输出一条 `- [标题](链接): 摘要`（摘要为空时省略冒号部分）。
fn md_entry(out: &mut String, title: &str, link: &str, description: &str) {
    let desc = one_line(description);
    if desc.is_empty() {
        let _ = writeln!(out, "- [{}]({link})", md_text(title));
    } else {
        let _ = writeln!(out, "- [{}]({link}): {}", md_text(title), md_text(&desc));
    }
}

async fn build_llms(state: &AppState) -> AppResult<String> {
    let db = &state.db;
    let base = public_base(&state.config);
    let s = settings::get_many(db, &["site_name", "site_desc"]).await?;
    let name = s
        .get("site_name")
        .map(String::as_str)
        .unwrap_or("博客")
        .trim();
    let desc = s.get("site_desc").map(String::as_str).unwrap_or("").trim();

    let mut out = String::new();
    let _ = writeln!(out, "# {}\n", md_text(name));
    if !desc.is_empty() {
        let _ = writeln!(out, "> {}\n", one_line(desc));
    }
    let _ = writeln!(out, "站点首页：{}\n", url(&base, "/"));

    let cols = columns::list_columns(db).await?;
    if !cols.is_empty() {
        out.push_str("## 专栏\n\n");
        for c in &cols {
            let link = url(&base, &format!("/column/{}", c.slug));
            md_entry(&mut out, &c.name, &link, &c.description);
        }
        out.push('\n');
    }

    let cats = taxonomy::list_categories(db).await?;
    if !cats.is_empty() {
        out.push_str("## 分类\n\n");
        for c in &cats {
            let link = url(&base, &format!("/category/{}", c.slug));
            md_entry(&mut out, &c.name, &link, "");
        }
        out.push('\n');
    }

    let all_posts = list_all_published(db, PostType::Post).await?;
    if !all_posts.is_empty() {
        out.push_str("## 文章\n\n");
        for p in &all_posts {
            let link = url(&base, &posts::public_post_path(p));
            let summary = share_summary(&p.excerpt, &p.content_md);
            md_entry(&mut out, &p.title, &link, &summary);
        }
        out.push('\n');
    }

    let pages = list_all_published(db, PostType::Page).await?;
    if !pages.is_empty() {
        out.push_str("## 页面\n\n");
        for p in &pages {
            let link = url(&base, &page_path(p));
            let summary = share_summary(&p.excerpt, &p.content_md);
            md_entry(&mut out, &p.title, &link, &summary);
        }
        out.push('\n');
    }

    if super::feed::feed_enabled(db).await? {
        out.push_str("## 订阅\n\n");
        let _ = writeln!(out, "- [RSS]({})", url(&base, "/feed.xml"));
        let _ = writeln!(out, "- [Atom]({})", url(&base, "/atom.xml"));
        out.push('\n');
    }

    Ok(out)
}

// ---------- JSON-LD ----------

/// JSON-LD 序列化：`<` 转义为 `\u003c`，防止标题/摘要里出现 `</script>` 提前闭合标签。
pub fn json_ld_script(value: &Value) -> String {
    value.to_string().replace('<', "\\u003c")
}

fn w3c(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// 首页 `WebSite` 结构化数据。
pub fn website_json_ld(site_name: &str, site_desc: &str, base: &str) -> Value {
    json!({
        "@context": "https://schema.org",
        "@type": "WebSite",
        "name": site_name,
        "description": site_desc,
        "url": url(base, "/"),
        "inLanguage": "zh-CN",
    })
}

/// 文章页 `BlogPosting` 结构化数据。
#[allow(clippy::too_many_arguments)]
pub fn blog_posting_json_ld(
    post: &Post,
    description: &str,
    canonical_url: &str,
    site_name: &str,
    site_home: &str,
    image: Option<&str>,
    word_count: usize,
    section: Option<&str>,
    keywords: &[String],
) -> Value {
    let published = post.published_at.unwrap_or(post.created_at);
    let modified = post.updated_at.max(published);
    let mut v = json!({
        "@context": "https://schema.org",
        "@type": "BlogPosting",
        "headline": post.title,
        "description": description,
        "url": canonical_url,
        "mainEntityOfPage": { "@type": "WebPage", "@id": canonical_url },
        "datePublished": w3c(published),
        "dateModified": w3c(modified),
        "inLanguage": "zh-CN",
        "author": { "@type": "Person", "name": site_name, "url": site_home },
        "publisher": { "@type": "Organization", "name": site_name, "url": site_home },
        "wordCount": word_count,
    });
    if let Some(img) = image.filter(|s| !s.trim().is_empty()) {
        v["image"] = json!(img);
    }
    if let Some(section) = section.filter(|s| !s.trim().is_empty()) {
        v["articleSection"] = json!(section);
    }
    if !keywords.is_empty() {
        v["keywords"] = json!(keywords.join(", "));
    }
    v
}

/// 独立页 `WebPage` 结构化数据。
#[allow(clippy::too_many_arguments)]
pub fn web_page_json_ld(
    title: &str,
    description: &str,
    canonical_url: &str,
    site_name: &str,
    site_home: &str,
    date_published: Option<DateTime<Utc>>,
    date_modified: DateTime<Utc>,
) -> Value {
    let mut v = json!({
        "@context": "https://schema.org",
        "@type": "WebPage",
        "name": title,
        "description": description,
        "url": canonical_url,
        "inLanguage": "zh-CN",
        "isPartOf": { "@type": "WebSite", "name": site_name, "url": site_home },
    });
    if let Some(published) = date_published {
        v["datePublished"] = json!(w3c(published));
    }
    v["dateModified"] = json!(w3c(date_modified));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_path_keeps_slashes_and_encodes_cjk() {
        assert_eq!(encode_path("/post/hello-world"), "/post/hello-world");
        assert_eq!(
            encode_path("/post/身份管理"),
            "/post/%E8%BA%AB%E4%BB%BD%E7%AE%A1%E7%90%86"
        );
    }

    #[test]
    fn json_ld_escapes_script_close_tag() {
        let v = json!({ "headline": "a</script><script>alert(1)</script>" });
        let s = json_ld_script(&v);
        assert!(!s.contains("</script>"));
        assert!(s.contains("\\u003c/script>"));
    }

    #[test]
    fn robots_allowlist_includes_disallow_and_sitemap() {
        // 静态断言：AI 爬虫列表与 UA 侧的特征串有交集（GPTBot/ClaudeBot/PerplexityBot）
        assert!(AI_CRAWLERS.contains(&"GPTBot"));
        assert!(AI_CRAWLERS.contains(&"ClaudeBot"));
        assert!(AI_CRAWLERS.contains(&"PerplexityBot"));
        assert!(DISALLOW.contains(&"/admin"));
    }
}
