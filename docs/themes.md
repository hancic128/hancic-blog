# 🎨 内置主题

hancic 内置五套前台主题，源码在 `themes/<name>/`，随镜像分发，首次启动自动同步到数据目录 `data/themes/`。
后台「主题管理」可在线切换、导入（zip）与卸载主题；切换到主题会立即生效（无需重启服务）。

| 主题 | 定位 | 特点 |
|---|---|---|
| `default` | 经典简洁（默认） | Typora 式极简阅读，白底、清晰排版，适合通用技术博客 |
| `modern` | 现代优雅 | 衬线标题 + 卡片式排版 + 柔和配色，带品牌标识与自托管品牌字体 |
| `medium` | Medium 风格 | 白底居中窄栏 + 大字号正文 + 少边框多留白，专注长文阅读 |
| `journal` | 侧栏日志 | 左侧常驻侧栏（头像 / 站点信息 / 导航 / 搜索 / 社交）+ 宽行距正文与右侧目录；排版参考 Chirpy 的灰蓝调 |
| `economist` | 财经杂志风 | 《经济学人》式报纸密排网格、衬线正文 + 无衬线大标题、单一红色点缀 |

## 主题截图 {#screenshots}

> 截图录自本地演示实例（中性示例内容），**首页全页、亮色模式、1280 宽视口**；实际界面以在线预览
> <https://hancic.site/> 或自行部署后为准。

| 主题 | 首页截图 |
|---|---|
| **default** — 经典简洁（默认） | ![default 主题首页](themes/theme-default.png) |
| **modern** — 现代优雅，品牌字体与品牌标识 | ![modern 主题首页](themes/theme-modern.png) |
| **medium** — Medium 风格极简阅读 | ![medium 主题首页](themes/theme-medium.png) |
| **journal** — 侧栏日志，左侧常驻侧栏 | ![journal 主题首页](themes/theme-journal.png) |
| **economist** — 《经济学人》式报纸版面 | ![economist 主题首页](themes/theme-economist.png) |

### 五套主题截图速览 {#contact-sheet}

![五套内置主题首页截图速览（default / modern / medium / journal / economist）](themes/themes-contact-sheet.png)

## 截图说明

- 截图来源：本地演示实例（`http://127.0.0.1:8097`，示例站点名为「寒蝉 Hancic」，示例文章 / 说说 / 分类 / 专栏数据）。
- 制作方式：用 Playwright 以 1280 宽视口打开首页、`fullPage` 截全页图，再缩放到 760 宽并去除底部空白；速览图为五张图的拼接。
- 主题 CSS 均使用本地资源，不依赖外网；`modern` 主题使用自托管品牌字体（思源宋体子集 + Playfair Display），
  截图时字体文件放在 `themes/modern/static/brand/fonts/`（该目录由品牌物料同步生成，字体由 `scripts/brand/build-fonts.py` 产出）。
- 重新生成截图：在演示实例上切换 `active_theme` 依次截图即可（`POST /api/themes/{name}/activate` 后刷新首页），
  建议完成后仍将 `active_theme` 切回 `default` 与 `docs/themes/` 保持一致。

## 切换主题

- **后台**：主题管理（`/admin/themes`）→ 点击切换（`POST /admin/themes/{name}/activate`），下一次请求即按新主题渲染。
- **API**：`POST /api/themes/{name}/activate`。
- **配置**：`config.toml` 的 `active_theme` 仅作数据库未设置时的兜底默认值。
- **预览**：任意前台页面加 `?theme_preview=<name>` 可只读预览主题，不写库、不改当前主题。
- **开发新主题**：见 [theme-guide.md](theme-guide.md)。
