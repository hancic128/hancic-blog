# 寒蝉 Hancic

![hancic 演示：前台阅读 → 后台写作](docs/demo/demo.gif)

> 演示动图录自本地演示实例（中性示例数据），不含线上真实内容；实际界面以在线预览 / 自行部署后为准。

**想写个博客，不该先学一套运维。** hancic 把博客系统做成**一个静态二进制 + 一个 SQLite 文件**——`docker run` 起来就能写文章：不用装数据库、不用配反向代理、不用追着框架版本升级。

- **写作**：Markdown（CommonMark + GFM）所见即所得编辑器，支持全屏写作、自动保存
- **内容形态**：文章、独立页面、说说（动态），可附图片 / 视频
- **内容组织**：分类、标签、专栏（文章系列合集）
- **阅读体验**：全文搜索（FTS5）、日历热力图、亮暗主题、移动端响应式
- **后台**：仪表盘与访问分析、分类/专栏/主题管理、站点设置、订阅管理、备份恢复、Halo 数据迁移
- **开放**：REST API + MCP Server，可被 AI 工具直接调用
- **评论**：可接 remark42，文章显示评论数，后台「评论」页集中处理开关与待审/已发布评论
- **订阅**：RSS / Atom 订阅源（全站 / 分类 / 专栏 / 标签）+ 邮件订阅（阿里云 DirectMail / 腾讯云 SES），后台「订阅」页统一配置

