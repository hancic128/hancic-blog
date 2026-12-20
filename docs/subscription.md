# 📬 文章订阅（RSS / Atom / 邮件订阅）

> 文章订阅分两条通道：**RSS / Atom 订阅源**（拉模式，任何阅读器可直接订阅）与**邮件订阅**（推模式，读者留邮箱、
> 双重确认，文章发布时自动通知）。两条通道由后台「订阅管理」页统一开关与配置。

## 一、功能概览

| 能力 | 说明 |
|---|---|
| RSS / Atom 订阅源 | 全站 `/feed.xml`、`/atom.xml`；分类 `/category/{slug}/feed.xml|atom.xml`；专栏 `/column/{slug}/feed.xml|atom.xml` |
| 订阅总览页 | 前台 `/subscribe`（RSS 与邮件订阅任一开启即可访问），列出各范围订阅链接与邮件订阅表单 |
| 入口 | 首页右侧栏「最热专栏」上方的「订阅更新」按钮（所有主题）；`economist` 页脚另有 RSS / Atom 链接；`<head>` 输出 RSS / Atom 自动发现 |
| 邮件订阅 | 阿里云邮件推送 DirectMail / 腾讯云邮件推送 SES 两套服务商；订阅确认、新文章通知、测试邮件 |
| 后台 | 「订阅管理」（`/admin/subscriptions`）：开关、服务商配置、测试发送、订阅者与发送记录 |

两个开关都关闭时，`/subscribe` 返回 404，主题隐藏订阅入口，所有订阅源 404。

## 二、RSS / Atom

### 路由与开关

| 范围 | RSS | Atom |
|---|---|---|
| 全部文章 | `/feed.xml` | `/atom.xml` |
| 分类 | `/category/{slug}/feed.xml` | `/category/{slug}/atom.xml` |
| 专栏 | `/column/{slug}/feed.xml` | `/column/{slug}/atom.xml` |

- 总开关：`settings.rss_enabled`（后台「订阅管理」→「订阅开关」；默认 `1` 开启）。
- 关闭后：所有订阅源与 `/subscribe` 返回 404（若邮件订阅也未开启），主题不渲染订阅入口、页面不再输出自动发现链接。
- 每个订阅源取**最近 30 篇已发布普通文章**（不含独立页与草稿），条目链接与 canonical / 评论线程一致：
  `{site_url}{base_path}/post/{uuid}`。
- **不提供标签订阅源**（`/tag/{slug}/feed.xml` 已移除；标签页也不输出自动发现）。
- 分类 / 专栏页 `<head>` 额外输出该范围的 RSS / Atom 自动发现（`feed_scope`），主题的自动发现链接由 `site.feed.enabled` 控制。
- 输出内容类型：`application/rss+xml; charset=utf-8` / `application/atom+xml; charset=utf-8`，缓存头 `public, max-age=1800`。
- 订阅源里的文章 `content:encoded` 为渲染后的 HTML，`description` 取摘要（excerpt）。

### 订阅总览页 `/subscribe` 与入口

- 页面列出：全部文章、各分类、各专栏的 RSS / Atom 链接（开启 RSS 时）；邮件订阅表单（开启邮件订阅时）。
- 入口可见性：首页侧栏的「订阅更新」按钮在 `site.feed.enabled or site.email_sub.enabled` 任一开启时显示（页脚不再重复放置该按钮）；
  `site.feed` 与 `site.email_sub` 两个上下文对象由站点设置注入，主题据此渲染。
- 页面上「订阅范围」按**全部文章 / 分类 / 专栏**三组层级展示，**三组互斥**：
  - 勾选任一组后，其余组的选项会被前端脚本清空并禁用（初始回填按 全部 > 分类 > 专栏 取一组）；
  - 组内可多选；服务端同样拒绝「分类 + 专栏」同时提交（返回「分类」与「专栏」订阅只能选择其中一类）。
- 一次提交只发一封确认邮件，一个确认链接同时激活全部所选范围（48 小时有效）；确认「全部文章」后自动清理该邮箱的其它范围。

