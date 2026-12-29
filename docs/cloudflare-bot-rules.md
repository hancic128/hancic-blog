# Cloudflare 边缘拦截规则：把工具型爬虫挡在应用之外

博客的访问量被工具型爬虫撑大（Semrush / Ahrefs / MJ12 / DotBot / SERanking /
DataForSeo / ShapBot …）。它们不带来读者，只带来「你的文章被哪些站点收录」的
情报——这类情报值不值得为此付一次应用渲染 + 一条日志写入的钱，取决于流量规模。

**分层原则**：

| 层 | 拦什么 | 理由 |
|---|---|---|
| Cloudflare 边缘 | SEO 工具爬虫、扫描器 | 不产生读者；拦在应用外，省掉渲染与落库 |
| 应用内（`services::ua`） | 全部机器人的**统计口径** | 边缘没拦到的（换 UA、伪装）仍要正确计入分桶 |

两层不是二选一：边缘拦截省资源，应用内分类保证**数字是真的**。
`ChatGPT-User` / `Claude-User` / `Perplexity-User` 是真人点了 AI 助手里���
「打开原文」，**必须放行**——它们是 AI 引荐的真实读者。

---

## 一、推荐规则顺序（Cloudflare → Security → WAF → 自定义规则）

Cloudflare 自定义规则**从上到下逐条匹配，命中即停**。顺序错了会误伤：

### 规则 1（放行）：Cloudflare 已验证的搜索引擎机器人

```
cf.client.bot
```

- 动作：**Skip**（跳过剩余自定义规则）——放行 Googlebot / Bingbot / Baiduspider /
  YandexBot 等 Cloudflare 通过反向 DNS 验证过的机器人。
- 为什么放行：它们带来搜索排名，是唯一值得投入的「机器流量」。

### 规则 2（放行）：AI 助手代真人取页 + AI 检索爬虫

```
(http.user_agent contains "ChatGPT-User")
or (http.user_agent contains "Claude-User")
or (http.user_agent contains "Perplexity-User")
or (http.user_agent contains "MistralAI-User")
or (http.user_agent contains "GPTBot")
or (http.user_agent contains "OAI-SearchBot")
or (http.user_agent contains "ClaudeBot")
or (http.user_agent contains "Claude-SearchBot")
or (http.user_agent contains "PerplexityBot")
or (http.user_agent contains "Bytespider")
or (http.user_agent contains "CCBot")
or (http.user_agent contains "Amazonbot")
or (http.user_agent contains "meta-externalagent")
or (http.user_agent contains "PetalBot")
or (http.user_agent contains "Google-Extended")
```

- 动作：**Skip**。
- 理由：AI 检索代理是「机器→人」通道里唯一值得投入的一环。放行它们，
  应用内再按 `ai_user` / `ai_crawler` 两个桶分别统计——引荐来的真人和机器抓取
  分开看，才知道内容有没有真的被 AI 引用。

### 规则 3（拦截）：SEO / 营销工具爬虫

```
(http.user_agent contains "Semrush")
or (http.user_agent contains "SemrushBot")
or (http.user_agent contains "Ahrefs")
or (http.user_agent contains "AhrefsSiteAudit")
or (http.user_agent contains "MJ12")
or (http.user_agent contains "majestic12")
or (http.user_agent contains "DotBot")
or (http.user_agent contains "SERanking")
or (http.user_agent contains "SERPbot")
or (http.user_agent contains "DataForSeo")
or (http.user_agent contains "ShapBot")
or (http.user_agent contains "Sistrix")
or (http.user_agent contains "SEOkicks")
or (http.user_agent contains "Keys-So-Bot")
or (http.user_agent contains "Screaming Frog")
or (http.user_agent contains "SerpstatBot")
or (http.user_agent contains "Sitebulb")
or (http.user_agent contains "Cognitiveseo")
or (http.user_agent contains "ZoominfoBot")
or (http.user_agent contains "SeekportBot")
or (http.user_agent contains "LinkpadBot")
or (http.user_agent contains "NetcraftSurveyAgent")
```

- 动作：**Block**（或 Managed Challenge——见下方「Block 还是 Challenge」）。

### 规则 4（拦截）：扫描器 / 云主机探测

```
(http.user_agent contains "masscan")
or (http.user_agent contains "nmap")
or (http.user_agent contains "zgrab")
or (http.user_agent contains "zmap")
or (http.user_agent contains "sqlmap")
or (http.user_agent contains "nuclei")
or (http.user_agent contains "nikto")
or (http.user_agent contains "wpscan")
or (http.user_agent contains "acunetix")
or (http.user_agent contains "nessus")
or (http.user_agent contains "openvas")
or (http.user_agent contains "dirbuster")
or (http.user_agent contains "gobuster")
or (http.user_agent contains "netsparker")
or (http.user_agent contains "censys")
or (http.user_agent contains "shodan")
or (http.user_agent contains "leakix")
or (http.user_agent contains "uptimerobot")
or (http.user_agent contains "site24x7")
```

- 动作：**Block**。

> 云厂商的扫描器常常不带可识别的 UA（规则 3/4 都拦不住）。这类流量靠
> **IP 信誉**识别：把「访问后台路径」和「无 referer 的 POST」交给 Cloudflare
> 的 Bot Fight Mode / 速率限制，必要时再补一条针对已知云网段的规则。

---

## 二、Block 还是 Managed Challenge？

| 选项 | 效果 | 适用 |
|---|---|---|
| **Block** | 直接返回 403，机器人拿不到内容 | 明确无价值的爬虫（SEO 工具、扫描器） |
| **Managed Challenge** | 真人过 JS 挑战，机器人多半过不去 | UA 可能有误伤风险的场景 |

对个人博客的建议：**规则 3/4 用 Block**（这些 UA 不会误伤真人），规则 1/2 用 Skip。
若担心某个 UA 匹配过宽（例如 `SERP` 会命中 `SERPbot` 之外的字符串），
先在规则 3 里把精确的 UA 放前面，再用 Challenge 兜底。

> ⚠️ **不要用 UA 黑名单做「唯一防线」**：UA 可以随便改。边缘拦截的目的是省资源，
> 数字的准确性靠应用内的分桶（`human` / `ai_user` / `search` / `ai_crawler` /
> `seo_tool` / `scanner` / `fake` / `bot_other`）。

---

## 三、可直接调用的 Ruleset JSON

用 Cloudflare API 批量下发（`PUT /zones/{zone_id}/rulesets/phases/http_request_firewall_custom/ruleset`）：

```bash
curl -X PUT \
  "https://api.cloudflare.com/client/v4/zones/$ZONE_ID/rulesets/phases/http_request_firewall_custom/ruleset" \
  -H "Authorization: Bearer $CF_API_TOKEN" \
  -H "Content-Type: application/json" \
  --data @docs/cloudflare-ruleset.json
```

`docs/cloudflare-ruleset.json` 里的规则顺序就是上面的 1 → 4（先放行、后拦截）。

---

## 四、验证效果

部署后回应用后台确认：

1. **访问分析页 → 「访问构成」**：SEO 工具桶（`seo_tool`）应显著下降，
   `human` / `ai_user` 两桶不应受影响。
2. **访问分析页 → 「爬虫访问」卡片**：占比应下降。
3. **搜索排名**：Googlebot / Baiduspider 仍正常抓取（规则 1/2 放行），
   `robots.txt` 已显式放行 AI 检索代理，方向不用改。

如果某条规则误伤了真人（表现为 `human` 桶异常下跌），
把它从 Block 降级为 Managed Challenge，或收窄匹配串。
