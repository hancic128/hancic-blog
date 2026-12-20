# 寒蝉 Hancic 视觉语言（Brand Identity）

> 品牌身份手册：标志、配色、字体、图标与全套物料。
> [MASTER.md](MASTER.md) 管界面组件的设计令牌；本文管**品牌识别**。
> 两者冲突时：界面组件遵循 MASTER，品牌标识（标志/图标/分享卡/印刷物）遵循本文。

- **名称**：寒蝉 Hancic
- **标志**：蝉形 H
- **定义源**：`scripts/brand/mark.js`（改图形只改这里，再跑生成器）
- **生成器**：`scripts/brand/build-assets.js`（图标）+ `scripts/brand/build-materials.js`（物料）
- **资产目录**：`themes/modern/static/brand/`

---

## 1. 标志：蝉形 H

标志由四个几何构件组成，全部是纯色几何形，不含描边、渐变与细节纹理：

| 构件 | 形状 | 含义 |
| --- | --- | --- |
| 两翼 | 竖椭圆（rx=64 / ry=170），即 **H 的两竖** | 蝉的双翅 |
| 蝉眼 | 顶部两圆（r=65，直径 130） | 蝉的眼睛 |
| 中缝 | x 238–274 贯穿的负空间 | H 的间隙；圆与缝重叠处镂空 |
| 圆洞 | 正中圆洞（r=66，纯透明、无边框） | 蝉身中段的留白／呼吸感 |

**设计说明**

- **为什么是蝉形 H**：站点名「寒蝉」。蝉的意象被压进四个几何形里——两竖是翼（H 的两竖），两圆是眼，中缝是翅缝，圆洞是蝉身的中空。缩到 16px 仍能读成 H，放大后又能看出蝉。
- **圆洞的尺寸**：r=66 ≈ 翼外侧竖线高度（200）× 2/3 ÷ 2。圆洞大于横档，会溢出到翼内——这是设计意图，不是缺陷。
- **圆与中缝的关系**：圆心在翼顶，圆与中缝带（x 238–274）重叠的部分镂空，圆被中缝切出月牙。
- **无接缝**：两翼 + 两月牙是同一层实心填充，圆洞用单层 mask 挖空。**不要**改成多层 mask/clip 叠加——每层各做一次抗锯齿，相交处会留下半透明细线（看起来像边框）。

### 用法

- **页头**：站点未设置 `site_logo` 时，主题用内联 SVG 回退到本标志（30×30，`currentColor` 跟随明暗，圆洞透出背景）。
- **favicon / app icon**：圆角方块底板（暖白 `#F7F7F5`）+ 墨灰标志；`apple-touch-icon` 为满幅不透明（系统切圆角）；`maskable` 缩进安全圆。
- **不要**：拉伸变形、改比例、给标志加描边或阴影、把圆洞填成颜色、改变圆洞与中缝的关系。

---

## 2. 颜色

**单色纯色**：蝉眼与双翼**永远同色**，不做双色、不做渐变。

| 角色 | 值 | 用途 |
| --- | --- | --- |
| 墨灰 `INK` | `#3A3A3F` | 亮色模式标志主体、文字、图标底板 |
| 墨灰提亮 `INK_DARK` | `#9BA3AE` | 深色模式标志主体 |
| 暖白 `PAPER` | `#F7F7F5` | 浅色背景、图标底板 |
| 深底 `PAPER_DARK` | `#101114` | 深色模式背景 |
| 中性线 | `#E7E5E0` | 分隔线、描边 |
| 次级文字 | `#6B6A66` | 说明文字 |

**对比度**

- 墨灰对暖白：**10.54:1**（远超 4.5:1 的 AA 下限）
- 墨灰提亮对深底：**7.41:1**

**规则**

- 标志本体只用一种颜色（墨灰／墨灰提亮／暖白，取所在底色反对色）。
- 不要用旧设计系统里的粉色 `#EC4899` 做品牌色——那是 `default` 主题的强调色，与现役 `modern` 主题（暖墨 + 靛蓝）不匹配。
- 网站强调色（`--accent`）是界面层的可换部件，**不是**品牌色；标志不跟随它。

---

## 3. 字体

**定稿组合：思源宋体（Noto Serif SC）+ Playfair Display**（自托管子集，见 `brand/fonts.css`）。

| 用途 | 字体 | 说明 |
| --- | --- | --- |
| 中文 | Noto Serif SC（思源宋体） | 400 / 600 / 700 三个字重，GB2312 子集 |
| 英文 | Playfair Display | 高对比衬线，`HANCIC` 大写、宽字距 |
| 正文 / 标题 | `'Hancic Display', 'Hancic Serif SC', Georgia, "Songti SC", "SimSun", serif` | 英文优先 Playfair，汉字回退思源宋体（Playfair 无中文） |
| 代码 | `ui-monospace, SFMono-Regular, Menlo, Consolas, monospace` | 等宽 |