## 三、邮件订阅

### 开关与前置条件

- 总开关：`settings.email_sub_enabled`（默认关闭）。开启前需先配置好推送服务（服务商 + 凭据 + 发件人），否则提交订阅/发送会失败。
- 服务端发送需要 `SITE_URL`（确认链接 / 退订链接 / 文章链接都用它），部署时通过环境变量注入（见 `config.example.toml`）。
- 域名 / 发件地址需在服务商侧完成验证（阿里云 / 腾讯云均需域名验证与 SPF / DKIM 配置）。

### 推送服务商

在后台「订阅管理 → 邮件推送服务」选择服务商并填写凭据：

| 字段（settings 键） | 说明 |
|---|---|
| `email_provider` | `aliyun_directmail`（阿里云邮件推送 DirectMail）或 `tencent_ses`（腾讯云邮件推送 SES） |
| `email_access_key_id` | 阿里云 AccessKey ID / 腾讯云 SecretId |
| `email_access_key_secret` | 阿里云 AccessKey Secret / 腾讯云 SecretKey；**只写不回显**（后台表单留空 = 保持原值；`GET /api/settings`、`PATCH /api/settings` 响应中脱敏为 `********`） |
| `email_from` | 发件人地址（需在服务商完成验证） |
| `email_from_name` | 发件人显示名（可选） |
| `email_region` | 地域（可选；阿里云默认 `cn-hangzhou`，腾讯云默认 `ap-guangzhou`，腾讯云 SES 模板须与地域一致） |
| `email_endpoint` | 接口地址（可选；阿里云默认 `https://dm.aliyuncs.com/`，腾讯云默认 `https://ses.tencentcloudapi.com/`） |
| `email_daily_limit` | 每日发送上限（默认 `200`，按**站点时区自然日**计数、达到后跳过剩余收件人） |
| `email_template_confirm` / `email_template_notify` / `email_template_test` | 腾讯云 SES 模板 ID（见下节；留空则走 Simple 直发） |

接口协议：

- **阿里云 DirectMail**：RPC 风格 `SingleSendMail`（Version `2015-11-23`），表单 POST 到 `dm.aliyuncs.com`，签名 `HMAC-SHA1`。
- **腾讯云 SES**：`SendEmail`（Version `2020-10-02`），JSON POST 到 `ses.tencentcloudapi.com`，请求头签名 `TC3-HMAC-SHA256`。
- 关键字段（服务商 / AccessKey / 发件人）缺失时视为未配置，不发起外呼。

后台页面提供「发送测试邮件」：`POST /admin/subscriptions/test`，填写收件地址即可验证配置（腾讯云配置了测试模板时走模板发送）。

### 腾讯云 SES 模板

账号未开通「自定义发送内容」权限时只能用审核通过的模板发信。在腾讯云 SES 控制台（地域须与 `email_region` 一致）分别创建并审核通过
三个模板，再把模板 ID 填到后台「订阅管理」的「订阅确认模板 ID / 新文章通知模板 ID / 测试邮件模板 ID」。

模板里的链接须写**站点固定域名**，变量名必须与下表一致（`{{ }}` 为模板变量）：

| 模板 | 变量 | 固定链接（按实际站点域名替换） |
|---|---|---|
| 订阅确认 | `site` `label` `token` | `https://blog.hancic.site/subscribe/confirm?token={{token}}` |
| 新文章通知 | `site` `label` `title` `summary` `uuid` `unsubscribe_token` | `https://blog.hancic.site/post/{{uuid}}`、`https://blog.hancic.site/subscribe/unsubscribe?token={{unsubscribe_token}}` |
| 测试邮件 | `site` | — |

- 腾讯云 `TemplateData` 总长上限 **800 字节**，程序会自动截断 `summary` / `title` / `label` / `site` 保证不超限。
- 三项留空时按 Simple 直发（需账号具备自定义发送权限）；阿里云 DirectMail 不使用这三个模板 ID。
- 邮件正文顶部统一带品牌头像：阿里云 DirectMail 的 HTML 由程序拼入
  `{site_url}/theme/modern/static/brand/avatar.png`；腾讯云 SES 模板内写死同一固定地址
  `https://blog.hancic.site/theme/modern/static/brand/avatar.png`（模板审核要求固定域名）。

