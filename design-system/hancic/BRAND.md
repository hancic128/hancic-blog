# 寒蝉 Hancic 视觉语言（Brand Identity）

> 这是「寒蝉 Hancic」的视觉身份手册：标志怎么用、颜色怎么取、图标怎么出。
> 与 [MASTER.md](MASTER.md) 的区别：MASTER 管界面组件的设计令牌，本文管**品牌识别**。
> 两者冲突时，界面组件遵循 MASTER；品牌标识（标志/图标/分享卡）遵循本文。

- **站点**：寒蝉 Hancic · https://blog.hancic.site
- **标志**：折翼 H（Hancic）
- **定义源**：`scripts/brand/mark.js`（改图形只改这里，然后重跑 `node scripts/brand/build.mjs`）

---

## 1. 标志：折翼 H

标志由三笔构成，全部是几何图形，不含描边、渐变与细节纹理：

| 构件 | 形状 | 含义 |
| --- | --- | --- |
| 左竖 | 出锋竖笔，下端收笔 | 蝉的左翅立身 |
| 右竖 | 出锋竖笔，下端收笔 | 蝉的右翅立身 |
| 横 | 浅 V 折带 | 两翅合拢处；同时读作字母 **H** 的横 |
| 折点 | 菱形 | 双翅相合之点（翅缝） |

**为什么是折翼 H**：
- 站点叫「寒蝉」，旧识别是一张精细的水墨蝉插画，在 16px 下完全不可读。折翼 H 把蝉的意象压到 4 个几何形里，任意尺寸都成立。
- 横笔做成 V 形折，打破了普通无衬线字体的呆板，也是「翅膀」的唯一直陈。
- 首字母 H 兼顾中英文，两种语境下都自洽。

**为什么折点是强调色**：一颗靛蓝菱形是整个标志唯一的彩色落点，尺寸小、位置准，既提供了记忆点，又不会在小尺寸下糊掉。它是可跟随主题的「可换部件」——主题里用 `var(--accent)`，静态资产锁默认靛蓝。

### 用法

- **页头**：当站点未配置 `site_logo` 时，主题用内联 SVG 回退到本标志，尺寸 30×30，颜色 `currentColor` + `var(--accent)`。
- **favicon / app icon**：圆角方底板（暖墨 `#1C1B1A`）+ 暖白 `#F7F7F5` 标志 + 靛蓝折点。
- **不要**：拉伸变形、改比例、改变折点位置、给标志加描边或阴影、把标志放进非官方色块。

---

## 2. 颜色

| 角色 | 值 | 用途 |
| --- | --- | --- |
| 暖墨 `INK` | `#1C1B1A` | 标志主体、图标底板、OG 标题 |
| 暖白 `PAPER` | `#F7F7F5` | 背景、图标上的标志色 |
| 靛蓝 `BRAND` | `#4F46E5` | 折点、图标主题色（默认 `--accent`） |
| 深色底 | `#101114` | 深色模式页面底 |
| 深色强调 | `#818CF8` | 深色下的 `--accent` |

**规则**：
- 标志本身只允许暖墨/暖白一种主色 + 靛蓝折点。折点随主题色切换（蓝/绿/紫/橙）是允许的——它是「可换部件」。
- 不要用旧设计系统里的粉色 `#EC4899` 做品牌色：那是 `default` 主题的强调色，与现役的 `modern` 主题（暖墨 + 靛蓝）不匹配。
- 对比度：暖墨对暖白 ≈ 15.9:1；靛蓝对暖白 ≈ 6.3:1（达标）。

---

## 3. 资产清单

全部位于 `themes/modern/static/brand/`，由 `node scripts/brand/build.mjs` 生成：

| 文件 | 尺寸 | 用途 |
| --- | --- | --- |
| `mark.svg` | 矢量 | 主标志（暖墨 + 靛蓝），文档/封面用 |
| `mark-mono.svg` | 矢量 | 单色版（currentColor），任意底色 |
| `mark-inline.html` | 片段 | 页头回退用的内联 SVG（模板里粘这段） |
| `favicon.svg` | 矢量 | 现代浏览器矢量 favicon |
| `favicon.ico` | 16/32/48 | 传统 ICO（PNG 内嵌三帧） |
| `favicon-16/32/48/96.png` | 16–96 | PNG favicon 各级 |
| `apple-touch-icon.png` | 180 | iOS 主屏（满幅不透明，系统切圆角） |
| `icon-192.png` / `icon-512.png` | 192/512 | PWA any |
| `icon-maskable-512.png` | 512 | PWA maskable（图形缩进安全圆） |
| `avatar.png` | 512 | 社交头像 |
| `site.webmanifest` | — | PWA 清单（相对路径） |
| `og-default.png` / `og-default-dark.png` | 1200×630 | 分享卡片（亮/暗） |
| `lockup-horizontal.png` | 1200×260 | 横版锁定组合 |
| `legacy/illustration-cicada.png` | 500×500 | 旧水墨蝉插画（归档，不作 logo） |

---

## 4. 分享卡片（OG）

- 尺寸 1200×630，亮色 `og-default.png`，深色 `og-default-dark.png`。
- 版式：左缘 12px 靛蓝竖条 → 顶部「标志 + HANCIC」→ 中部大字「寒蝉」+ 靛蓝短线 + 两句格言 → 底部域名与标签。
- 字体：Noto Serif SC（作为 Georgia/Songti 的视觉等价）。
- 通过后台「站点设置 → 社交分享图」配置；未配置时回退到 `site_logo`。

---

## 5. 排版

| 用途 | 字体栈 | 说明 |
| --- | --- | --- |
| 标题/正文 | `Georgia, "Songti SC", "SimSun", serif` | 主题既有衬线栈，与标志的衬线气质一致 |
| 代码 | `ui-monospace, SFMono-Regular, Menlo, Consolas, monospace` | 等宽 |

标志本身是几何路径，**不依赖任何字体的字形**——这保证了跨平台渲染一致。

---

## 6. 维护

```bash
# 改标志：只改 scripts/brand/mark.js，然后
node scripts/brand/build.mjs
```

脚本会重新导出全部光栅资产，并自动把内联 SVG 写进
`themes/modern/templates/partials/header.html` 的两个标记注释之间
（`{# brand:mark:start #}` … `{# brand:mark:end #}`）——不要手改那两行之间的内容。
OG 卡片（`og-default*.png`）与锁定组合（`lockup-horizontal.png`）是带排版的浏览器渲染产物，
不在本脚本内，需另行重新生成（见 artifacts 仓库的 `brand/build-cards.js`）。

新增主题若要支持品牌 favicon：把 `themes/modern/static/brand/` 整目录复制过去，
并让该主题 `partials/header.html` 引用 `brand/` 下的资源。
