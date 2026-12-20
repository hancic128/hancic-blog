//! 文章订阅源：RSS 2.0 / Atom 1.0（全站 + 分类 / 专栏 / 标签）。
//!
//! 总开关：`settings.rss_enabled`（后台「站点设置 → 订阅」，默认 `"1"` 开启）。
//! 关闭时所有订阅源一律 404，主题也不渲染订阅入口。
//! 每个订阅源取最近 [`FEED_LIMIT`] 篇已发布普通文章（不含独立页与草稿）；
//! 文章链接与 canonical / 评论线程一致（`{site_url}{base_path}/post/{uuid}`）。

use crate::AppState;
use crate::db::Db;
use crate::error::AppResult;
use crate::models::{Post, PostStatus, PostType};
use crate::services::{columns, posts, settings, taxonomy};
use crate::web::front::{normalized_site_url, share_summary};
use axum::Router;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::json;
use std::fmt::Write as _;

/// 每个订阅源的条目数上限。
pub const FEED_LIMIT: i64 = 30;

/// 后台「站点设置 → 订阅」总开关：`settings.rss_enabled == "1"` 才开启。
pub async fn feed_enabled(db: &Db) -> AppResult<bool> {
    Ok(matches!(
        settings::get(db, "rss_enabled").await?,
        Some(v) if v == "1"
    ))
}

/// 订阅源路由（由 `front::routes` 合并）：全站 + 分类 / 专栏 / 标签，各有 RSS 与 Atom。
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/feed.xml", get(feed_all_rss))
        .route("/atom.xml", get(feed_all_atom))
        .route("/category/{slug}/feed.xml", get(feed_category_rss))
        .route("/category/{slug}/atom.xml", get(feed_category_atom))
        .route("/column/{slug}/feed.xml", get(feed_column_rss))
        .route("/column/{slug}/atom.xml", get(feed_column_atom))
        .route("/tag/{slug}/feed.xml", get(feed_tag_rss))
        .route("/tag/{slug}/atom.xml", get(feed_tag_atom))
}

// ---------- handlers ----------

async fn feed_all_rss(State(state): State<AppState>) -> Response {
    respond(&state, Scope::All, Format::Rss).await
}

async fn feed_all_atom(State(state): State<AppState>) -> Response {
    respond(&state, Scope::All, Format::Atom).await
}

async fn feed_category_rss(State(state): State<AppState>, Path(slug): Path<String>) -> Response {
    respond(&state, Scope::Category(slug), Format::Rss).await
}

async fn feed_category_atom(State(state): State<AppState>, Path(slug): Path<String>) -> Response {
    respond(&state, Scope::Category(slug), Format::Atom).await
}

async fn feed_column_rss(State(state): State<AppState>, Path(slug): Path<String>) -> Response {
    respond(&state, Scope::Column(slug), Format::Rss).await
}

async fn feed_column_atom(State(state): State<AppState>, Path(slug): Path<String>) -> Response {
    respond(&state, Scope::Column(slug), Format::Atom).await
}

async fn feed_tag_rss(State(state): State<AppState>, Path(slug): Path<String>) -> Response {
    respond(&state, Scope::Tag(slug), Format::Rss).await
}

async fn feed_tag_atom(State(state): State<AppState>, Path(slug): Path<String>) -> Response {
    respond(&state, Scope::Tag(slug), Format::Atom).await
}

// ---------- 订阅范围与输出 ----------

#[derive(Clone, Copy)]
enum Format {
    Rss,
    Atom,
}

enum Scope {
    All,
    Category(String),
    Column(String),
    Tag(String),
}

/// 一个订阅源的全部渲染信息（标题 / 链接 / 筛选条件）。
struct Target {
    site_name: String,
    title: String,
    description: String,
    home_url: String,
    rss_url: String,
    atom_url: String,
    /// `{site_url}{base_path}`：文章链接的绝对 URL 前缀。
    public_base: String,
    category_slug: Option<String>,
    column_slug: Option<String>,
    tag_slug: Option<String>,
}

async fn respond(state: &AppState, scope: Scope, format: Format) -> Response {
    match build_response(state, scope, format).await {
        Ok(resp) => resp,
        Err(e) => e.into_response(),
    }
}