### 订阅流程

1. 读者在 `/subscribe` 填写邮箱、选择订阅范围（全部文章 / 分类 / 专栏，三组互斥、组内多选）、勾选同意后提交
   （`POST /subscribe/email`）→ 库中按范围记 `pending`（同一批共用 `confirm_group`）并发送**一封确认邮件**。
2. 点击确认链接（`GET /subscribe/confirm?token=...`，**48 小时有效**）→ 订阅状态变为 `active`；已确认再次点击同样提示订阅成功。
3. 文章发布时（`POST /api/posts` 创建为已发布，或 PATCH 从其它状态改为已发布），后台异步匹配 `active` 订阅者逐封发送通知；
   同一订阅者同一文章只发一次（发送记录去重）。邮件含文章链接与**该订阅者专属退订链接**。
4. 点击退订链接（`GET /subscribe/unsubscribe?token=...`）→ 状态变为 `unsubscribed`，不再发送。
5. 确认「全部文章」后，自动清理该邮箱其它范围的订阅记录。

页面提示文案（`?notice=`）：`check_email` 确认邮件已发送 / `already` 该邮箱已订阅此内容 / `confirmed` 订阅成功 /
`unsubscribed` 已退订 / `expired` 确认链接已过期 / `invalid` 链接无效或已失效；表单错误通过 `?error=` 回显（并回填 `email`）。

### 后台查看

- 「订阅管理」页提供**订阅者**列表（邮箱、范围、状态、确认 / 退订时间，展示上限 1000 条）与**发送记录**（成功 / 失败与错误信息，展示上限 200 条）。
- 订阅范围展示名为「全部文章」「分类：xx」「专栏：xx」。

## 四、设置项与 API

以下键存于 `settings` 表（后台「订阅管理」维护），也可通过 `GET /api/settings` 读取：

| 键 | 默认 | 说明 |
|---|---|---|
| `rss_enabled` | `1` | RSS / Atom 总开关（`1` 开启 / `0` 关闭） |
| `email_sub_enabled` | `0` | 邮件订阅总开关 |
| `email_provider` | 空 | `aliyun_directmail` / `tencent_ses` |
| `email_access_key_id` / `email_access_key_secret` | 空 | 服务商凭据（secret 脱敏返回） |
| `email_from` / `email_from_name` | 空 | 发件人地址 / 显示名 |
| `email_region` / `email_endpoint` | 空 | 地域 / 接口地址（留空取服务商默认） |
| `email_daily_limit` | `200` | 每日发送上限 |
| `email_template_confirm` / `email_template_notify` / `email_template_test` | 空 | 腾讯云 SES 模板 ID |

> 注意：`PATCH /api/settings` 的白名单只包含 `rss_enabled`（与站点设置一致的键），**不含**邮件推送相关键；
> 邮件推送配置请通过后台「订阅管理」页保存（`POST /admin/subscriptions/settings`、`POST /admin/subscriptions/test`）。

## 五、运维与排错

- **订阅源 404**：检查 `rss_enabled` 是否为 `1`；关闭后订阅源与 `/subscribe` 都返回 404。
- **确认 / 退订链接指向错误域名**：`SITE_URL` 未配置或仍是占位符；确认链接、退订链接、文章链接都由 `site_url` + `base_path` 生成。
- **邮件发送失败**：看后台发送记录的错误信息；常见原因：发件地址未验证、AccessKey 无发送权限、腾讯云模板未审核通过或地域不一致、超过每日发送上限。
- **收不到确认邮件**：检查 `email_sub_enabled` 是否为 `1`、服务商配置是否完整、测试发送是否成功；确认邮件 48 小时后失效需重新提交。
- **后台开关保存后不生效**：确认保存的是 `/admin/subscriptions/settings`（会话 + CSRF，结果通过 `?msg=` / `?err=` 回显）。