字体栈顺序要点：**英文在前、中文在后**。Playfair 不含汉字，浏览器会把它不覆盖的字符回退给思源宋体——这样拉丁字形用 Playfair、汉字用思源宋体，各取所长。

字标 `寒蝉` 用衬线粗体、字距略宽；英文 `HANCIC` 大写、字距 9–14。标志本身是几何路径，**不依赖任何字形**。

---

## 4. 资产清单

全部位于 `themes/modern/static/brand/`（由 `scripts/brand/` 生成）。

### 图标

| 文件 | 尺寸 | 用途 |
| --- | --- | --- |
| `mark.svg` | 矢量 | 标准标志（墨灰、透明底） |
| `mark-dark.svg` | 矢量 | 深色模式（墨灰提亮） |
| `mark-mono.svg` | 矢量 | `currentColor` 单色版，任意底色 |
| `mark-inline.html` | 片段 | 页头内联 SVG（由生成器写入模板） |
| `favicon.svg` | 矢量 | 现代浏览器矢量 favicon |
| `favicon.ico` | 16/32/48 | 传统 ICO（PNG 内嵌三帧） |
| `favicon-16/32/48/96.png` | 16–96 | PNG favicon 各级 |
| `apple-touch-icon.png` | 180 | iOS 主屏（满幅不透明） |
| `icon-192.png` / `icon-512.png` | 192/512 | PWA any |
| `icon-maskable-512.png` | 512 | PWA maskable（安全圆内） |
| `avatar.png` | 512 | 头像／作者卡片 |
| `site.webmanifest` | — | PWA 清单（相对路径） |

### 锁定组合

| 文件 | 尺寸 | 用途 |
| --- | --- | --- |
| `lockup-horizontal-zh.png` | 1200×300 | 横版（中文「寒蝉 Hancic」） |
| `lockup-horizontal-en.png` | 1200×300 | 横版（英文「HANCIC」） |
| `lockup-horizontal-dark.png` | 1200×300 | 横版深色 |
| `lockup-vertical.png` | 800×900 | 竖版 |
| `lockup-vertical-dark.png` | 800×900 | 竖版深色 |

### 分享与社媒

| 文件 | 尺寸 | 用途 |
| --- | --- | --- |
| `og-default.png` | 1200×630 | 分享卡片（亮） |
| `og-default-dark.png` | 1200×630 | 分享卡片（暗） |
| `social-cover.png` | 1500×500 | 社媒封面（亮） |
| `social-cover-dark.png` | 1500×500 | 社媒封面（暗） |
| `social-avatar.png` | 1024×1024 | 社媒头像 |

### 办公 / 印刷

| 文件 | 尺寸 | 用途 |
| --- | --- | --- |
| `business-card-front.png` / `-back.png` | 1063×638（90×54mm @300dpi） | 名片正反面 |
| `letterhead-a4.png` | 1240×1754（A4 @150dpi） | 信纸 |
| `poster.png` | 1080×1440 | 海报 / 封面 |

### 归档

| 文件 | 说明 |
| --- | --- |
| `legacy/illustration-cicada.png` | 旧水墨蝉插画（500×500），保留为独立素材，**不作 logo** |

---

## 5. 分享卡片（OG）

- 尺寸 1200×630，亮/暗两版。
- 版式：左缘 10px 墨灰竖条 → 顶部「标志 + HANCIC」→ 中部大字「寒蝉」+ 墨灰短线 + 两句格言 → 底部域名与「记录 · 思考 · 行走」胶囊。
- 通过后台「站点设置 → 社交分享图」配置（`og_image`）；**未配置时回退到 `site_logo`**。

---

## 6. 维护

```bash
# 改标志：只改 scripts/brand/mark.js，然后
node scripts/brand/build-assets.js      # 图标（favicon/ICO/apple-touch/manifest/avatar）
node scripts/brand/build-materials.js   # 物料（锁定组合/OG/社媒/名片/信纸/海报）

# 生成器会把页头内联 SVG 写进
# themes/modern/templates/partials/header.html 的两个标记注释之间
# （{# brand:mark:start #} … {# brand:mark:end #}）——不要手改这两行之间。
```

**技术要点**

- 生成依赖 `scripts/raster` 的 `@resvg`（resvg 渲染）与 `sharp`（缩放/校验）。
- **不要**把 SVG 里带 `width/height` 的根节点删掉再用 resvg 渲染——resvg 会按 viewBox 1:1 处理，结果错位。
- 圆洞用单层 mask 挖空；两翼与月牙在同一 `<g>` 里一次填充 → 无抗锯齿接缝。

**新主题接入**：把 `themes/modern/static/brand/` 整目录复制过去，并在该主题 `partials/header.html` 引用 `brand/` 下的资源。
