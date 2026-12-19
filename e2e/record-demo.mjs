/**
 * README 演示素材录制：用 Playwright 录一段主流程视频，随后由 ffmpeg 转成 GIF。
 *
 * 跑的是本地演示实例（默认 8097 端口），内容为中性示例文案，不含线上真实博客的
 * 任何数据——这样 README 里的演示动图既不泄露个人内容，也不会随线上文章变动而过期。
 *
 * 准备演示实例：
 *   1. 写一份 config.toml（port = 8097，data_dir = /tmp/hancic-demo）
 *   2. ./target/release/hancic /tmp/hancic-demo/config.toml
 *   3. 浏览器访问 /admin/setup 设管理员密码（≥8 位）
 *   4. 用 REST API 造示例数据：4 篇文章、2 条说说、2 个分类、2 个标签、1 个专栏
 *      （Authorization: Bearer <token>，token 在后台「系统设置」生成）
 *   5. 换主题：POST /api/themes/economist/activate
 *      （PATCH /api/settings 改 active_theme 不生效——切换走专门的 activate 接口）
 *
 * 录制（需先在 e2e/ 下 npm install）：
 *   node e2e/record-demo.mjs http://127.0.0.1:8097 docs/demo
 *
 * 转 GIF（成片 ~820px 宽、1.4MB 以内）：
 *   ffmpeg -i raw.webm -filter_complex \
 *   "[0:v]setpts=0.75*PTS,fps=10,scale=820:-1:flags=lanczos,split[a][b];\
 *   [a]palettegen=max_colors=96:stats_mode=diff[p];[b][p]paletteuse=dither=bayer" demo.gif
 */
import { chromium } from "@playwright/test";
import path from "node:path";
import fs from "node:fs";

const BASE = process.argv[2] || "http://127.0.0.1:8097";
const OUT = process.argv[3] || "docs/demo";
const ADMIN_PASSWORD = process.env.DEMO_ADMIN_PASSWORD || "demo-password-123";

fs.mkdirSync(OUT, { recursive: true });

const browser = await chromium.launch();
const context = await browser.newContext({
  viewport: { width: 1280, height: 800 },
  recordVideo: { dir: OUT, size: { width: 1280, height: 800 } },
  reducedMotion: "reduce",
});
const page = await context.newPage();

/** 停顿：让观看者看清画面 */
const beat = (ms) => page.waitForTimeout(ms);

// 1. 前台首页
await page.goto(BASE, { waitUntil: "networkidle" });
await beat(2000);
await page.mouse.wheel(0, 420);
await beat(1500);
await page.mouse.wheel(0, -420);
await beat(800);

// 2. 文章详情
await page.locator('a[href^="/post/"]').first().click();
await page.waitForLoadState("networkidle");
await beat(2200);
await page.mouse.wheel(0, 450);
await beat(1200);

// 3. 后台登录 → 仪表盘
await page.goto(`${BASE}/admin/login`, { waitUntil: "networkidle" });
await beat(1200);
await page.locator('input[name="password"]').fill(ADMIN_PASSWORD);
await page.locator('button[type="submit"]').click();
await page.waitForURL("**/admin");
await page.waitForLoadState("networkidle");
await beat(2400);

// 4. 后台文章列表 → 打开编辑器（所见即所得写作）
await page.goto(`${BASE}/admin/posts`, { waitUntil: "networkidle" });
await beat(1600);
await page.locator('a[href^="/admin/posts/"][href$="/edit"]').first().click();
await page.waitForSelector(".ProseMirror", { timeout: 20000 });
await page.waitForLoadState("networkidle");
await beat(2800);

await context.close();
await browser.close();

const raw = fs.readdirSync(OUT).find((f) => f.endsWith(".webm"));
console.log(`raw video: ${path.join(OUT, raw)}`);
