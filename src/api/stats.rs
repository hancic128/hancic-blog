//! REST API 统计端点：GET /api/stats/summary、POST /api/stats/clear。
//!
//! `from`/`to` 为可选 `YYYY-MM-DD`（站点时区日期，当日边界）阅读明细范围；
//! 缺省不设限；趋势按站点时区自然日分组。响应 `{data: StatsSummary}`。
//! clear 清空阅读明细日志（不可恢复），对应后台仪表盘的「清理阅读日志」。

use crate::AppState;
use crate::api;
use crate::error::AppError;
use crate::services::stats;
use axum::Json;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use serde_json::{Value, json};
use std::collections::HashMap;
use tower_sessions::Session;

/// GET /api/stats/summary：阅读汇总（总量 + 每日趋势）。
///
/// 默认只统计**真人阅读**；`include_bots=1` 切换为「含爬虫」口径。
pub async fn summary(
    State(state): State<AppState>,
    session: Session,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Result<Json<Value>, AppError> {
    api::require_admin_or_token(&state, &session, &headers).await?;
    let tz = crate::services::timezone::site_timezone(&state.db).await;
    let mode = stats::TrafficMode::from_query(query.get("include_bots").map(String::as_str));
    let summary = stats::summary(
        &state.db,
        query.get("from").map(String::as_str),
        query.get("to").map(String::as_str),
        &tz,
        mode,
    )
    .await?;
    Ok(Json(json!({ "data": summary })))
}

/// POST /api/stats/clear：清空阅读明细日志（不可恢复）。
pub async fn clear(
    State(state): State<AppState>,
    session: Session,
    headers: HeaderMap,
) -> Result<Json<Value>, AppError> {
    api::require_admin_or_token(&state, &session, &headers).await?;
    stats::clear_logs(&state.db).await?;
    Ok(Json(json!({ "data": { "ok": true } })))
}
