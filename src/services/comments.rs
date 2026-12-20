//! remark42 评论计数（只读、公共 API）。
//!
//! 前台文章列表 / 详情与后台文章列表都展示「评论数」。评论系统的公共计数接口：
//!   GET  {api}/api/v1/count?site=...&url=...
//!   POST {api}/api/v1/counts?site=...   body: ["https://...", ...]
//! 只用 `comments_api_url` + `comments_site_id`，不需要管理员口令。
//!
//! 线程 URL 必须与 remark42 存储的一致：博客评论组件使用 remark42 的默认 URL
//! （`window.location.origin + pathname`），即 `site_url + /post/{uuid}`。
//! 因此生产必须让 `site_url` 是真实站点地址（`SITE_URL` 环境变量覆盖），否则
//! 这里会查到 0（站点 URL 仍是占位符时）——这也是 canonical 长期指错的原因。
//!
//! 失败策略：任何网络/解析错误只记 warn 并回落为 0，不能因为评论系统故障拖垮
//! 博客页面。超时 2 秒，避免 remark42 不可达时拖慢页面。

use crate::config::Config;
use crate::db::Db;
use crate::models::Post;
use crate::services::{posts, settings};
use serde::Deserialize;
use std::collections::HashMap;
use std::time::Duration;

const COUNT_TIMEOUT: Duration = Duration::from_secs(2);

/// 后台「站点设置」的评论总开关：`settings.comments_enabled == "1"` 才算开启。
/// 关闭时前台不渲染评论区与评论数，计数也不请求 remark42（直接返回 0）。
pub async fn enabled(db: &Db) -> bool {
    matches!(settings::get(db, "comments_enabled").await, Ok(Some(v)) if v == "1")
}

#[derive(Debug, Deserialize)]
struct PostInfo {
    #[serde(default)]
    url: String,
    #[serde(default)]
    count: i64,
}

#[derive(Debug, Deserialize)]
struct CountInfo {
    #[serde(default)]
    count: i64,
}

fn api_settings(config: &Config) -> Option<(String, String)> {
    let api = config
        .comments_api_url
        .trim()
        .trim_end_matches('/')
        .to_string();
    let site = config.comments_site_id.trim().to_string();
    if api.is_empty() || site.is_empty() {
        None
    } else {
        Some((api, site))
    }
}

fn client() -> Option<reqwest::Client> {
    match reqwest::Client::builder()
        .no_proxy()
        .timeout(COUNT_TIMEOUT)
        .build()
    {
        Ok(c) => Some(c),
        Err(e) => {
            tracing::warn!("创建评论计数 HTTP 客户端失败: {e}");
            None
        }
    }
}

/// 文章在 remark42 里的线程 URL。与评论组件默认 `origin + pathname` 对齐。
/// 只看 `site_url`（部署子路径时应已含子路径）→ 不额外拼 `base_path`。
pub fn thread_url(config: &Config, post: &Post) -> Option<String> {
    let site = config.site_url.trim().trim_end_matches('/');
    if site.is_empty() || !(site.starts_with("http://") || site.starts_with("https://")) {
        return None;
    }
    Some(format!("{site}{}", posts::public_post_path(post)))
}

/// 批量取评论数，返回 `post.id -> count`（未取到的按 0）。页面渲染永不因它失败。
/// 评论总开关关闭时直接返回全 0，不发起外呼。
pub async fn counts_for_posts(db: &Db, config: &Config, posts: &[&Post]) -> HashMap<i64, i64> {
    let mut out: HashMap<i64, i64> = posts.iter().map(|p| (p.id, 0)).collect();
    if !enabled(db).await {
        return out;
    }
    let Some((api, site)) = api_settings(config) else {
        return out;
    };
    let pairs: Vec<(i64, String)> = posts
        .iter()
        .filter_map(|p| thread_url(config, p).map(|u| (p.id, u)))
        .collect();
    if pairs.is_empty() {
        return out;
    }
    let Some(client) = client() else {
        return out;
    };
    let urls: Vec<&str> = pairs.iter().map(|(_, u)| u.as_str()).collect();
    let res = match client
        .post(format!("{api}/api/v1/counts"))
        .query(&[("site", site.as_str())])
        .json(&urls)
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("请求 remark42 评论计数失败: {e}");
            return out;
        }
    };
    if !res.status().is_success() {
        tracing::warn!("remark42 评论计数返回 HTTP {}", res.status().as_u16());
        return out;
    }
    let list: Vec<PostInfo> = match res.json().await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("解析 remark42 评论计数失败: {e}");
            return out;
        }
    };
    for (id, url) in &pairs {
        if let Some(info) = list.iter().find(|x| x.url == *url) {
            out.insert(*id, info.count);
        }
    }
    out
}

/// 单篇评论数（文章详情页用）。失败、未配置或评论总开关关闭时返回 0。
pub async fn count_for_post(db: &Db, config: &Config, post: &Post) -> i64 {
    if !enabled(db).await {
        return 0;
    }
    let Some((api, site)) = api_settings(config) else {
        return 0;
    };
    let Some(url) = thread_url(config, post) else {
        return 0;
    };
    let Some(client) = client() else {
        return 0;
    };
    let res = match client
        .get(format!("{api}/api/v1/count"))
        .query(&[("site", site.as_str()), ("url", url.as_str())])
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("请求 remark42 单篇评论数失败: {e}");
            return 0;
        }
    };
    if !res.status().is_success() {
        tracing::warn!("remark42 单篇评论数返回 HTTP {}", res.status().as_u16());
        return 0;
    }
    res.json::<CountInfo>()
        .await
        .map(|c| c.count)
        .unwrap_or_else(|e| {
            tracing::warn!("解析 remark42 单篇评论数失败: {e}");
            0
        })
}
