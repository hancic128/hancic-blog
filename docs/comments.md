# 💬 评论系统（remark42）

> 评论引擎不在 hancic 二进制内：博客与同域子路径部署的 [remark42](https://remark42.com/) 配合使用，
> 负责「嵌入评论框 + 显示评论数 + 后台审核 + 仪表盘评论统计」四件事。

## 一、功能概览

| 能力 | 说明 |
|---|---|
| 文章评论区 | 后台「评论」页总开关开启后，所有内置主题的文章详情页底部嵌入 remark42 评论框 |
| 评论数 | 文章列表、搜索、专栏、分类、标签与详情页显示已批准评论数（首页、归档同样显示） |
| 后台审核 | `/admin/comments` 查看待审 / 已发布评论，批准或删除（即时同步本地索引） |
| 仪表盘统计 | 总评论数、评论趋势、按文章评论统计来自博客本地 SQLite 索引 `comment_index`，不直接外呼 remark42 |
| 主题联动 | 评论组件跟随本站亮 / 暗模式并同步当前配色（`REMARK42.changeTheme`） |
| 独立页面 / 说说 | 不显示评论区（仅文章详情页嵌入） |

总开关关闭时：评论区不渲染、不请求 remark42，评论数不显示（前端按 0 处理），后台审核页也不外呼。

> 主题接入契约见 [theme-guide.md](theme-guide.md#必备能力契约评论--加载动画)：每个主题都要提供
> `partials/comments.html`、在 `post.html` 引入并显示评论数、列表模板在评论开启时显示评论数；
> `tests/front_pages.rs::all_builtin_themes_support_comments` 会逐一校验所有内置主题。

## 二、部署前提（同域子路径 `/comments/`）

1. **remark42 与博客同域部署在 `/comments/` 子路径**（例如 nginx 把 `https://blog.example.com/comments/` 反代到 remark42）。
   浏览器端嵌入地址由 `SITE_URL` 派生为 `{origin}/comments`，**与 `base_path` 无关**（如站点在 `/blog` 下，评论宿主仍是 `{origin}/comments`）。
2. 博客数据库里的文章链接与 canonical 使用 `SITE_URL`（可配 `base_path`），评论线程 URL 与之一致：
   `{site_url}{base_path}/post/{uuid}`；若 `site_url` 仍是占位符，评论计数会全部查成 0。
3. remark42 侧需开启 **匿名评论（anonymous）** 或按站点需要配置管理员（`ADMIN_PASSWD` / `ADMIN_SHARED_ID`）；
   博客后台通过 `COMMENTS_ADMIN_PASSWD` 以 Basic Auth 调用 remark42 管理 API，口令**不下发浏览器、不写进仓库 / 镜像 / 模板**。
4. 若开启审核（remark42 的 `moderator` / 审核配置），新评论进入「待审」，在博客后台 `/admin/comments` 批准后才计为已批准评论数。

参考的 remark42 配置（与博客 `.env` 保持一致）：

```yaml
services:
  remark42:
    image: umputun/remark42:latest
    environment:
      - REMARK_URL=https://blog.example.com/comments
      - SITE=blog.example.com
      - ADMIN_PASSWD=<与博客 .env 中 COMMENTS_ADMIN_PASSWD 一致>
      - AUTH_ANON=true
      # 可选：开启审核，待审评论会出现在博客后台「评论」页
      # - MODERATOR_EMAILS=...
```

## 三、环境变量

生产由部署侧（容器 `.env`）注入；`config.toml` 中的同名小写字段（`site_url` / `comments_api_url` / `comments_site_id` /
`comments_admin_passwd` / `comments_sync_interval_secs`）可作兜底，环境变量非空时覆盖。

| 环境变量 | 说明 |
|---|---|
| `SITE_URL` | 站点公开地址（canonical / OG / 评论计数线程 URL 用），如 `https://blog.example.com`；宿主地址 `{origin}/comments` 也由它派生 |
| `COMMENTS_API_URL` | 博客服务端访问 remark42 的地址（如 `http://host.docker.internal:8091`）；用于评论计数、评论审核与本地索引同步 |
| `COMMENTS_SITE_ID` | remark42 的 `SITE`（站点标识） |
| `COMMENTS_ADMIN_PASSWD` | remark42 的 `ADMIN_PASSWD`，**仅服务端调用管理 API 用**；浏览器拿不到它 |
| `COMMENTS_SYNC_INTERVAL_SECS` | 评论本地索引的后台同步间隔（秒），默认 `300`；`0` 关闭同步 |

`config.example.toml` 中对应注释见「评论系统」一节。

## 四、后台「评论」页（`/admin/comments`）

- **文章评论总开关**：表单提交到 `POST /admin/comments/toggle`（会话 + CSRF），写入 `settings.comments_enabled`（`1` 开启 / `0` 关闭），默认关闭。
  REST API `GET /api/settings` / `PATCH /api/settings` 仍可读写该键（白名单兼容）。
- **待审 / 已发布评论区**：需要 `COMMENTS_API_URL`、`COMMENTS_SITE_ID`、`COMMENTS_ADMIN_PASSWD` 三项都配置；
  页面实时调用 remark42 的 `GET /api/v1/last/1000?site=...`（管理员 Basic Auth 视角，含待审评论），**最多展示最近 1000 条**。
  缺任一项时页面只显示配置提示，不发起外呼；请求失败会显示错误原因（如「remark42 管理口令无效」）。
- **批准 / 删除**：`POST /admin/comments/approve`、`POST /admin/comments/delete`（CSRF），服务端调 remark42 管理 API；
  成功后**即时更新本地 `comment_index`**（批准置为非待审，删除移出索引），无需等下一轮同步。

> 说明：remark42 没有独立审核后台，管理员控件只在其评论组件内；本站只启用匿名登录，浏览器端拿不到管理员身份，
> 所以审核能力接在博客自己的后台，口令只留在服务端。

## 五、评论数统计口径

- 评论数**只统计已批准评论**，与 remark42 公共计数接口同口径（`GET /api/v1/count` / `POST /api/v1/counts`），只用
  `COMMENTS_API_URL` + `COMMENTS_SITE_ID`，不需要管理员口令。
- 单个请求超时 2 秒；remark42 不可达或返回错误时按 0 处理并记 warn，不拖慢博客页面。
- 未配置 `COMMENTS_*` 或总开关关闭时，页面不请求 remark42，评论数不显示。
- 待审评论只在后台「评论」页的待审区可见，不计入评论区以外的评论数。

## 六、本地评论索引 `comment_index`（仪表盘统计）

背景：remark42 没有「按时间范围统计全站评论」的接口，`/last/{limit}` 最多 1000 条，评论量一大仪表盘统计就会失真。
博客把 remark42 评论的**最小字段**同步进自己的 SQLite：

```sql
comment_index(id, url, post_id, created_at, pending)
```

- 只存评论 id / 线程 URL / 文章 / 时间 / 待审状态，**不含评论正文**；remark42 仍是唯一真源，后台审核页实时走 remark42 API。
- 后台任务按 `COMMENTS_SYNC_INTERVAL_SECS`（默认 300 秒，0 = 关闭）执行：
  - **全量**：`GET /api/v1/admin/export?site=...&mode=stream`（流式 NDJSON），写临时表后整表替换（WAL 下读者看到旧快照）；
    用于首次同步、距上次全量超过 6 小时，或增量返回满 1000 条时兜底。
  - **增量**：`GET /api/v1/last/1000?site=...&since=<游标毫秒>`（含待审），只同步新评论；返回满 1000 条时直接退回全量，避免丢数据。
  - 游标保存在 `settings.comment_index_cursor_ms`；同步时间与最近错误保存在 `comment_index_last_sync_at` /
    `comment_index_full_sync_at` / `comment_index_last_error`。
- 同步失败只记日志与错误信息，保留上一次索引，下轮自动重试，不影响博客其它功能。
- 后台批准 / 删除评论会即时更新索引（见上节）。
- 仪表盘的总评论数、评论趋势、按文章评论排行都查本地索引，因此**不受 `/last` 1000 条限制**，请求也不外呼 remark42。

## 七、常见问题

- **评论框不显示**：检查总开关是否开启，且 `SITE_URL`（用于派生 `{origin}/comments`）与 `COMMENTS_SITE_ID` 均非空；
  浏览器控制台看是否请求 `{origin}/comments/web/embed.mjs`。
- **评论数全是 0**：确认 `SITE_URL` 是真实公开地址（含 `base_path`，若站点部署在子路径），且 remark42 的 `SITE` 与
  `COMMENTS_SITE_ID` 一致；评论线程 URL 需为 `{site_url}{base_path}/post/{uuid}`。
- **审核页提示未配置**：补齐 `COMMENTS_API_URL` / `COMMENTS_SITE_ID` / `COMMENTS_ADMIN_PASSWD` 后重新部署。
- **审核页只显示最近 1000 条**：这是 remark42 `/last` 的接口上限；仪表盘统计走本地索引不受此限。
- **评论不计数**：待审评论需在后台「评论」页批准后才计入已批准评论数。
