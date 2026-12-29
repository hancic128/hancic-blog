# Changelog

本项目遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/) 与 [Semantic Versioning](https://semver.org/lang/zh-CN/)。

## [Unreleased]

### 新增

- **流量分桶（统计口径修正）**：访问日志按 UA / Referer 落成互斥的**桶**，
  后台「访问构成」表逐桶列出，人数与机器数一目了然：
  - `human` 真人浏览器 / `ai_user` AI 助手代真人取页（ChatGPT-User 等）→ **计入真实阅读**；
  - `unknown` 无 UA / `search` 搜索引擎爬虫 / `ai_crawler` AI 训练爬虫 /
    `seo_tool` SEO 工具 / `scanner` 扫描器 / `fake` 伪装浏览器 / `bot_other` 其他爬虫
    → 不计入真实阅读；`self` 自家机器互访 → 任何口径下都不计入。
  - `ai_user` 与 `ai_crawler` 特意分开：`ChatGPT-User` / `Claude-User` 是**真人**点了
    AI 助手里的「打开原文」（唯一值得投入的机器→人通道），而 `GPTBot` / `ClaudeBot` /
    `OAI-SearchBot` 是机器自己抓——过去两者被混为一谈，把引荐来的真人一起剔掉了。
- **后台「仅真人 / 含爬虫」口径开关**：仪表盘与访问分析页顶部可随时切换
  （`?bots=1`），REST API 同理（`include_bots=1`）；分桶构成表两种口径下都完整返回。
- **伪装机器人车队识别**（`services::fleet`）：靠**行为分布**而不是 UA 关键字抓机器人——
  同一个 UA 出现在大量不同 IP、横跨多个国家、几乎不带 referer、且 24 小时均匀分布
  （真人有作息，脚本不会）。访问分析页「伪装机器人」板块可一键扫描与人工标记；
  只有「本身就不像真人浏览器」（结构特征缺失 / 浏览器版本早已过时）的候选才会被自动标记，
  其余仅列出待确认，避免误伤真实读者。标记后历史访问改判，文章阅读数同步回落。
- **统计忽略 IP**（站点设置 → 统计忽略 IP）：自家机器的 IP / CIDR 网段，
  它们的互访单独归入「自家互访」桶，既不计入真实阅读也不计入爬虫量。
- **Cloudflare 边缘拦截规则**（`docs/cloudflare-bot-rules.md` + `docs/cloudflare-ruleset.json`）：
  放行 Cloudflare 已验证的搜索引擎爬虫与 AI 检索代理（含 `*-User`），
  把 Semrush / Ahrefs / MJ12 / DotBot / SERanking / DataForSeo / ShapBot 等
  SEO 工具爬虫与扫描器挡在应用之外。
- **邮件正文品牌头像**：订阅确认、新文章通知与测试邮件正文顶部统一显示品牌头像
  （`themes/modern/static/brand/avatar.png`，48px 圆角方，随主题静态资源公网可达）。
  阿里云 DirectMail 的 HTML 正文由程序拼入；腾讯云 SES 模板（245492 / 245493 / 245494）
  内写死同一固定地址。
- **SEO 三件套（动态生成）**：
  - `/robots.txt`：屏蔽 `/admin`、`/api/`、`/search`、`/subscribe/`，显式放行
    GPTBot / OAI-SearchBot / ClaudeBot / PerplexityBot 等 AI 搜索与抓取器，并给出 Sitemap 绝对地址。
  - `/sitemap.xml`：已发布文章（canonical 的 slug 地址）、独立页、分类、专栏、标签、轨迹与入口页，
    带 `lastmod`（取 `updated_at` 与发布时间较晚者）。
  - `/llms.txt`（llmstxt.org 约定）：给大模型的站点索引，列出专栏 / 分类 / 文章 / 页面及摘要与订阅源地址。
- **JSON-LD 结构化数据**：文章页 `BlogPosting`（标题、摘要、canonical URL、作者、发布 / 修改时间、
  字数、分类、标签、分享图）、独立页 `WebPage`、首页 `WebSite`；输出到 `<head>` 时转义 `<` 防注入。
- **每页独立的 `<title>` 与 meta description**：四个内置主题统一消费 `page_title` / `page_description`；
  文章 / 独立页 / 分类 / 专栏 / 标签 / 归档 / 说说 / 订阅 / 搜索等页面各有自己的标题与描述，
  搜索页输出 `noindex, follow`。
- **AI 引用统计**：访问分析页新增「AI 助手引荐访问」（ChatGPT / Perplexity / Claude / Gemini /
  DeepSeek / 豆包 / Kimi / 腾讯元宝 / 通义千问 / Copilot 等来源）与「AI 爬虫抓取」
  （GPTBot / ClaudeBot / PerplexityBot 等 UA 命中）两张统计卡，REST API 返回
  `ai_referral_views` / `ai_crawler_views`。
- **Google Search Console 站点验证**：新增站点设置 `google_site_verification`（后台「站点设置 → 站点信息」），
  填写内容后四个内置主题的 `<head>` 输出 `<meta name="google-site-verification" ...>`；
  留空不输出。`/api/settings` 可读写该键。

### 修复

- **文章标题旁的「阅读 N」不再被爬虫撑大**：`posts.views` 只累加真人阅读，
  机器人的访问量单独记到新增的 `posts.bot_views`。
  升级时按新口径**一次性重算**历史 `posts.views`（旧库里它是「所有访问数」，
  爬虫、扫描器、自家机器互访全被计入）。
- **`Claude-User` / `ChatGPT-User` 不再被当成爬虫**：过去与 `ClaudeBot` 同规则命中，
  真人从 AI 助手点进来的阅读被剔掉了；现在归入 `ai_user` 桶，计入真实阅读。
- **历史访问重新分桶**：`page_views` 新增 `bucket` 列，升级时按新口径回填全部历史记录，
  并纠正旧库里被误判的 `device`。
- **测试临时目录不再无限堆积**：测试数据目录按 `hancic-test-{kind}-{tag}-{pid}` 命名，
  进程退出后不会自动删除——每个目录含主题副本 + `ip2region.xdb`（约 60MB），
  跑几十轮测试就能在 `/tmp` 里堆出几十 GB（实测一次全量测试跑完是 878 个目录、33GB）。
  现在每轮测试开始时会按「目录名末尾的 PID 是否还存活」清掉上一轮的残留，
  并行跑的其他测试目录不动。

### 变更

- **文章 canonical 改为可读的 slug 地址**（`/post/{slug}`，独立页 `/page/{slug}`，关于页 `/about`）；
  旧 `/post/{uuid}` 地址 308 永久重定向到 slug（`Location` 做百分号编码）。
- **评论线程 URL 仍固定为历史 UUID 地址**：`comment_thread_url` 经 `remark_config.url` 注入，
  已存评论不因 canonical 改变而丢失。
- **订阅源（RSS / Atom）条目链接与 canonical 对齐**为 slug 地址。


## [1.5.5] - 2026-12-21

### 修复

- **移动端侧栏入口可见**：`default` / `modern` / `medium` 主题在窄屏（≤1280px）不再隐藏侧栏，
  改为落到正文下方正常文档流——订阅更新、最热专栏、本页导航、文章目录、按月份归档等入口
  在手机端同样可用（与 `economist` 一致）。
- **移动端横向溢出**：`modern` 移动端抽屉导航不再把页面撑宽（`site-header` 裁掉横向溢出）；
  四个主题文章内的宽表格在窄屏改为容器内横向滚动。

## [1.5.0] - 2026-12-20

### 新增

- **品牌视觉资产（寒蝉「折翼 H」）**：新增品牌标志与整套图标资产，统一站点识别：
  - 标志（`themes/modern/static/brand/mark.svg`）：两竖为蝉之双翅立身、一横为双翅合拢的
    V 形折（同时读作 H），中点菱形为翅缝，是唯一可换的强调色部件。
  - 图标与清单：`favicon.ico`（16/32/48 三档内嵌）、`favicon.svg` 与 16–96 PNG、
    `apple-touch-icon.png`(180)、`icon-192/512.png`、`icon-maskable-512.png`、
    `avatar.png`、`site.webmanifest`。
  - 分享卡片：`og-default.png` / `og-default-dark.png`（1200×630）与横版锁定组合
    `lockup-horizontal.png`。
  - 主题集成：`modern` 主题头部输出 SVG/PNG 多尺寸 favicon、apple-touch-icon、
    manifest 与 `theme-color`；站点未配置 `site_logo` 时页头回退到内联品牌标志
    （`currentColor` 跟随明暗、`var(--accent)` 跟随主题强调色）。
  - `theme-color` / `og` 资产均随主题分发，切换主题不丢；旧水墨蝉插画归档至
    `brand/legacy/` 保留为独立素材。
- **社交分享图可独立配置**：新增站点设置 `og_image`（后台「站点设置 → 社交分享图」），
  分享卡片（og:image）不再只能复用站点 Logo；留空时沿用原行为（回退 `site_logo`）。
  支持外链图（完整 URL 原样保留）。`PATCH /api/settings` 白名单新增 `og_image`。
- **品牌资产生成器**：`scripts/brand/`（`mark.js` 唯一定义源 +
  `build.mjs` 导出全部光栅资产并同步页头内联 SVG）。

### 变更

- **移除内置 `journal` 主题**：内置主题缩减为四套（default / modern / medium / economist）。删除
  `themes/journal/` 源码、`docs/themes/theme-journal.png` 截图与 journal 专属 e2e 用例；README / 主题文档 /
  主题速览图同步为四套。
- **移除页脚重复的「订阅更新」按钮**：底部 `footer-feed` 与侧栏按钮重复，default / medium / modern 页脚不再渲染，
  `economist` 页脚「订阅」栏只保留 RSS / Atom 链接。
- **所有主题统一页面加载动画**：前台四个主题共用与后台一致的加载态（顶部 4px 滑动进度条 + 居中 40px spinner
  + 半透明遮罩，`--accent` 着色，尊重 `prefers-reduced-motion`）；同源链接点击 / 表单提交时触发，跨页通过
  `sessionStorage`（`front-nav-loading-at`）续接并补足 400ms 最短可见时长。
- **所有内置主题都接入评论系统**：新增 `all_builtin_themes_support_comments` 测试逐一校验四个主题的详情页评论组件
  与列表页评论数，主题指南补充评论接入契约。
- **管理后台登录页 logo 换为品牌标志「蝉形 H」**：原铅笔图标替换为与 `modern` 主题页头同款的内联品牌标志（`currentColor`、圆洞 mask 镂空）。
- **管理后台 favicon 与博客页一致**：后台布局、登录页、初始化页统一输出品牌 favicon（`/static/favicon.ico` /
  `favicon.svg` / 32px / 16px PNG，取自博客 modern 主题品牌资产）。
- **站点 Logo 展示形状**：`modern` 主题 `.site-logo` 由圆形改为 8px 圆角方，与方形图标资产一致。
- **后台悬浮目录滚动时淡入、停止滚动后自动淡出**：仪表盘 / 访问分析 / 评论 / 订阅管理 /
  站点设置 / 系统设置 / 备份与恢复 页的悬浮目录在滚动停止约 1.4 秒后自动淡出，再次滚动
  重新淡入；鼠标悬停或键盘聚焦时保持显示。

## [1.3.3] - 2026-12-20

### 变更

- **邮件订阅范围改为层级 + 互斥**：`/subscribe` 的订阅范围按「全部文章 / 分类 / 专栏」三组展示，
  组间互斥（勾选任一组后其余组清空并禁用，前端脚本与后端校验双重保证；分类与专栏同时提交会报
  「只能选择其中一类」），组内仍可多选。
- **后台悬浮目录改为覆盖式并扩展到更多页面**：访问分析等页的滚动目录不再通过 `padding-right`
  给内容让位（不占布局宽度），直接浮在内容上层并加深阴影；仪表盘 / 评论 / 订阅管理 /
  站点设置 / 系统设置 / 备份与恢复 页也加上同款悬浮目录（滚动后显示、当前区块高亮）；
  帮助页的常驻目录保持原有让位排版。

### 修复

- **前台页面切换卡顿与缺少加载反馈**：
  - 主题页脚不再同步加载 highlight.js（约 1MB）与 mermaid（约 3.3MB），改由 `main.js`
    检测页面里确有代码块 / mermaid 块时再按需加载；普通页面只加载 `main.js`。
  - 服务端新增 gzip / brotli 响应压缩（`tower-http` `CompressionLayer`），HTML / CSS / JS / JSON
    体积大幅缩小。
  - 点击站内链接或提交表单时顶部显示 2px 进度条（`.nav-progress` + `html.is-navigating`），
    整页跳转期间即时给出反馈，页面恢复 / 超时后自动清除。
- **后台概览统计卡同行**：总阅读 / 总点赞 / 总评论三张卡改为每行 3 张，与上一行（文章 / 说说 / 附件）
  对齐，不再出现第三行只剩一张卡的空位。

## [1.3.2] - 2026-12-20

### 修复

- **腾讯云 SES 签名缺空查询串行**：TC3 的 CanonicalRequest 少了 CanonicalQueryString 的空行
  （应为 `POST\n/\n\n...`），真实腾讯云返回 `AuthFailure.SignatureFailure`；补上该空行并更正
  签名测试向量（此前向量是按同一错误实现算出来的，未能发现）。

## [1.3.1] - 2026-12-20

### 新增

- **腾讯云 SES 模板发送**：账号未开通「自定义发送内容」权限时只能用审核通过的模板发信。
  后台「订阅管理」新增「订阅确认模板 ID / 新文章通知模板 ID / 测试邮件模板 ID」
  （`settings.email_template_confirm` / `email_template_notify` / `email_template_test`，默认空）；
  配置后确认邮件、发文通知、测试邮件改走 `SendEmail` 的 `Template` 字段，
  变量 JSON（`TemplateData`）自动截断到 800 字节以内；留空仍按 Simple 直发。
  模板变量与固定链接约定见 README「文章订阅」一节。

### 修复

- **腾讯云 SES Simple 直发的请求格式**：`Simple` 改为顶层字段（此前误放在 `Content.Simple`），
  `Html` / `Text` 改为 base64 编码，发件人别名写入 `FromEmailAddress`（`别名 <邮箱>`）；
  此前该请求会被腾讯云 SES 拒绝。

## [1.3.0] - 2026-12-20

### 变化

- **评论开关并入「评论」页**：站点设置里的文章评论开关移到后台评论页（`/admin/comments`），
  侧栏「评论审核」改名「评论」；评论页顶部提供「文章评论」开关（开关样式，保存后 302 回本页），
  新增 `POST /admin/comments/toggle`（会话 + CSRF）。站点设置表单与校验不再包含 `comments_enabled`
  （`/api/settings` 写白名单保留兼容）。
- **侧栏内容分组菜单统一短标签**：评论、订阅、附件、分类、专栏、轨迹（2 字，去掉「管理 / 库 / 标签」）。
  订阅页页面标题仍为「订阅管理」，仅侧栏标签变短。

## [1.2.9] - 2026-12-20

### 变更

- **订阅入口更醒目**：首页右侧栏在「最热专栏」上方新增「订阅更新」按钮（全部主题；RSS 与邮件订阅均关闭时隐藏）。
- **移除标签订阅源**：`/tag/{slug}/feed.xml`、`/tag/{slug}/atom.xml` 已移除（404），`/subscribe` 不再列出标签，
  标签页也不再输出订阅源自动发现，缩短订阅页长度。
- **订阅页样式统一主题**：`/subscribe` 列表链接改为主题文字色 + 悬停强调色（去掉默认蓝色下划线），
  RSS / Atom 链接使用主题强调色。
- **邮件订阅范围支持多选**：`/subscribe` 的订阅范围改为复选框列表，可同时勾选多个分类 / 专栏；
  勾选「全部文章」时其余选项自动取消并禁用（服务端同样只保留 `all`）。一次提交只发一封确认邮件
  （列出全部待确认范围），一个确认链接同时激活所有范围；确认「全部文章」后自动清理该邮箱其它范围。
  `subscribers` 新增 `confirm_group` 列（幂等迁移，旧确认链接按原 `token` 兼容）；发文通知按邮箱去重，
  同一邮箱订阅多个命中范围也只发一封。

## [1.2.8] - 2026-12-20

### 新增

- **仪表盘评论统计改用本地索引（面向大评论量）**：新增 `comment_index` 表与后台同步任务，
  由 remark42 的 **全量导出**（`GET /api/v1/admin/export?mode=stream`，NDJSON 流式解析）首次建立索引，
  之后默认每 300 秒用 `GET /api/v1/last/1000?since=<游标>` 增量拉新；满 1000 条或距上次全量超过
  6 小时自动退回全量，待审/删除状态靠全量与后台审核页操作对齐（批准/删除即时更新索引）。
  仪表盘的总评论卡、评论趋势、评论量排行改查本地 SQLite，不再受 `/last` 最多 1000 条的限制，
  页面请求也不再外呼 remark42。新增 `comments_sync_interval_secs`（环境变量
  `COMMENTS_SYNC_INTERVAL_SECS`，默认 300，0 关闭）；同步失败保留旧索引并写
  `comment_index_last_error`，下轮自动重试。新增 `tests/comment_index_sync.rs`。
  上一版「最近 1000 条评论」的实现已移除。

## [1.2.7] - 2026-12-20

### 新增

- **文章订阅（RSS / Atom）**：新增全站 `/feed.xml`、`/atom.xml` 及分类 / 专栏 / 标签
  粒度的 `/category/{slug}/feed.xml|atom.xml`、`/column/{slug}/feed.xml|atom.xml`、
  `/tag/{slug}/feed.xml|atom.xml`（均取最近 30 篇已发布普通文章，绝对链接由
  `SITE_URL` + `base_path` 派生，`Cache-Control: public, max-age=1800`；RSS 含
  `content:encoded` 全文，Atom 含 `content`）；新增 `/subscribe` 订阅总览页；
  后台「订阅管理」新增总开关（`settings.rss_enabled`，默认 1 开启，
  `/api/settings` 可写白名单同步加入），关闭后订阅源与订阅页 404；全部主题
  （default / economist / journal / medium / modern）在 `<head>` 输出订阅源自动发现
  （分类 / 专栏 / 标签页额外输出该范围订阅源），页脚显示「订阅」入口。
- **邮件订阅（阿里云 DirectMail / 腾讯云 SES）**：新增 `subscribers` /
  `subscriber_deliveries` 表（`MIGRATION_004`）与 `services::email` /
  `services::subscriptions`。读者在 `/subscribe` 选择范围（全部文章 / 分类 / 专栏）并
  留下邮箱，双重确认（48 小时有效确认链接）后生效；文章发布（后台或 REST API 从草稿
  转为已发布 / 直接发布）时异步向匹配的已确认订阅者发送通知邮件，邮件内含文章链接与
  专属退订链接；支持去重（同一订阅者同一文章只发一次）与每日发送上限（按站点时区自然
  日计数）并记录成功 / 失败投递。两种服务商签名均已实现：阿里云 `SingleSendMail`
  （RPC HMAC-SHA1 表单）、腾讯云 `SendEmail`（TC3-HMAC-SHA256 JSON 请求头签名）。
  `/subscribe` 在 RSS 或邮件订阅任一开启时可用；邮件订阅默认关闭
  （`settings.email_sub_enabled=0`）。
- **后台「订阅管理」独立菜单**：新增 `/admin/subscriptions`（侧栏内容管理分组）与管理
  模块，集中维护 RSS / Atom 开关、邮件订阅开关、推送服务配置（服务商 / AccessKey /
  发件人 / 地域 / 接口地址 / 每日上限）、测试发送、订阅者列表与删除、发送记录查看。
  站点设置页移除原「订阅」区块；AccessKey Secret 只写不回显（留空保持原值），
  `GET/PATCH /api/settings` 返回时脱敏为 `********`。
- **评论总开关 + 全主题评论支持**：后台「站点设置 → 评论」新增「文章评论」开关
  （`settings.comments_enabled`，默认 0 关闭；`/api/settings` 可写白名单同步加入）。
  开启后全部主题（default / economist / journal / medium / modern）的文章详情页
  显示评论区（remark42 内嵌，宿主由 `SITE_URL` 派生 `{origin}/comments`、site id 取
  `COMMENTS_SITE_ID`，不再写死 `blog.hancic.site`），文章列表 / 搜索 / 专栏 / 详情
  统一显示评论数；关闭时评论数一律 0 且不请求 remark42。economist 原先只对
  `post.id == 202` 单篇白名单开放评论的逻辑移除，改走全局开关。
- **发布日历覆盖近 1 年**：首页热力图由近半年（26 列）扩为近 1 年（53 列 × 7 行，
  周日对齐，`calendar_window` 计算窗口）；default / journal / medium / modern 文案改为
  「近一年发布动态」，窄屏热力图支持横向滚动（格子最小 6px）。
- **订阅功能评估文档**：新增 `docs/订阅功能评估.md`，评估全部 / 分类 / 专栏 / 标签粒度的订阅能力，
  对比 RSS/Atom、邮件推送（阿里云 DirectMail / 腾讯云 SES）、微信公众号三类国内渠道，
  给出分阶段方案与工作量估算。

## [1.2.6] - 2026-12-20

### 新增

- **仪表盘评论统计**：顶部新增「总评论」卡片；趋势图新增「评论数」第三条曲线（与阅读、点赞同横轴，
  按站点时区自然日）；文章排行新增「评论量」指标，可按评论数排序（`?metric=comments`）。
  评论数来自 remark42（服务端拉取最近 1000 条评论），只统计已发布评论；未配置 `COMMENTS_*`
  或请求失败时降级为 0/空，不影响仪表盘其它数据。
- **访问分析页新增悬浮目录**：滚动超过约 240px 后出现右侧固定目录（复用帮助页 `.api-toc` 样式，
  含滚动高亮当前区块），≤1100px 隐藏（内容宽，不设静态退路）。
- **来源路径可点击**：访问分析「来源页面」表由「只列路径」改为「域名 + 路径」聚合，
  每行渲染为可点击的完整 URL（新开标签）；为此新增 `analytics::by_referer_page`
  （原有 `by_referer_path` 保留给 REST API，不动返回结构）。
- **后台统计链接改为跳博客阅读页**：仪表盘文章排行的标题、访问分析的「站内互链」（来源与目标）、
  「单篇来源下钻」与「实时访问流」里的文章标题，统一改为指向博客前台阅读页
  （`base_path + /post/{uuid}` 或 `/page/{slug}`，新标签），不再跳后台编辑页。
- **README 补充评论系统说明**：新增「评论系统（可选，remark42）」一节，说明可配合的 remark42
  部署形态（同域子路径 `/comments/`）、`economist` 主题的评论框/评论数/后台「评论审核」入口，
  以及 `SITE_URL` / `COMMENTS_API_URL` / `COMMENTS_SITE_ID` / `COMMENTS_ADMIN_PASSWD` 环境变量；
  特性清单同步补上评论相关条目。

### 变更

- **阅读模式悬浮按钮图标语义化**：全部主题（default / economist / journal / medium / modern）
  的文章详情页与独立页右下角「阅读模式」按钮，原图标是「合上的书 + 叉号」（叉号语义偏「关闭」，
  与「退出阅读模式」不对应）。改为「摊开的书」表示进入阅读模式、「向内收拢的箭头」表示退出阅读
  模式，与按钮实际动作一一对应；SVG 结构（viewBox / stroke 样式 / class 名）不变，CSS 无需调整。
- **README 的 CI 徽章修正**：workflow 文件早前从 `ci.yaml` 改名为 `deploy.yml`（仓库同时迁移到
  `hancic128/hancic-blog`），README 徽章仍指向旧路径，点开会落到 GitHub 的
  "This workflow does not exist"。徽章链接更新为 `deploy.yml` + 新仓库路径；
  CONTRIBUTING 的 clone 地址一并更新。

## [1.2.5] - 2026-12-18

### 新增

- **文章评论数**：前台文章卡片（首页 / 归档 / 分类 / 标签 / 专栏 / 搜索）、文章详情页
  和后台文章列表 / 仪表盘排行都显示 remark42 评论数。前台在服务端一次批量调
  `POST /api/v1/counts`（详情用 `/api/v1/count`），同一页只发一次请求；失败只记 warn
  并回落为 0，不阻塞页面。新增 `tests/comments_counts.rs`（mock remark42）。
  - **线程 URL** 必须是 `site_url + /post/{uuid}`（评论组件用 `window.location.origin +
    pathname`）；配置新增 `SITE_URL` 环境变量覆盖（app-deploy 的 blog compose 默认
    `https://blog.hancic.site`）。这同时修掉 canonical / OG 长期指向
    `https://your-domain.example` 的问题（之前评论线程被迫不用 canonical 的原因）。
- **评论组件配色与主题同步**：之前 `theme: "auto"` 只看系统 `prefers-color-scheme`，而博客
  的亮暗还受本地 `hancic-theme` / `data-mode` 控制；两者不同步时 iframe 背景透明 →
  「亮底浅字 / 暗底深字」，评论文字像融进背景。现在按博客当前生效模式显式给
  `light/dark`，监听 `data-mode` 与系统偏好变化并调 `REMARK42.changeTheme`；同时把
  remark42 的 `--primary-text-color` / `--secondary-text-color` / `--primary-background-color`
  / `--line-*` 等映射到 economist 主题的纸/墨/红令牌（亮暗各一套）。

## [1.2.4] - 2026-12-18

### 新增

- **后台新增「评论审核」页（`/admin/comments`）**：接入 remark42 评论系统的审核能力，
  侧栏「内容管理」组里新增入口（不再是之前那个同源独立的 `/comments/admin.html` 孤儿页）。
  - 页面分「待审评论 / 已发布评论」两栏，每条可**批准**（仅待审）或**删除**；操作走博客
    后台会话 + CSRF 表单，结果以 `?msg=` / `?err=` 回显。
  - 博客服务端用 `COMMENTS_ADMIN_PASSWD` + Basic Auth 调 remark42 管理 API；口令只从环境变量
    注入，**不下发浏览器、不写进模板**。配置项：`COMMENTS_API_URL` / `COMMENTS_SITE_ID` /
    `COMMENTS_ADMIN_PASSWD`（缺任一项时页面只显示配置提示）。
  - 列表数据源是 remark42 的 `GET /api/v1/last/1000?site=...`：管理员 Basic Auth 会带上
    待审评论；`/api/v1/find` 不带 url 时不返回待审（实测），所以不用它。
  - 评论以原文（Markdown 源码）自动转义展示，不把评论 HTML 以 safe 方式塞进后台页；
    文章链接仅允许 http(s)。
  - 新增 `tests/admin_comments.rs`：本地 mock remark42 验证列表渲染、批准/删除转发
    （含 Basic Auth）、CSRF 失败不触发外呼。
- 配置：`Config` 新增 `comments_api_url` / `comments_site_id` / `comments_admin_passwd`
  字段，`Config::apply_env_overrides()` 从环境变量读取；生产由 app-deploy 的 blog compose
  注入，并在宿主 `.env` 提供。

## [1.2.3] - 2026-12-17

### 修复

- **评论线程 URL 改用当前页面 URL（remark42 默认）**：v1.2.2 用 `share.canonical_url`
  作为线程键，而线上 `config.toml` 的 `site_url` 仍是占位符 `https://your-domain.example`
  （预演实测，线上页面的 canonical 也是它）——评论线程会被绑到错误域名。改用
  `window.location.origin + pathname`；文章路由会 301 到 `/post/{uuid}`，路径稳定。
  v1.2.2 未部署上线。（canonical 本身指错是既有问题，不在本次改动范围。
  `site_url` 一旦修好，两种写法才会一致；此前不依赖它。）

## [1.2.2] - 2026-12-17

### 新增

- **文章页评论区（验证期：单篇白名单）**：economist 主题的文章页在 **post.id == 202**
  （《每个月花500块钱买彩票VS买指数》）下渲染 remark42 评论框，其余文章一律不出现。
  评论系统跑在 gz、经同域子路径 `https://blog.hancic.site/comments/` 提供 ——
  同域子路径而不是独立子域，避免第三方 cookie 被拦导致登录态随机掉。
  外壳样式与 economist 主题对齐（报头红小标题 + 粗线分隔），打印时隐藏。
  如果要给更多文章开评论：在 `themes/economist/templates/post.html` 的白名单条件里
  加 post.id（`{% if post.id == 202 or post.id == 197 %}`）后重新发版。

### 说明

- **评论先审后发**：remark42 侧 `PREMODERATION=all`，评论提交后进待审队列、
  公开页不可见，作者在后台批准后才公开；后续待审提醒由 DSH 定时任务每日查。
- **只对白名单开放**：`<section class="post-comments">` 与 remark42 的 embed 脚本
  都包在 `post.id` 判断里，未列入的文章不会加载任何评论脚本（不产生额外请求）。
- 评论系统本身的部署（app-deploy 的 `services/hancic-comments`、nginx 的
  `location ^~ /comments/`）在各自仓库，这里只记博客侧的模板改动。

## [1.2.1] - 2026-11-09

### 修复

- **镜像搬运在最后一步失败，线上一直停在旧镜像**：app-deploy 把镜像从 ghcr 搬到阿里云 ACR 时，层全部推成功后报 `error from registry: unknown manifest class for application/vnd.oci.empty.v1+json`。根因是 buildx 默认生成的 provenance attestation 会让 OCI index 多出一个 `unknown/unknown` 条目，其 config mediaType 正是阿里云 ACR 不认的 `application/vnd.oci.empty.v1+json`（config 内容为空 JSON `{}`）。CI 构建已关闭 `provenance` / `sbom`，index 只剩 `linux/amd64` 一个条目，ACR 正常收。

## [1.2.0] - 2026-11-08

### 新增

- **后台新增「访问分析」页（`/admin/analytics`）**：把此前只落在日志里、从未被看见的访问数据全部挖出来，覆盖 8 个维度——
  - **真实访客**：独立访客数（UV）、新客 vs 回访、人均阅读篇数、爬虫占比
  - **设备构成**：桌面 / 移动 / 平板 + 浏览器 + 操作系统（UA 解析）
  - **来源明细**：完整来源域名 + 对方站点的具体路径（不再只归成 11 类平台）
  - **搜索关键词**：读者当时在搜什么（从 Referer 的 `q` / `wd` 等参数抽取并解码）
  - **时段热力**：星期 × 小时（7×24 格），据此判断发文时机
  - **站内互链**：哪篇站内页面引荐了哪篇文章
  - **单篇来源下钻**：每篇文章各自的流量来自哪里
  - **实时访问流**：最近访问的滚动列表（文章 / 设备 / 来源 / 地区）

  侧栏新增导航项，仪表盘页头加「访问分析」入口。

- **爬虫识别与剔除**：新增 UA 解析模块（`services::ua`），识别搜索引擎爬虫、社交预览抓取、通用监控与 AI 抓取器。**访问分析的所有面向读者的指标默认剔除爬虫**，爬虫量单独展示为一张卡。
  在本站真实数据上实测：9,277 条访问记录里 **5,363 条（57.8%）是爬虫**——此前仪表盘的「总阅读」被虚高了一倍以上，「真实阅读」实为 3,914。
- **Referer 解析**（`services/referer`）：域名 / 路径 / 搜索关键词三段式拆解，百分号解码。
- **存量数据回填**：`page_views` 早已存了 `ua` / `referer` / `ip`，本次新增的 `device` / `browser` / `os` / `ref_domain` / `ref_path` / `search_query` / `visitor_id` 七列由启动时的幂等迁移**从既有数据重新解析回填**——升级后旧流量立即可分析，而非从升级那一刻起才有数据。
- **REST API**：`GET /api/analytics` 返回上述全部维度（鉴权同其它 `/api` 端点）。
- **MCP**：新增 `get_analytics` 工具，工具数 47 → 48。

### 修复

- **站内互链判定被直接访问挤掉**：`internal_links` 原实现是「SQL 先取 Top N、再在应用层按域名过滤」——直接访问（无 Referer，量最大）会占满名额，导致站内链接一条都取不到。域名过滤已下沉到 SQL（主域 / `www.` 前缀 / 任意子域三种形态一并匹配）。
- **访问分析页统计卡排成锯齿形**：本页的 `.analytics-stat-grid .stat-card { grid-column: span 2 }`（0,2,0）优先级低于基础规则 `.stat-grid .stat-card:nth-child(n+4) { grid-column: span 3 }`（0,3,0），6 张卡排成 3+2+1 而非 3+3。选择器已提到与基础规则同级。

### 测试

- 新增 `tests/admin_analytics.rs`（6 个用例）：各维度渲染、爬虫剔除口径、新老客划分、单篇下钻、站内互链回归（覆盖上述「被挤掉」缺陷）、REST API 鉴权与返回口径。
- 新增 `services::ua` 与 `services::referer` 单元测试（UA 分类、爬虫识别、百分号解码、域名/路径/关键词解析）。
- 新增 `e2e/tests/admin-analytics.spec.ts`（2 个用例）：真实浏览器下验证 8 个板块齐全、热力图铺满 7×24 格、统计卡排成 3+3、区间筛选回显。
- `tests/common/mod.rs` 增加 `init_tracing()`：测试不初始化 tracing 时，后台页渲染失败的日志会被丢弃，只看得到 500 看不到原因。

## [1.1.11] - 2026-10-28

### 新增

- **《经济学人》式排版主题 `economist`**：新增一套报纸密排风格的前台主题（`themes/economist/`：14 个模板 + 1583 行 CSS + 主题级设计契约 `DESIGN.md`），**不改任何 Rust 代码**，符合「主题只靠目录交付」的约定。
  - 报头＝黑条工具行（搜索 + 明暗切换）→ 红块站名（白字红底）→ 栏目导航；首页＝头版式（首条头条占两栏 + 提要，其余密排三栏）＋「简报」说说区（日期栏 + 文字行）＋右栏（专栏 / 发布日历数据框）；文章页＝分类眉题 ＋ 大标题 ＋ 提要 ＋ 元信息行 ＋ 窄栏正文（40em 行宽，首段下沉首字）＋ 右栏目录；归档 / 分类 / 标签 / 专栏为双栏密排；页脚黑底白字分栏；另附打印样式（隐藏交互件、外链补 URL）。
  - 配色为暖纸白 ＋ 单一报头红（`#E3120B`，小字红 `#B3120C`），零圆角、零阴影、零渐变，全靠发丝分隔线与栏线分版；中文只用系统字族（PingFang / Source Han Sans ＋ 宋体 / Noto Serif），不外链字体、不引第三方 CDN。
  - 本主题**不吃 `data-accent`**（红是唯一强调色），因此不含配色选择器与悬浮工具球：明暗切换归入报头工具条、回到顶部与联系方式归入页脚，页面保持「印刷品无悬浮 chrome」。暗色按「夜版印刷」实现（纸变墨、墨变纸、红降饱和提亮），highlight.js 的 GitHub 浅色配色改为变量驱动，明 / 暗 / auto 三态均正确。

### 测试

- `tests/themes_load.rs` 新增「仓库内所有主题的模板都必须能构建」用例，避免今后新增主题时模板语法错误拖垮整站渲染。
- 明暗两套共 26 组前景/背景对比度实测全部达 WCAG AA（正文最低 5.05:1、小字红 6.03:1、报头红块白字 4.82:1）；首页 / 归档 / 说说 / 专栏 / 搜索 / 分类 / 标签 / 轨迹 / 404 / 文章 / 独立页共 12 个前台页逐页渲染验证通过。

## [1.1.10] - 2026-10-17

### 新增

- **编辑器链接可编辑 / 取消**：把光标放进链接（或选中链接文字）后点工具栏链接按钮，弹出「编辑链接」对话框——地址框预填当前地址，可改地址，另有「取消链接」按钮（去掉链接样式、保留文字）。此前只能插入链接，无法修改或移除。`assets/vendor/milkdown/src.js` 新增 `linkAt`/`setLinkHref`/`unsetLink`（定位光标所在连续 link mark 区间），`admin.js` 新增 `hancicLinkDialog` 复用现有模态框；按钮提示同步更新。

## [1.1.9] - 2026-10-12

### 修复

- **博客正文中部分 `**加粗**` 显示为源码而非加粗样式**：渲染前的「强调边界修复」`fix_bold_boundaries` 建立在错误前提上——实测 pulldown-cmark 0.13.4 原生就能正确渲染 `中文**加粗**结尾`、`a**b**c` 等紧贴汉字的加粗，无需预处理。而该函数按文档内星号的全局出现顺序做奇偶配对来判定 opener/closer，一旦出现先于加粗的单个 `*`（乘法 `3 * 4`、脚注星号、`*斜体*`），配对即错位，把空格插到 `**加粗**` 内侧 → 加粗退化成字面 `** 加粗 **`。现整段删除该预处理，直接交给 pulldown 原生分隔符规则（`src/markdown.rs`）。
- **文章编辑器中文输入法按空格确认时光标跳位**：光标所在块的源码标记（`#`/`>`/`**`/`[` 等）由自研 `mdHint` 装饰插件在每次事务重建；拼音/日文 IME 组合期间这些 widget 紧贴组合文本重建，与 ProseMirror 组合期保护逻辑叠加会扰动光标。现组合输入期间冻结装饰重建（捕获 `compositionstart`/`compositionend` 标志），并对「文档与选区都未变」的事务复用旧装饰，减少无谓重建。

### 新增

- **编辑器支持 Typora 式加粗 / 链接输入**：输入完整的 `**加粗**` 或 `[文字](url)` 即转成加粗 / 链接样式。内置 strong 输入规则要求两侧为非单词字符，中文紧贴（`中文**加粗**`）不匹配，且完全没有链接输入规则——故用 `$inputRule` 补两条；转换后恢复 storedMarks，避免链接 / 加粗标记残留到后续输入。`assets/vendor/milkdown/src.js` 改动后已用 `@milkdown` 7.22.0 重新打包 `milkdown.min.js`。

## [1.1.8] - 2026-10-07

### 新增

- **REST API 扩展：把原先只有后台 UI 才能做的操作补进 `/api`**，使 MCP（及任何 Bearer 客户端）能覆盖博客的绝大多数操作：
  - 文章：`GET /api/posts` 新增 `type=post|page|all` 查询参数；创建/更新支持 `post_type`（`post` 文章 / `page` 独立页面）——此前列表与创建把类型硬编码为 `post`，独立页面（如「项目」页）既建不了也列不出来，只能按 id 读写。
  - 附件：`DELETE /api/attachments/{id}`（删磁盘文件 + 记录，204）。
  - 站点设置：`PATCH /api/settings` 局部更新（白名单 10 键，复用后台设置页校验）。
  - 系统设置：新增 `GET` / `PATCH /api/system`（`theme_mode` / `timezone` / `date_format`）。
  - 主题：`POST /api/themes/import`（上传 zip 安装）、`DELETE /api/themes/{name}`（卸载）。
  - 轨迹：`POST /api/trails/import`（multipart 上传 GPX）、`PATCH` / `DELETE /api/trails/{id}`。
  - 专栏：`POST /api/columns/reorder`、`POST /api/columns/{id}/posts/reorder`。
  - 统计：`POST /api/stats/clear`（清空阅读明细）。
  所有新端点复用 `require_admin_or_token`（Bearer token 或后台会话），删改类操作仍是「token 具备写权限」。

- **MCP 工具随之上线至 47 个**（原 35）：新增 `update_settings` / `get_system_settings` / `update_system_settings` / `import_theme` / `uninstall_theme` / `import_trails` / `update_trail` / `delete_trail` / `delete_attachment` / `reorder_columns` / `reorder_column_posts` / `clear_stats`，并给 `list_posts` / `create_post` / `update_post` 加 `post_type`。`mcp/hancic_mcp.py` 与集中托管的 `hancic-mcp-server` 保持同步。

### 变更

- **帮助页**：MCP 段工具数 34 → 47，补上集中托管（`hancic-mcp-server`，一个 URL + Basic）接入方式；REST API 参考补齐上述新增端点。

### 测试

- 新增 `tests/api_extended.rs`（post_type 建/列/取、settings/system 写校验、stats 清零、专栏排序、附件删除、轨迹写鉴权）；`mcp/tests` 覆盖 `post_type` 参数。`cargo clippy --all-targets -- -D warnings` 干净，全量 `cargo test` 通过。

## [1.1.7] - 2026-09-26

### 修复

- **帮助页目录改为右侧固定悬浮导航（journal 同款竖向边线）**：此前目录是正文顶部的一整块，滚动正文就看不到、也无法定位当前段落。现改为 `position: fixed` 悬浮在右侧栏位，与左侧常驻侧栏左右对称；条目样式对齐 journal 主题导航——左侧 2px 竖向 accent line，hover 长到 60%、当前阅读区块满高（`.is-active`），滚动监听按「视口上方 120px 内最靠下的标题」打标。目录限高 `calc(100vh - 120px)`（底部留 94px 给右下角悬浮按钮组，折叠 FAB 不再压住目录末段）；≤1100px 无悬浮空间，退回正文顶部的静态目录块（两列 / 单列平铺）。同时修掉目录里长条目的拆词换行：`word-break: normal` + `overflow-wrap: break-word`，`/api/attachments` 这类长路径整体换行，不再把「统计」拆成两行。
- **仪表盘「省份明细」由行内折叠改为分页对话框**：原来的行内 `<details><summary>展开</summary>` 一展开就把表格行撑高、宽屏下列宽被拉长、内容溢出。现改为「查看明细」按钮（`.region-detail-trigger`，带 `data-country` / `data-region-count` / `aria-haspopup="dialog"`）打开分页对话框：标题「省份明细 · 国家」，meta 行给出「共 N 个地区（按阅读量降序，每页 8 条）」，列表每页 8 条（8 × 38px ≈ 304px，桌面与 375px 都能整行放下，不出现半截行），「上一页 / 页码 / 下一页」翻页、末页自动禁用；弹窗限宽 480px、列表区 `max-height: min(52vh, 340px)` 内部滚动，任何视口都不溢出、不留大片空白；Esc / 点击遮罩 / 「关闭」均可关闭并回焦触发按钮。省份数据仍留在行内 `hidden` 的 `.region-detail-list` 里，无 JS 时数据仍在文档中。

### 测试

- `cargo test` 全绿（31 lib + 全部集成测试）、`cargo clippy --all-targets -- -D warnings` 干净。
- `tests/admin_stats.rs`：`dashboard_region_detail_groups_by_country` 去掉对 `<details>` 的依赖，改为断言页面不再出现 `<details>`、美国行含 `region-detail-trigger` + `data-country="美国"`、行内 hidden 列表仍含「加利福尼亚：2 / 纽约：3」。
- `e2e/tests/admin-ui.spec.ts`：帮助页用例重写为「目录 `position: fixed` + `.panel` 仍是单列文档流 + 目录在正文右侧 + 正文水平居中 + 滚动 900px 后目录仍在原位 + 滚到底 `#mcp` 项取满高竖线 + 1280×620 短视口下目录底边不压 `.fab-main`」；新增地区分布用例（页面无 `details`、注入 34 个省份行、断言标题 / `1 / 5` / 每页 8 条、弹窗宽 ≤520 且完全落在视口内、列表高 ≤60vh 且无被裁切的半截行、翻到 `5 / 5` 剩 2 条且「下一页」禁用、Esc 关闭）。Playwright 23/23（desktop + 375px），连跑无 flake。

### 部署

- 镜像 `…/hancic128/hancic-blog:v1.1.7`（`APP_VERSION=v1.1.7` build-arg 注入），自动部署到 sh 主机（hancic.site / blog.hancic.site）。

## [1.1.6] - 2026-09-26

### 修复

- **后台版本徽章显示真实 release tag（不再是 v0.1.0）**：v1.1.5 的徽章取编译期 `env!("CARGO_PKG_VERSION")`，Cargo 包版本是 0.1.0，与发版 tag 不同源。现改为优先读运行时环境变量 `APP_VERSION`（CI 用 `--build-arg APP_VERSION=${{ github.ref_name }}` 把 tag 烘进镜像），新增 `resolve_app_version()` 归一化去掉 `v` 前缀（模板统一补 `v`），未注入或显式为 `dev`（本地 `cargo run` / 本地构建）时回退 Cargo 版本。单测覆盖 `v1.1.6` / `2.0.1` / `" v1.1.6 "` / `dev` / 空串 / `None`。
- **后台侧栏部署时间含时分秒且不再被截断**：恢复含秒格式后「最近部署 2026-09-26 20:07:03 部署」单行 206px > 侧栏可用 191px，秒与后缀被 `text-overflow: ellipsis` 吃掉。改为「标签 + 值」两行结构（`.admin-deploy-label` / `.admin-deploy-time`），任何宽度都完整可见；e2e 增加 `scrollWidth ≤ clientWidth` 防回归断言。
- **后台整页跳转加载动画看不到**：v1.1.5 只有 3px 顶栏细线，且动画随旧文档卸载立即消失，用户基本无感。现为「顶栏 4px 进度条 + 页面居中 40px spinner + 全屏半透明遮罩 rgba(0,0,0,0.32)」；新增跨页「续接」——点击导航把起始时间写进 `sessionStorage`，新文档解析到这里立即恢复加载态并补足 400ms 最短可见时长（内网 SSR 再快也看得见），`admin.js` 的 `clearLoading` 在续接期间不插手，另加 8s 兜底避免遮罩一直蒙着；`prefers-reduced-motion` 下停动画保留静态 spinner。
- **后台帮助页网格布局错乱**：v1.1.5 用 grid 把「目录」与正文分成两列，但 `.api-toc` 与 `.panel-section` 是兄弟节点，每个 section 被排成独立一行、行高互相撑开——目录块右侧留下大片空白、正文段落被拉开。改回单列文档流：目录作为正文顶部一整块、条目多列平铺（>1100px 三列 / ≤1100px 两列 / ≤720px 单列），正文依次向下排，页面整体保持水平居中。

### 测试

- `cargo test` 全绿（31 lib + 全部集成测试）、`cargo clippy --all-targets -- -D warnings` 干净。
- `tests/admin_flow.rs`：新增 `extract_admin_deploy_time()` 取 `.admin-deploy-time` 元素文本；部署时间断言改为 `NaiveDateTime::parse_from_str("%Y-%m-%d %H:%M:%S 部署")` + ±1 天容差，时区用例（UTC）同步跟随。
- `e2e/tests/admin-ui.spec.ts`：帮助页用例由「左右两列并排」改为「单列 + 目录在正文上方 + 不出现网格」；侧栏用例新增版本徽章 `vX.Y.Z`、部署时间含秒、且不截断断言；loading 用例重写为「点击导航立刻出 spinner + 遮罩（等 0.15s 过渡到位再断言）→ 新文档续接加载态 → 最短时长后自动收起并清掉标记」。Playwright 22/22（desktop + 375px），admin-ui 连跑 3 次无 flake。
- 排障记录：新增的模板注释里出现「上一页」三字，命中 `tests/admin_stats.rs` 中「排行不应分页」的全局文本断言，已改写注释措辞。

### 部署

- 镜像 `…/hancic128/hancic-blog:v1.1.6`（`APP_VERSION=v1.1.6` build-arg 注入），自动部署到 sh 主机（hancic.site / blog.hancic.site）。

## [1.1.5] - 2026-09-26

### 新增

- **后台侧栏底部版本徽章 + 部署时间**：侧栏折叠按钮上方新增 `.admin-meta` 区，pill 样式 `.admin-version-tag` 显示 `v0.1.0`（`env!("CARGO_PKG_VERSION")` 注入），下方一行小字显示「最近部署 YYYY-MM-DD 部署」（按 `settings.timezone` 换算、去时分秒以适配窄列）；折叠态整组隐藏。版本与发版 tag 不同源——Cargo 版本号是二进制版本，发版 tag（v1.1.x）是发布标记，后续若要跟随 release tag 可走 build arg。
- **后台切换菜单 page-load 加载动画**：body 首插 `.admin-loading-bar`（顶栏 3px 进度条，`@keyframes admin-loading-slide` 1.1s 循环）；`.admin.js` 拦截同源 nav `<a>` 点击（跳过 `target=_blank / href=# / 下载`）给 bar 加 `.is-loading`，`pageshow` + `DOMContentLoaded` 清除；`prefers-reduced-motion` 直接禁用动画。整页 SSR 跳转期间不再出现「点了没反应」。

### 变更

- **journal 左侧侧边菜单栏 hover/active 竖向 accent line**：`.nav-item > a::before` hover 半高（60%），加 `.nav-item.is-active > a::before` / `.nav-dropdown.is-active > a::before` 显示满高（100%）竖线 + 软底强调；`.main.js` 新增 `initNavActive()` 按当前 pathname 前缀匹配最长 href 自动打 `.is-active`（`/` 与 `/admin` 精确匹配，其余路径按 `path === p || path.startsWith(p + '/')` 边界匹配）。
- **journal 内容区右侧导航栏竖向边线样式**：`.side-toc a / .side-months a / .side-tags a` 加 `::before` 竖线 + `position: relative; padding-left`；hover 半高（60%）、`.is-active` 满高（100%）+ accent 文字 + 600 字重；`.side-month-active / .side-column-active` 沿用旧类兼容现有模板同款竖线。
- **journal 说说列表按容器宽度裁剪 + 仅溢出项显示折叠按钮**：`moment_item.html` 预览去掉固定 `truncate(length=40)`，由 CSS `text-overflow: ellipsis` 单行截断；`.main.js` 的 `initMomentToggle()` 改用 `scrollWidth > clientWidth + 1` 检测溢出（`requestAnimationFrame` 等首屏 layout 完成、`resize` 后重测）——短文本自动加 `.moment-short` 展开并隐藏折叠按钮，长文本按容器宽度截断后显示折叠按钮。双栏 / 单栏切换、字号变化都能正确响应。
- **后台品牌区 hover 不显示下划线**：`.admin-brand:hover` 显式 `text-decoration: none`，覆盖全局 `a:hover { text-decoration: underline }`。
- **后台内容区宽屏自适应**：`.admin-content` 由固定 `max-width: 1120px` 改为 `clamp(1120px, 70vw, 1600px)`——1920px 视口下从 ~1044 拉到 ~1344；侧栏（236px）+ 内容 padding 仍受父容器限宽时不撑出。
- **后台帮助文档页水平居中**：`.panel:has(.api-toc)` 由单列流式布局改为 grid（`minmax(220px, 280px) minmax(0, 1fr) gap: 32px`）；`.api-toc` 由 `position: fixed` 改为 sticky（与左侧常驻侧栏同款）；`.admin-content:has(.panel > .api-toc)` 用 `clamp(960px, 80vw, 1320px)` 水平居中；≤1100px 堆叠为单列（toc 在内容上方）。

### 测试

- `cargo test` 30 lib + 全部集成测试通过；`cargo clippy --all-targets -- -D warnings` 干净。
- `tests/admin_flow.rs`：部署时间断言改用 `NaiveDate::parse_from_str` + ±1 天漂移容差（应对跨午夜边界），并新增 `admin-version-tag` + `v0.1.0` 断言；`admin_brand_deploy_time_follows_site_timezone` 同步更新。
- `e2e/tests/admin-ui.spec.ts`：品牌区用例改为断言侧栏底部 admin-meta + 版本徽章 + 部署时间 + hover 不下划线；帮助页用例改为「水平居中 + toc 在左 / 内容在右」语义；新增 page-loading 用例（进度条元素 + keyframes 定义 + 未加载时 opacity=0）；新增内容区响应式用例（1280 ≤ 视口-侧栏、1920 比 1280 宽 ≥100px 且 ≤1600）。
- `e2e/tests/journal-ui.spec.ts`（新）：3 用例——左侧 nav 自动 active 满高竖线、右侧 toc 链接 hover 显示竖线、说说短文本自动展开 + 长文本窄屏折叠按钮显示。

### 部署

- 镜像 `…/hancic128/hancic-blog:v1.1.5`，自动部署到 sh 主机（hancic.site / blog.hancic.site）。

## [1.1.4] - 2026-09-26

### 新增

- **journal 主题源码入库**（`themes/journal/`）：此前该主题只以 zip 形式导入线上数据卷，仓库里没有源码——既无法在 CI/本地 E2E 回归，也无法随镜像内置。现与 default/medium/modern 同构入库，`entrypoint.sh` 启动时自动同步进数据卷（容器重建即到位，无需手动重导）。
- **后台品牌区最近部署时间**：站名下方新增小字「最近部署 YYYY-MM-DD HH:MM」。部署即容器重建即进程启动，故取 `AppState.started_at`，按「系统设置 / 时区」换算后展示；时区改动即时跟随。

### 变更

- **模板热重载**：`themes::ThemeTeraCache` 按主题名缓存 `Arc<Tera>`（读锁快路径 + 双重检查写锁），递归模板最大 mtime 判定失效；切主题、重新导入同名主题、卸载主题均即时生效，不再需要重启服务（后台提示语同步由「重启服务后完全生效」改为免重启）。
- **journal 双栏铺满**：≥1280px 两列由固定 `820px + 245px` 居中改为 `minmax(0, 1fr) 245px` 铺满 `.layout-two-col`，与分类/标签页版式一致，左右不再多留白；侧栏无内容时自动回退居中单列。正文列宽覆盖用 `:where()` 包裹保持 0-1-0 特异性，避免盖掉阅读模式的 46rem 限宽。
- **journal 右侧栏竖线样式**：右侧悬浮侧栏加 `border-left` 与左内边距，卡片背景/边框/圆角/阴影抹平，与左侧常驻侧栏同款；`.heatmap` 限宽 860px，`.site-footer` 不再限宽。
- **后台品牌区改为链接**：整块（logo + 站名）可点击，新标签页打开博客首页；hover/focus 只提亮文字不铺底色，focus-visible 加内描边；侧栏折叠时站名与部署时间一起隐藏。

### 测试

- `cargo test` 33/33 二进制全绿；`cargo clippy --all-targets -- -D warnings` 通过；Playwright E2E 17/17（desktop + 375px）。
- 新增 `tests/admin_flow.rs::admin_brand_deploy_time_follows_site_timezone`：系统时区改 UTC 后品牌区小字必须跟变，防写死 UTC+8。
- 新增 `e2e/tests/journal-layout.spec.ts`：双栏占满容器（左右贴边、列间距 <48px）、侧栏 `border-left: 1px`、阅读模式仍回 46rem 居中。
- 新增 `tests/admin_themes.rs` 断言：激活主题后下一次前台请求即渲染新主题模板（热生效，无须重启）。

## [1.1.3] - 2026-09-25

### 变更

- **后台字号全量令牌化（规范 02/10 收口）**：`assets/admin.css` 裸 px 字号清零。原 120 处 `font-size` 中仅 19 处引用令牌，现 114 处使用 `var(--text-xs/sm/base/lg/xl)`、6 处保留 em 相对值（编辑器标题与代码，相对排版）。其中 49 处为同值无损替换（12/14/16/18px）；45 处非标准值（13 / 13.5 / 12.5 / 11 / 15 / 17px）对齐最近令牌，单处视觉差 ≤ 1px。
- **新增 `--text-display: 27px`**：仅供仪表盘统计大数字（`.stat-num`）使用，是唯一允许超出 5 级字号体系（12/14/16/18/20px）的字号；令牌注释与 `docs/admin-design-tokens.md` 已标注该例外与防回潮约定。

### 测试

- `assets/admin.css` 字号全部走令牌，无裸 px 值；括号配平与改动前一致。
- `cargo test` 全绿、`cargo clippy --all-targets -- -D warnings` 通过、Playwright E2E 15/15（desktop + 375px）。

## [1.1.2] - 2026-09-23

### 新增

- **仪表盘累计口径**：日期范围仅控制阅读/点赞趋势；总阅读、总点赞、文章排行、地区分布、跳转来源全部改为累计口径。文章排行支持阅读量/点赞量切换。
- **地区分布国家汇总**：所有国家/地区按国家行汇总，省份明细保留在地图 tooltip 与表格展开项中；国内及港澳台统一归入中国。
- **时间戳回填脚本**：`scripts/backfill_published_at.py` 默认 dry-run，显式 `--apply` 才写回；只改 `published_at`，保留正文、浏览量、点赞数与 `updated_at`，并输出审计 JSON。

### 修复

- MCP `list_posts` 改为返回文章摘要，不再携带 `content_md`，避免文章列表响应被正文截断；取正文仍用 `get_post`。
- 后台侧栏折叠按钮移回侧栏底部；帮助页目录固定在视口右侧且不遮挡正文；移动端顶部菜单按钮改为靠右对齐。
- 文章编辑器链接按钮：有选区时为原文字套链接，无选区时追问链接显示文字；粘贴图片兼容 `clipboardData.items` 回退；上传接口返回 HTML 时显示可读错误，不再暴露 JSON 解析异常。

### 测试

- 新增仪表盘累计口径、排行切换、国家地区归并、来源计数一致性 Rust 集成测试。
- 新增链接、上传错误处理、侧栏折叠、帮助目录、移动端菜单对齐 Playwright E2E。
- 新增时间戳回填脚本单元测试与 MCP 列表摘要单元测试。

## [0.4.0] - 2026-09-16

### 新增

- **REST API 文章时间戳端口**（路线 v1.10 落地）：PATCH `/api/posts/{id}` 支持 `published_at` / `updated_at` RFC3339 字段（`published_at` 三态：缺失/null/RFC3339；`updated_at` 二态：缺失/RFC3339）；新增专用白名单端点 `POST /api/posts/{id}/timestamps` 用于事后回填到非工作时间窗口，至少传一字段否则 400。MCP `update_post` 加同名字段、新工具 `set_post_timestamps(post_id, published_at, updated_at, clear_published_at)`。`docs/ai-integration.md` 同步补 3.4 字段表 + 3.5 专用端点说明。
- **CI 发版 workflow 改造**（路线 v1.10b 落地）：`docker + deploy` job 从 push-tag 自动触发改为 `workflow_dispatch + inputs.tag` 手动触发；tag 在非工作窗口（工作日 08:00–09:30 / 22:30–01:30 或任意周末）由人在 Actions 页面 dispatch 输入，避免发版时间戳落在京东工作时间（10:00–22:00）。镜像 tag 跟随 `inputs.tag`，上海部署拉 `${{ inputs.tag }}` 而非 `latest`。

### 修复

- 帮助页目录格式：`admin.css` `.api-toc ul` 去掉 `display: flex; flex-wrap: wrap`（把目录项挤一行的根因），改为块级，每项一行；嵌套 `ul` 加 `padding-left: 1.25rem` 缩进表达层级。
- 前台右下悬浮按钮组：`#back-top` 从「垂直堆叠在主按钮上方」改为「与主按钮同水平、左侧间距 12px」（三主题 CSS + JS 同步），`layoutFloats` 移除 back-top 让位分支，只保留阅读模式按钮让位逻辑。fab 展开不再遮挡回顶按钮。

### 测试

- `tests/services_posts.rs` +5：自定义 `published_at` / 自定义 `updated_at` 跳过自动刷 / 不传仍自动刷 / 专用 `update_post_timestamps` / None 不写库。
- `tests/api_posts.rs` +2：PATCH 时间戳（含非法 400）+ 专用端点（成功/清空/空 body 400/非法 400/无 token 401）。
- `services_posts.rs::list_posts` 回归保险：`list_paginate_by_category_keeps_items_total_consistent` 覆盖「按分类筛选 + 分页 + content_md 不拼接」（P1-G 待办描述基于过期数据，加测试兜底）。
- 全量 `cargo test` 0 failed（含 Playwright E2E 9/9）。

## [0.3.0] - 2026-09-06

### 新增（后台）

- 仪表盘：顶部统计卡两行自适应布局；文章排行固定 Top 10（去分页）；日期快捷新增「全部」（?range=all）；跳转来源改环形图；地区分布改**全球地图**（ECharts + 本地世界省界，按国家着色，随主题 accent/明暗联动）+ 明细列表分页
- 帮助文档页（侧栏新增菜单项）：集中 REST API 使用说明与 MCP 集成章节；Token 页原「接口使用说明」入口移除
- REST API 补齐：说说列表/详情/更新（部分更新）、附件库列表、标签创建（幂等）、站点设置只读、主题列表/切换、徒步轨迹列表/详情（?with_coords=1）
- MCP server 扩展至 **34 个工具**：新增说说读写、附件库、标签、设置、主题、轨迹 10 个工具，文档（后台帮助页 / mcp README / AI 集成指南）同步
- 后台默认主题色显式 emerald（未选择时 data-accent=emerald + 色板顺序）
- 悬浮按钮组交互与观感：hover 展开细化、移动端隐藏「折叠菜单」项、退出按钮实底（原亮色近透明）
- 附件库卡片 / 上传页 / 附件选择弹窗 UI 规范化（字号层级、间距、内边距）；主题管理卡片描述/作者固定高、按钮组贴底对齐；新建分类/标签/专栏统一为 Primary 按钮

### 新增（前台，default / modern / medium 三主题）

- 顶栏明暗/配色按钮收敛为右下**折叠式悬浮组**（与后台一致：hover 到主按钮展开、移出收起、展开动画、配色面板向左弹出）；联系卡片并入组内
- 回到顶部 / 阅读模式按钮保持独立悬浮，悬浮组展开时自动向上让位（保持 14px/12px 间距）

### 修复

- 阅读/点赞趋势与统计范围统一按**站点时区**自然日分组（此前 UTC 分组，M51 关闭；settings.timezone 配置）
- 前台配色面板弹出不再遮挡组内按钮；后台入口与控件按规范统一
- modern / medium 移动端抽屉导航导致的 375px 横向滚动
- 博客悬浮组 hover 误触发（折叠时触发区收窄为主按钮）
- trails E2E 断言与前台「点击卡片=选中聚焦」行为对齐（E2E 全绿 9/9）

### 新增（此前 Unreleased 内容随本次版本化）


- 首页「更新日历」→「发布日历」：只统计文章发布与说说，文章更新不再计入（三主题文案/样式同步）
- 专栏页默认按发布时间倒序（最新在前），显式 `?sort=` 仍走通用排序
- 阅读模式移动端内边距收窄；medium 主题代码块复制按钮样式补全

### 构建

- Dockerfile：`CARGO_SOURCE_INDEX` 镜像源覆盖前移至依赖层之前（镜像源可覆盖全部构建阶段，上海直连 crates.io sparse index 卡死时使用）
- `.dockerignore` 排除 `._*` / `.DS_Store`；`deploy-local.sh` 打包 `COPYFILE_DISABLE=1`——杜绝 macOS AppleDouble 元数据进镜像（8-28 线上 54 个 `._` 模板文件教训）

## [0.2.1] - 2026-08-28

### 新增

- 网站 favicon（default / medium / modern 三主题）
- 5 项体验优化
- medium 主题标签折叠按钮样式

### 修复

- 阅读按钮与联系按钮间距（按各主题 contact-fab 实际尺寸计算）
- 阅读模式保留联系方式卡片（仅隐藏返回顶部）；阅读图标移至联系图标上方 + hover 提示气泡
- 列表列宽 / 热力图占满容器宽度 / meta 对齐；medium 热力图占满容器宽度（对齐 default）

## [0.2.0] - 2026-08-28

### 新增

- **徒步轨迹功能**：后台轨迹管理（上传 GPX 自动解析/统计/DP 抽稀/编辑/删除）+ 前台 `/trails` 总览与 `/trails/{id}` 详情（Leaflet 本地化、高德卫星瓦片、排序/搜索）；导航新增「轨迹」类型
- **文章 URL 切换为 UUID**：前台文章链接 `/post/{uuid}`，旧 slug 链接 308 重定向（页面类型保留自定义 slug）
- 专栏管理优化：卡片折叠/展开 + 卡片间拖拽排序、专栏内文章拖拽排序、选择文章下拉自动向上弹出
- 站内搜索框、正文复制全文、env 语法高亮、热力图 tooltip 样式完善（08-26 线上批次还原）
- CI：GitHub Actions 仅打 tag（`v*`）时触发（分支 push/PR 不再消耗额度）；上海部署改后端直连 ghcr 拉镜像 + SSH 快速失败

### 修复

- modern 主题补齐排序条/专栏卡片/侧栏样式、两栏布局改正文居中 + 侧栏 fixed
- 移动端导航抽屉修复 + 轨迹徽标底色修正

## [0.1.5] - 2026-08-17

### 新增

- 专栏管理 REST API：GET/POST `/api/columns`、PATCH/DELETE `/api/columns/{id}`、GET/POST `/api/columns/{id}/posts`、DELETE `/api/columns/{id}/posts/{post_id}`（校验与后台一致：名称 ≤8 字、描述 ≤50 字）
- MCP Server 新增 7 个专栏工具：`list_columns` / `create_column` / `update_column` / `delete_column` / `list_column_posts` / `add_post_to_column` / `remove_post_from_column`
- 文章详情页 meta 两行布局：时间+统计行（发布/更新时间、阅读数、字数、阅读时长）与分类/专栏/标签行，分类与专栏带前缀
- 文章列表同时显示发布时间与更新时间
- 文章列表显示字数与预计阅读时长，排序新增「按阅读数」
- 默认导航种子内置「专栏」入口

### 修复

- 文章列表此前显示发布时间而按更新时间排序，现已显示更新时间，与排序一致
- 说说媒体链接缺失链接样式（默认蓝色下划线）
- 前台主题模板不同步导致 Docker 部署后回退旧模板

## [0.1.0] - 2026-08

首个可用版本。

### 新增

- **写作与内容**：Markdown（CommonMark + GFM），后台 milkdown 编辑器（严格标准、全屏、自动保存）；文章、独立页面、说说（支持图片/视频附件）
- **组织方式**：分类、标签、专栏（文章系列合集，前台卡片总览、侧栏导航、最热专栏）
- **前台**：更新日历热力图首页、最近说说时间线、最新文章；按更新时间/发布时间/阅读数排序；主题切换与配色切换；全文搜索（FTS5）；移动端响应式
- **后台管理**：仪表盘与阅读统计（含 IP 地域）、文章/说说/附件库、分类标签/专栏管理、站点设置（导航/社交/联系卡片/友情链接）、主题管理、系统设置、API Token、全量备份恢复、Halo 数据迁移
- **开放接口**：REST API 与 MCP Server 帮助页
- **工程化**：SQLite WAL 与幂等迁移、图片压缩、Docker（musl 静态编译）、GitHub Actions 测试/构建/自动部署、Playwright E2E

### 修复

- 后台移动端适配、配色面板超出视口
- 主题同步仅 default 的问题（改为同步全部内置主题）
- Clippy `-D warnings` 全绿

[Unreleased]: https://github.com/Angryshark128/hancic-blog/compare/v0.2.1...HEAD
[0.2.1]: https://github.com/Angryshark128/hancic-blog/releases/tag/v0.2.1
[0.2.0]: https://github.com/Angryshark128/hancic-blog/releases/tag/v0.2.0
[0.1.5]: https://github.com/Angryshark128/hancic-blog/releases/tag/v0.1.5
[0.1.0]: https://github.com/Angryshark128/hancic-blog/releases/tag/v0.1.0