async fn build_response(state: &AppState, scope: Scope, format: Format) -> AppResult<Response> {
    if !feed_enabled(&state.db).await? {
        return Ok(not_found_response());
    }
    let Some(target) = build_target(state, &scope).await? else {
        return Ok(not_found_response());
    };
    let (items, _total) = posts::list_posts(
        &state.db,
        posts::PostListOptions {
            status: Some(PostStatus::Published),
            post_type: Some(PostType::Post),
            category_slug: target.category_slug.clone(),
            tag_slug: target.tag_slug.clone(),
            column_slug: target.column_slug.clone(),
            month: None,
            sort: Some(posts::PostSort {
                field: "published_at",
                asc: false,
            }),
            page: 1,
            page_size: FEED_LIMIT,
        },
    )
    .await?;
    let (body, content_type) = match format {
        Format::Rss => (
            render_rss(&target, &items),
            "application/rss+xml; charset=utf-8",
        ),
        Format::Atom => (
            render_atom(&target, &items),
            "application/atom+xml; charset=utf-8",
        ),
    };
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "public, max-age=1800"),
        ],
        body,
    )
        .into_response())
}

/// 订阅源未开启 / 范围不存在：纯文本 404（阅读器只需要状态码）。
fn not_found_response() -> Response {
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        "订阅源不存在或未开启",
    )
        .into_response()
}