[![Deploy](https://github.com/hancic128/hancic-blog/actions/workflows/deploy.yml/badge.svg)](https://github.com/hancic128/hancic-blog/actions/workflows/deploy.yml)

**在线预览**：<https://hancic.site/>

hancic（寒蝉）用 Rust 编写，以 SQLite 为存储，后端一次编译为静态二进制，配合 Docker 可部署到任意机器（NAS / 小主机 / 云服务器都行）。

## ✨ 完整功能清单

- **写作**：Markdown（CommonMark + GFM 扩展），后台 milkdown 编辑器，支持严格 Markdown 标准、全屏写作、自动保存
- **内容形态**：文章、独立页面、说说（动态，支持图片/视频附件）
- **组织方式**：分类、标签、**专栏**（文章系列合集，前台卡片总览 + 侧栏导航）
- **前台体验**：
  - 首页更新日历热力图（GitHub Contribution 风格）、最近说说、最新文章
  - 按更新时间/发布时间/阅读数排序，列表显示字数与预计阅读时长
  - 文章详情显示发布/更新时间、所属分类/专栏/标签
  - 主题切换（亮/暗/跟随系统）与配色切换
  - 移动端响应式，适配手机浏览
  - 站点搜索（SQLite FTS5）
  - 已接入 remark42 时，文章列表 / 详情显示评论数（首页、归档、分类、标签、专栏、搜索）
- **后台管理**（`/admin`）：
  - 仪表盘与阅读统计（含 IP 地域分布；阅读/点赞/评论趋势，按阅读/点赞/评论排行）
  - 访问分析（独立访客 / 设备构成 / 来源明细 / 搜索关键词 / 时段热力 / 站内互链 / 单篇下钻 / 实时访问流）
  - **评论**（`/admin/comments`）：文章评论总开关 + remark42 待审/已发布评论审核（批准 / 删除）；文章排行、来源下钻等链接直接打开博客阅读页
  - **订阅管理**（`/admin/subscriptions`）：RSS / Atom 总开关、邮件订阅总开关、阿里云 / 腾讯云推送配置与测试发送、订阅者与发送记录
  - 文章/说说/附件库管理
  - 分类标签、专栏管理（拖拽式编排文章）
  - 站点设置（导航、社交链接、联系卡片、友情链接、Logo）
  - 主题管理（导入/卸载/切换）、系统设置
  - API Token、全量备份/恢复、**Halo 博客数据迁移**
- **开放接口**：REST API + MCP Server 帮助页（可被 AI 工具直接调用）
- **工程化**：SQLite WAL、启动自动迁移（幂等）、图片自动压缩、Docker 镜像（musl 静态编译）、GitHub Actions 自动测试与部署

## 🌱 部署默认值

首次启动（新数据目录）会自动初始化一组开箱即用的默认值，之后在后台随时修改：

| 项 | 默认 | 修改入口 |
|---|---|---|
| 站点名称 | `我的博客`（`config.toml` 的 `site_name` 仅在数据库尚无设置时兜底） | 后台「站点设置」 |
| 后台密码 | **无预设密码**，首次访问 `/admin/setup` 设置（≥8 位） | `/admin/setup` |
| 前台主题 | `default`（内置 default / modern / medium / journal / economist 五套） | 后台「主题管理」 |
| 导航 | 首页 / 文章 / 专栏 / 轨迹 / 说说 / 关于 | 后台「站点设置」可增删排序、行尾眼睛隐藏某项 |
| 时区 | `Asia/Shanghai`（阅读统计按该时区自然日分组） | 后台「系统设置」 |
| 运行配置 | 见 `config.example.toml`（端口 / 数据目录 / 上传限制等） | 复制为 `config.toml` 后按需修改 |

## 🚀 快速开始

### 本地构建运行

要求：Rust 1.88（见 `rust-toolchain.toml`）。

```bash
cargo build --release

# 首次运行：生成默认配置
cp config.example.toml config.toml

./target/release/hancic config.toml
```

打开 <http://localhost:8090> 即见站点首页；首次访问 `/admin/setup` 设置后台密码。

> **初始密码**：系统**没有预设默认密码**（不存在 admin/admin 之类的初始口令）。
> 首次运行必须访问 `/admin/setup` 自行设置后台密码（至少 8 位，Argon2 哈希存储），
> 之后通过 `/admin/login` 登录。若忘记密码，可删除数据表中 `admin_password_hash` 设置项后重新走 `/admin/setup`。

> 数据库文件位于配置的 `data_dir` 下（默认 `./data/hancic.db`），启动时自动创建并执行迁移，无需手动建表。

### Docker 部署

```bash
docker build -t hancic .
docker run -d --name hancic -p 8090:8090 -v "$(pwd)/data:/data" hancic
```

镜像已内置 `default` / `modern` / `medium` / `journal` / `economist` 五套主题，首次启动自动同步到数据目录。

### Docker Compose 部署

仓库附带了 `docker-compose.yaml`（默认本地构建 `hancic:latest`；也可自行推送镜像后替换 `image`）：

```bash
# 使用发布镜像（GitHub Container Registry 拉取）
docker compose up -d

# 或先本地构建再启动
docker compose build && docker compose up -d
```

`docker-compose.yaml` 要点：

- **数据持久化**：命名卷 `hancic-data` 挂载到容器 `/data`（数据库、上传文件、运行时主题都在其中），删除重建容器不丢数据
- **自定义配置**：如需覆盖默认配置，取消 `./config.toml:/app/config.toml:ro` 挂载注释即可（参考 `config.example.toml`）
- **健康检查**：内置 `/api/health` 探测，`docker compose ps` 可查看健康状态
- **资源限制**：默认限制 1 CPU / 256M 内存（静态博客足够；上传/备份时留足余量）
- **自动更新**：打 tag 发布后 CI 自动构建并推送新镜像，服务器上 `docker compose pull && docker compose up -d` 即可升级

> 生产部署/回滚（含镜像中转、健康轮询、回滚）请使用 `scripts/deploy-sh.sh`，详见 [docs/deploy-sh.md](docs/deploy-sh.md)。

## ⚙️ 配置

配置文件为 TOML，常用项见 `config.example.toml`：

| 字段 | 默认 | 说明 |
|---|---|---|
| `host` / `port` | `0.0.0.0` / `8090` | 监听地址 |
| `data_dir` | `/data` | 数据目录（数据库、上传、主题） |
| `base_path` | `""` | 部署子路径（如 `/blog`），配合反向代理 |
| `site_name` / `site_desc` | `我的博客`（仅 DB 未设置时兜底） | 站点名称与描述 |
| `active_theme` | `default` | 前台主题 |
| `image_compress` | `true` | 上传图片自动压缩 |
| `upload_max_*` | 10M / 100M / 50M | 图片/视频/文件上传上限 |

站点名称、导航、社交链接等运行时设置均在后台「站点设置」页维护，订阅相关开关与邮件推送配置在后台「订阅管理」页维护（均存储在数据库中）。

### 💬 评论系统（可选，remark42）

评论引擎不在本二进制内；博客可以与同域子路径部署的 [remark42](https://remark42.com/) 配合使用（`/comments/`）。
后台侧栏 **「评论」**（`/admin/comments`）页打开「文章评论」总开关（`settings.comments_enabled`，默认关闭，可用 `/api/settings` 写）后，
全部内置主题的文章详情页都会嵌入评论框（宿主由 `SITE_URL` 派生 `{origin}/comments`，site id 取 `COMMENTS_SITE_ID`），
文章列表 / 搜索 / 专栏 / 详情同时显示评论数；关闭时不渲染评论区、也不请求 remark42。
该页同时提供 remark42 评论审核（待审 / 已发布，批准 / 删除）。

相关环境变量（生产由部署侧注入，`config.toml` 同名小写字段可作兜底；环境变量非空时覆盖）：

| 环境变量 | 说明 |
|---|---|
| `SITE_URL` | 站点公开地址（canonical / OG / 评论计数线程 URL 用），如 `https://blog.example.com` |
| `COMMENTS_API_URL` | 博客服务端访问 remark42 的地址（如 `http://host.docker.internal:8091`）；用于评论计数与后台审核 |
| `COMMENTS_SITE_ID` | remark42 的 `SITE`（站点标识） |
| `COMMENTS_ADMIN_PASSWD` | remark42 的 `ADMIN_PASSWD`，**仅服务端调用管理 API 用**；不要写进仓库或镜像，浏览器不会拿到它 |
| `COMMENTS_SYNC_INTERVAL_SECS` | 评论本地索引的后台同步间隔（秒），默认 `300`；`0` 关闭同步 |

评论数只统计已批准评论（与 remark42 公共计数接口同口径）；待审评论只在后台「评论」页的审核区可见。
未配置 `COMMENTS_*` 时，文章列表评论数显示为 0，后台审核页显示配置提示，博客其它功能不受影响。
评论组件会跟随博客当前亮暗模式并同步主题配色（`REMARK42.changeTheme`）。

**仪表盘评论统计**来自博客自己的 SQLite 索引 `comment_index`（由后台任务从 remark42 同步，默认每 5 分钟；
首次/每 6 小时全量导出、其余增量拉新）。因此不受 remark42 `/last` 最多 1000 条的限制，仪表盘请求也不外呼 remark42；
同步失败时保留上一次索引并在下轮重试。索引只存评论 id / 线程 URL / 文章 / 时间 / 待审状态，不含评论正文；
后台审核页批准或删除评论会即时更新索引。

### 📬 文章订阅（RSS / Atom / 邮件）

前台 `/subscribe` 为订阅总览页（RSS 与邮件订阅任一开启即可访问），首页右侧栏「最热专栏」上方有「订阅更新」按钮，
所有主题页脚也有「订阅」入口；`<head>` 输出 RSS / Atom 自动发现（分类 / 专栏页额外给出该范围订阅源），
后台侧栏 **「订阅管理」**（`/admin/subscriptions`）统一配置：

- **RSS / Atom**（`settings.rss_enabled`，默认开启）：`/feed.xml`、`/atom.xml` 及
  `/category/{slug}/`、`/column/{slug}/` 下的 `feed.xml` / `atom.xml`，
  取最近 30 篇已发布文章（不提供标签订阅源）；关闭后订阅源与订阅页 404、主题隐藏入口。
- **邮件订阅**（`settings.email_sub_enabled`，默认关闭）：支持
  **阿里云邮件推送 DirectMail**（`SingleSendMail`，HMAC-SHA1）与
  **腾讯云邮件推送 SES**（`SendEmail`，TC3-HMAC-SHA256）两套服务商，在后台「订阅管理」
  填写 AccessKey、发件人（及可选地域 / 每日上限）即可；支持「测试发送」验证配置。
  订阅范围按「全部文章 / 分类 / 专栏」层级展示且三组互斥（勾选「全部文章」时其它范围不再需要），
  组内可多选；一次提交只发一封确认邮件（一个链接激活全部所选范围，48 小时有效）；确认「全部文章」后
  自动清理该邮箱其它范围。文章发布时自动发送通知（含专属退订链接；同一邮箱同一文章只发一次；
  每日发送上限按站点时区自然日计数），后台可查看订阅者与发送记录。
- AccessKey Secret 只写不回显：后台表单留空表示保持原值；`GET /api/settings` 与
  `PATCH /api/settings` 响应中该字段脱敏为 `********`。
- **腾讯云 SES 模板**：账号未开通「自定义发送内容」权限时只能用审核通过的模板发信。
  在腾讯云 SES 控制台（地域须与 `email_region` 一致）分别创建并审核通过三个模板，
  再把模板 ID 填到后台「订阅管理」的「订阅确认模板 ID / 新文章通知模板 ID / 测试邮件模板 ID」
  （`settings.email_template_confirm` / `email_template_notify` / `email_template_test`）。
  模板里的链接须写站点固定域名，变量名必须与下表一致（`{{ }}` 为模板变量）：

  | 模板 | 变量 | 固定链接（按实际站点域名替换） |
  |---|---|---|
  | 订阅确认 | `site` `label` `token` | `https://blog.hancic.site/subscribe/confirm?token={{token}}` |
  | 新文章通知 | `site` `label` `title` `summary` `uuid` `unsubscribe_token` | `https://blog.hancic.site/post/{{uuid}}`、`https://blog.hancic.site/subscribe/unsubscribe?token={{unsubscribe_token}}` |
  | 测试邮件 | `site` | — |

  腾讯云 `TemplateData` 总长上限 800 字节，程序会自动截断 `summary` / `title` / `label` / `site`
  保证不超限；三项留空时按 Simple 直发（需账号具备自定义发送权限）。阿里云 DirectMail 不使用这三项。

## 🎨 主题

主题系统基于 [Tera](https://keats.github.io/tera/) 模板。每个主题是 `themes/<name>/` 目录，包含 `theme.toml` 元信息、`templates/` 与 `static/`。

- 内置主题：`default`（经典简洁）、`modern`（现代卡片风）、`medium`（第三套自研）、`journal`（手记风）、`economist`（财经杂志风）
- 后台「主题管理」支持在线导入（zip）/卸载/切换
- 开发新主题请参考 [docs/theme-guide.md](docs/theme-guide.md)

## 📚 文档

| 文档 | 说明 |
|---|---|
| [docs/theme-guide.md](docs/theme-guide.md) | 主题开发指南 |
| [docs/deploy-sh.md](docs/deploy-sh.md) | 生产部署/回滚手册 |
| [docs/ai-integration.md](docs/ai-integration.md) | REST API 与 MCP Server 集成说明 |

## 🗂 目录结构

```
├── src/                 # Rust 源码
│   ├── web/             # 前台渲染（front.rs）与路由
│   ├── admin/           # 后台管理模块
│   ├── api/             # REST API
│   ├── services/        # 业务服务（文章/说说/专栏/统计/备份/迁移…）
│   └── db.rs            # SQLite 连接与启动迁移
├── assets/              # 后台前端资源（模板 + 编辑器）
├── themes/              # 内置前台主题（镜像内嵌源）
├── data/themes/         # 运行时主题（entrypoint 同步）
├── migrations/          # SQL 迁移
├── tests/               # 集成测试
├── e2e/                 # Playwright 端到端测试
└── docs/                # 文档
```

## 🛠 开发

```bash
# 运行测试（单元 + 集成）
cargo test

# 静态检查（CI 以 -D warnings 兜底）
cargo clippy --all-targets -- -D warnings

# 端到端测试（Playwright）
cd e2e && npm ci && npx playwright test
```

开发新功能、提交规范请参阅 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 🔒 安全

发现安全漏洞请勿公开讨论，参照 [SECURITY.md](SECURITY.md) 私密报告。

## 📄 许可证

[MIT](LICENSE) © 2026 Angryshark128