/// 解析订阅范围：校验 slug 存在（不存在返回 None → 404），并拼好标题与绝对链接。
async fn build_target(state: &AppState, scope: &Scope) -> AppResult<Option<Target>> {
    let s = settings::get_many(&state.db, &["site_name", "site_desc"]).await?;
    let site_name = s
        .get("site_name")
        .map(String::as_str)
        .unwrap_or("我的博客")
        .trim()
        .to_string();
    let site_desc = s
        .get("site_desc")
        .map(String::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let origin = normalized_site_url(&state.config.site_url).unwrap_or_default();
    let base = state.config.base_path.trim_end_matches('/').to_string();
    let public_base = format!("{origin}{base}");
    let url = |path: &str| format!("{public_base}{path}");

    let target = match scope {
        Scope::All => Target {
            site_name: site_name.clone(),
            title: site_name.clone(),
            description: if site_desc.is_empty() {
                format!("{site_name} 的文章更新")
            } else {
                site_desc
            },
            home_url: format!("{public_base}/"),
            rss_url: url("/feed.xml"),
            atom_url: url("/atom.xml"),
            public_base,
            category_slug: None,
            column_slug: None,
            tag_slug: None,
        },
        Scope::Category(slug) => {
            let Some(cat) = taxonomy::get_category_by_slug(&state.db, slug).await? else {
                return Ok(None);
            };
            Target {
                site_name: site_name.clone(),
                title: format!("{site_name} · 分类：{}", cat.name),
                description: format!("分类「{}」的文章更新", cat.name),
                home_url: url(&format!("/category/{}", cat.slug)),
                rss_url: url(&format!("/category/{}/feed.xml", cat.slug)),
                atom_url: url(&format!("/category/{}/atom.xml", cat.slug)),
                public_base,
                category_slug: Some(cat.slug),
                column_slug: None,
                tag_slug: None,
            }
        }
        Scope::Column(slug) => {
            let Some(col) = columns::get_column_by_slug(&state.db, slug).await? else {
                return Ok(None);
            };
            Target {
                site_name: site_name.clone(),
                title: format!("{site_name} · 专栏：{}", col.name),
                description: format!("专栏「{}」的文章更新", col.name),
                home_url: url(&format!("/column/{}", col.slug)),
                rss_url: url(&format!("/column/{}/feed.xml", col.slug)),
                atom_url: url(&format!("/column/{}/atom.xml", col.slug)),
                public_base,
                category_slug: None,
                column_slug: Some(col.slug),
                tag_slug: None,
            }
        }
        Scope::Tag(slug) => {
            let Some(tag) = taxonomy::list_tags(&state.db)
                .await?
                .into_iter()
                .find(|t| t.slug == *slug)
            else {
                return Ok(None);
            };
            Target {
                site_name: site_name.clone(),
                title: format!("{site_name} · 标签：{}", tag.name),
                description: format!("标签「{}」的文章更新", tag.name),
                home_url: url(&format!("/tag/{}", tag.slug)),
                rss_url: url(&format!("/tag/{}/feed.xml", tag.slug)),
                atom_url: url(&format!("/tag/{}/atom.xml", tag.slug)),
                public_base,
                category_slug: None,
                column_slug: None,
                tag_slug: Some(tag.slug),
            }
        }
    };
    Ok(Some(target))
}

// ---------- XML 生成 ----------

fn item_url(target: &Target, p: &Post) -> String {
    format!("{}/post/{}", target.public_base, p.uuid)
}

fn item_published(p: &Post) -> DateTime<Utc> {
    p.published_at.unwrap_or(p.created_at)
}

fn item_updated(p: &Post) -> DateTime<Utc> {
    p.updated_at.max(item_published(p))
}

/// RSS 2.0：`channel` 级标题/描述/链接 + 每个条目（摘要 `description`、全文 `content:encoded`）。
fn render_rss(target: &Target, items: &[Post]) -> String {
    let mut out = String::with_capacity(4096);
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str(
        "<rss version=\"2.0\" xmlns:atom=\"http://www.w3.org/2005/Atom\" \
         xmlns:content=\"http://purl.org/rss/1.0/modules/content/\">\n",
    );
    out.push_str("  <channel>\n");
    let _ = writeln!(out, "    <title>{}</title>", xml_escape(&target.title));
    let _ = writeln!(out, "    <link>{}</link>", xml_escape(&target.home_url));
    let _ = writeln!(
        out,
        "    <description>{}</description>",
        xml_escape(&target.description)
    );
    out.push_str("    <language>zh-CN</language>\n");
    out.push_str("    <generator>hancic-blog</generator>\n");
    let _ = writeln!(
        out,
        "    <atom:link href=\"{}\" rel=\"self\" type=\"application/rss+xml\"/>",
        xml_escape(&target.rss_url)
    );
    let build_date = items
        .iter()
        .map(item_updated)
        .max()
        .unwrap_or_else(Utc::now);
    let _ = writeln!(
        out,
        "    <lastBuildDate>{}</lastBuildDate>",
        build_date.to_rfc2822()
    );
    for p in items {
        let link = item_url(target, p);
        let summary = share_summary(&p.excerpt, &p.content_md);
        let html = crate::markdown::render(&p.content_md);
        out.push_str("    <item>\n");
        let _ = writeln!(out, "      <title>{}</title>", xml_escape(&p.title));
        let _ = writeln!(out, "      <link>{}</link>", xml_escape(&link));
        let _ = writeln!(
            out,
            "      <guid isPermaLink=\"true\">{}</guid>",
            xml_escape(&link)
        );
        let _ = writeln!(
            out,
            "      <pubDate>{}</pubDate>",
            item_published(p).to_rfc2822()
        );
        let _ = writeln!(
            out,
            "      <description>{}</description>",
            xml_escape(&summary)
        );
        let _ = writeln!(
            out,
            "      <content:encoded>{}</content:encoded>",
            cdata(&html)
        );
        out.push_str("    </item>\n");
    }
    out.push_str("  </channel>\n</rss>\n");
    out
}

/// Atom 1.0：`feed` 级 title/subtitle/id/updated + 每个条目（summary + content 均为转义 HTML）。
fn render_atom(target: &Target, items: &[Post]) -> String {
    let mut out = String::with_capacity(4096);
    out.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    out.push_str("<feed xmlns=\"http://www.w3.org/2005/Atom\" xml:lang=\"zh-CN\">\n");
    let _ = writeln!(out, "  <title>{}</title>", xml_escape(&target.title));
    let _ = writeln!(
        out,
        "  <subtitle>{}</subtitle>",
        xml_escape(&target.description)
    );
    let _ = writeln!(
        out,
        "  <link href=\"{}\" rel=\"alternate\" type=\"text/html\"/>",
        xml_escape(&target.home_url)
    );
    let _ = writeln!(
        out,
        "  <link href=\"{}\" rel=\"self\" type=\"application/atom+xml\"/>",
        xml_escape(&target.atom_url)
    );
    let _ = writeln!(out, "  <id>{}</id>", xml_escape(&target.atom_url));
    let updated = items
        .iter()
        .map(item_updated)
        .max()
        .unwrap_or_else(Utc::now);
    let _ = writeln!(
        out,
        "  <updated>{}</updated>",
        updated.to_rfc3339_opts(SecondsFormat::Secs, true)
    );
    let _ = writeln!(
        out,
        "  <author><name>{}</name></author>",
        xml_escape(&target.site_name)
    );
    out.push_str("  <generator>hancic-blog</generator>\n");
    for p in items {
        let link = item_url(target, p);
        let summary = share_summary(&p.excerpt, &p.content_md);
        let html = crate::markdown::render(&p.content_md);
        out.push_str("  <entry>\n");
        let _ = writeln!(out, "    <title>{}</title>", xml_escape(&p.title));
        let _ = writeln!(
            out,
            "    <link href=\"{}\" rel=\"alternate\" type=\"text/html\"/>",
            xml_escape(&link)
        );
        let _ = writeln!(out, "    <id>{}</id>", xml_escape(&link));
        let _ = writeln!(
            out,
            "    <published>{}</published>",
            item_published(p).to_rfc3339_opts(SecondsFormat::Secs, true)
        );
        let _ = writeln!(
            out,
            "    <updated>{}</updated>",
            item_updated(p).to_rfc3339_opts(SecondsFormat::Secs, true)
        );
        let _ = writeln!(
            out,
            "    <summary type=\"html\">{}</summary>",
            xml_escape(&summary)
        );
        let _ = writeln!(
            out,
            "    <content type=\"html\">{}</content>",
            xml_escape(&html)
        );
        out.push_str("  </entry>\n");
    }
    out.push_str("</feed>\n");
    out
}

/// XML 文本转义（文本节点与属性值通用）；丢弃 XML 1.0 不允许的控制字符。
fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && !matches!(c, '\n' | '\r' | '\t') => {}
            c => out.push(c),
        }
    }
    out
}

/// CDATA 包裹：内容里的 `]]>` 拆成 `]]]]><![CDATA[>`，避免提前闭合。
fn cdata(s: &str) -> String {
    format!("<![CDATA[{}]]>", s.replace("]]>", "]]]]><![CDATA[>"))
}

/// 订阅页（`/subscribe`）的上下文数据：全站 + 分类 / 专栏 / 标签的订阅源链接。
/// 开关（[`feed_enabled`]）由调用方先行校验（关闭时页面 404）。
pub async fn subscribe_feeds_context(
    db: &Db,
    base_path: &str,
    site_url: &str,
) -> AppResult<serde_json::Value> {
    let origin = normalized_site_url(site_url).unwrap_or_default();
    let base = base_path.trim_end_matches('/');
    let abs = |path: &str| format!("{origin}{base}{path}");
    let categories = taxonomy::list_categories(db).await?;
    let columns = columns::list_columns(db).await?;
    let tags = taxonomy::list_tags(db).await?;
    Ok(json!({
        "all": {
            "rss": abs("/feed.xml"),
            "atom": abs("/atom.xml"),
        },
        "categories": categories.iter().map(|c| json!({
            "name": c.name,
            "page": abs(&format!("/category/{}", c.slug)),
            "rss": abs(&format!("/category/{}/feed.xml", c.slug)),
            "atom": abs(&format!("/category/{}/atom.xml", c.slug)),
        })).collect::<Vec<_>>(),
        "columns": columns.iter().map(|c| json!({
            "name": c.name,
            "page": abs(&format!("/column/{}", c.slug)),
            "rss": abs(&format!("/column/{}/feed.xml", c.slug)),
            "atom": abs(&format!("/column/{}/atom.xml", c.slug)),
        })).collect::<Vec<_>>(),
        "tags": tags.iter().map(|t| json!({
            "name": t.name,
            "page": abs(&format!("/tag/{}", t.slug)),
            "rss": abs(&format!("/tag/{}/feed.xml", t.slug)),
            "atom": abs(&format!("/tag/{}/atom.xml", t.slug)),
        })).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_escape_handles_markup_and_control_chars() {
        assert_eq!(
            xml_escape("A & B <tag attr=\"x\"> 'q'"),
            "A &amp; B &lt;tag attr=&quot;x&quot;&gt; &apos;q&apos;"
        );
        assert_eq!(xml_escape("a\u{0001}b\tc\nd"), "ab\tc\nd");
    }

    #[test]
    fn cdata_splits_embedded_terminator() {
        assert_eq!(cdata("a<b>c"), "<![CDATA[a<b>c]]>");
        assert_eq!(cdata("x]]>y"), "<![CDATA[x]]]]><![CDATA[>y]]>");
    }
}
