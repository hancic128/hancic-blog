//! User-Agent 解析：流量分桶 + 设备 / 浏览器 / 操作系统。
//!
//! ## 为什么不能只有一个 `is_bot`
//!
//! 博客的访问量被机器人撑大：SEO 工具、AI 训练爬虫、漏洞扫描器、伪装成
//! iPhone Safari 的爬虫车队……它们全都贡献 PV，却没有一个是读者。
//! 只用「是/不是爬虫」一个布尔位，后台回答不了「这 2.4 万次访问里到底
//! 有多少是真人」，所以这里把访问分成互斥的**桶**：
//!
//! | 桶 | 含义 | 计入真实阅读 |
//! |---|---|---|
//! | `human` | 真人浏览器 | ✅ |
//! | `ai_user` | AI 助手代真人取页（ChatGPT-User 等） | ✅ |
//! | `unknown` | 无 User-Agent（脚本 / 扫描器，或被抹掉 UA 的隐私代理） | ❌ |
//! | `search` | 搜索引擎爬虫 | ❌ |
//! | `ai_crawler` | AI 训练 / 检索爬虫 | ❌ |
//! | `seo_tool` | SEO / 营销工具爬虫 | ❌ |
//! | `scanner` | 扫描器 / 云主机探测 | ❌ |
//! | `fake` | 伪装成浏览器的机器人 | ❌ |
//! | `bot_other` | 其他泛爬虫（curl / python 等） | ❌ |
//!
//! `ai_user` 必须与 `ai_crawler` 分开：`ChatGPT-User` / `Claude-User` 是
//! **真人**点了「在 ChatGPT 里打开」，是 AI 引荐来的真实读者；而 `GPTBot` /
//! `ClaudeBot` / `OAI-SearchBot` 是机器自己抓的。两者 UA 前缀相近但性质相反，
//! 分错了就把唯一有价值的「AI 引荐真人」也当噪声剔掉。
//!
//! ## 判定顺序
//!
//! 1. **AI 代真人**（`*-User`）：必须最先判，它同时含 `bot` 类关键字时会被
//!    泛爬虫规则误伤；
//! 2. **搜索引擎 / AI 爬虫 / SEO 工具 / 扫描器**：UA 里有明确厂商标识，
//!    最可靠；
//! 3. **泛爬虫关键字**（`bot` / `crawler` / `curl` …）；
//! 4. **伪装浏览器的结构特征**（见 [`detect_fake_browser`]）：UA 声称自己是
//!    浏览器，却缺少该浏览器必带的特征；
//! 5. 兜底：**真人**。
//!
//! 浏览器/操作系统的判定依然遵循「先认爬虫、再认平台、最后认浏览器」：
//! 爬虫 UA 常同时含 `Mozilla` 与 `Safari`，若先判浏览器会把它误归成
//! Chrome/Safari；微信内置浏览器同时含 `Android/iOS` 与 `Safari`，归到
//! 微信而非「移动端 Safari」更能说明来源；平板要**先于**手机判定。

/// 流量分桶：一条访问是「真人」「AI 代真人取页」还是「哪一类机器人」。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bucket {
    /// 真人浏览器。
    Human,
    /// AI 助手代真人取页（ChatGPT-User / Claude-User / Perplexity-User）。
    AiUser,
    /// 无 User-Agent：脚本、扫描器，或抹掉 UA 的隐私代理。
    Unknown,
    /// 搜索引擎爬虫。
    Search,
    /// AI 训练 / 检索爬虫。
    AiCrawler,
    /// SEO / 营销工具爬虫。
    SeoTool,
    /// 扫描器 / 云主机探测。
    Scanner,
    /// 伪装成浏览器的机器人。
    Fake,
    /// 其他泛爬虫（curl / wget / python-requests 等）。
    BotOther,
    /// 自家机器的互访（后台配置的忽略 IP）：既不是读者，也不是爬虫。
    SelfTraffic,
}

impl Bucket {
    /// 存库用的稳定字符串（写进 `page_views.bucket`）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::AiUser => "ai_user",
            Self::Unknown => "unknown",
            Self::Search => "search",
            Self::AiCrawler => "ai_crawler",
            Self::SeoTool => "seo_tool",
            Self::Scanner => "scanner",
            Self::Fake => "fake",
            Self::BotOther => "bot_other",
            Self::SelfTraffic => "self",
        }
    }

    /// 后台展示用中文名。
    pub fn label(self) -> &'static str {
        match self {
            Self::Human => "真人",
            Self::AiUser => "AI 代真人",
            Self::Unknown => "未知 UA",
            Self::Search => "搜索引擎爬虫",
            Self::AiCrawler => "AI 爬虫",
            Self::SeoTool => "SEO 工具",
            Self::Scanner => "扫描器",
            Self::Fake => "伪装机器人",
            Self::BotOther => "其他爬虫",
            Self::SelfTraffic => "自家互访",
        }
    }

    /// 是否计入「真实阅读」（真人 + AI 代真人）。
    pub fn is_human(self) -> bool {
        matches!(self, Self::Human | Self::AiUser)
    }

    /// 是否为机器人。
    ///
    /// 只有明确的机器人桶才算：`unknown`（认不出 UA）与 `self`（自家机器
    /// 互访）都不是机器人——前者只是无法判定，后者是自己人。
    pub fn is_bot(self) -> bool {
        matches!(
            self,
            Self::Search
                | Self::AiCrawler
                | Self::SeoTool
                | Self::Scanner
                | Self::Fake
                | Self::BotOther
        )
    }
}

/// 全部桶（后台分桶表的展示顺序：真人在前，机器人在后）。
pub const ALL_BUCKETS: &[Bucket] = &[
    Bucket::Human,
    Bucket::AiUser,
    Bucket::Unknown,
    Bucket::Search,
    Bucket::AiCrawler,
    Bucket::SeoTool,
    Bucket::Scanner,
    Bucket::Fake,
    Bucket::BotOther,
    Bucket::SelfTraffic,
];

/// 设备类型分组。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceType {
    Desktop,
    Mobile,
    Tablet,
    Bot,
    Other,
}

impl DeviceType {
    /// 存库用的稳定字符串（按值排序有意义：桌面 → 移动 → 平板 → 爬虫 → 其他）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Mobile => "mobile",
            Self::Tablet => "tablet",
            Self::Bot => "bot",
            Self::Other => "other",
        }
    }
}

/// UA 解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserAgentInfo {
    pub device_type: DeviceType,
    pub browser: String,
    pub os: String,
    /// 流量分桶（见 [`Bucket`]）。
    pub bucket: Bucket,
}

impl UserAgentInfo {
    /// 空 UA（无 User-Agent 头）：归为「其他」设备 + `unknown` 桶，不伪装成桌面。
    fn empty() -> Self {
        Self {
            device_type: DeviceType::Other,
            browser: "其他".into(),
            os: "其他".into(),
            bucket: Bucket::Unknown,
        }
    }
}

/// AI 助手代真人取页的 UA 特征串（小写匹配）。
///
/// 这些是**真人**触发的取页（用户在 ChatGPT / Claude / Perplexity 里点了
/// 「打开原文」），属于真实阅读，单独归到 `ai_user` 桶。
pub(crate) const AI_USER_SIGNATURES: &[&str] = &[
    "chatgpt-user",
    "claude-user",
    "perplexity-user",
    "mistralai-user",
];

/// AI 训练 / 检索爬虫的 UA 特征串（小写匹配）。
///
/// 这些是机器自己抓内容（用于训练 / 被 AI 搜索引用），是**被引用的前置信号**，
/// 但本身不产生阅读。
pub(crate) const AI_CRAWLER_SIGNATURES: &[&str] = &[
    "gptbot",
    "oai-searchbot",
    "chatgpt",
    "claudebot",
    "claude-searchbot",
    "anthropic-ai",
    "perplexitybot",
    "bytespider",
    "meta-externalagent",
    "amazonbot",
    "ccbot",
    "cohere-ai",
    "mistralai",
    "youbot",
    "duckassistbot",
    "diffbot",
    "ai2bot",
    "google-extended",
    "googleextended",
];

/// 兼容旧引用：AI 爬虫特征串（不含 `*-User` 代真人取页）。
#[allow(dead_code)]
pub(crate) const AI_BOT_SIGNATURES: &[&str] = AI_CRAWLER_SIGNATURES;

/// 搜索引擎爬虫的 UA 特征串（小写匹配）。
const SEARCH_SIGNATURES: &[&str] = &[
    "googlebot",
    "google-inspectiontool",
    "googleother",
    "storebot-google",
    "adsbot-google",
    "bingbot",
    "bingpreview",
    "adidxbot",
    "baiduspider",
    "baiduspider-image",
    "petalbot",
    "yandexbot",
    "yandeximages",
    "sogou spider",
    "sogou web spider",
    "360spider",
    "so.com spider",
    "duckduckbot",
    "duckduckgo-favicons-bot",
    "applebot",
    "ia_archiver",
    "archive.org_bot",
    "mojeekbot",
    "qwantify",
    "seznambot",
    "exabot",
    "mediapartners",
    "adsbot",
    "google favicon",
];

/// SEO / 营销工具爬虫的 UA 特征串（小写匹配）。
///
/// 这一类不带来读者，只带来「你的文章被哪些站点收录」的情报——在 Cloudflare
/// 侧可以直接挡在应用之外（见 `docs/cloudflare-bot-rules.md`）。
const SEO_TOOL_SIGNATURES: &[&str] = &[
    "semrush",
    "ahrefs",
    "mj12",
    "majestic12",
    "dotbot",
    "seranking",
    "serpbot",
    "serpstatbot",
    "dataforseo",
    "shapbot",
    "seospider",
    "sistrix",
    "screaming frog",
    "keys-so-bot",
    "seostar",
    "rogerbot",
    "seokicks",
    "cognitiveseo",
    "sitebulb",
    "zoominfobot",
    "adbot",
    "megaindex",
    "searchnut",
    "rankbot",
    "webz.io",
    "webzio",
    "netcraftsurveyagent",
    "linkpadbot",
    "seostar",
    "spiderbot",
    "searchmetricsbot",
    "pinterestbot",
    "tumblrbot",
];

/// 扫描器 / 云主机探测的 UA 特征串（小写匹配）。
///
/// 这一类绝大多数来自云厂商网段（阿里 / 腾讯 / AWS / Azure…），
/// 只是在扫端口、探路径，不是读者。
const SCANNER_SIGNATURES: &[&str] = &[
    "masscan",
    "nmap",
    "zgrab",
    "zmap",
    "sqlmap",
    "nuclei",
    "nikto",
    "wpscan",
    "acunetix",
    "nessus",
    "openvas",
    "dirbuster",
    "gobuster",
    "netsparker",
    "burpsuite",
    "arachni",
    "commix",
    "xsser",
    "whatweb",
    "detectify",
    "censys",
    "shodan",
    "leakix",
    "internet-measurement",
    "paloaltonetworks",
    "binaryedge",
    "stretchoid",
    "censysinspect",
    "cloudflare radar",
    "alibaba",
    "aliyun",
    "tencent",
    "qcloud",
    "huaweicloud",
    "amazonaws",
    "azure",
    "googleusercontent",
    "googleapis",
    "uptimerobot",
    "site24x7",
    "statuscake",
];

/// 泛爬虫 / 脚本客户端的 UA 特征串（小写匹配）。
const GENERIC_BOT_SIGNATURES: &[&str] = &[
    "bot",
    "crawler",
    "crawling",
    "spider",
    "scraper",
    "scraping",
    "curl/",
    "wget/",
    "python-requests",
    "python-urllib",
    "python/",
    "go-http-client",
    "okhttp",
    "axios",
    "node-fetch",
    "postmanruntime",
    "insomnia",
    "apache-httpclient",
    "httpclient",
    "http_request",
    "guzzlehttp",
    "aiohttp",
    "lwp-request",
    "libwww-perl",
    "perl/",
    "ruby/",
    "php/",
    "java/",
    "perlbot",
    "headlesschrome",
    "phantomjs",
    "scrapy",
    "mechanize",
    "colly",
    "htmlunit",
    "httpie",
    "powershell",
    "restsharp",
    "wordpress/",
    "feedfetcher",
];

/// 是否为 AI 爬虫 / AI 抓取器（**不含** `*-User` 代真人取页）。
pub fn is_ai_bot(ua: &str) -> bool {
    let lower = ua.to_ascii_lowercase();
    if lower.is_empty() {
        return false;
    }
    if AI_USER_SIGNATURES.iter().any(|sig| lower.contains(sig)) {
        return false;
    }
    AI_CRAWLER_SIGNATURES.iter().any(|sig| lower.contains(sig))
}

/// 是否为 AI 助手代真人取页（`ChatGPT-User` 等）。
pub fn is_ai_user(ua: &str) -> bool {
    let lower = ua.to_ascii_lowercase();
    !lower.is_empty() && AI_USER_SIGNATURES.iter().any(|sig| lower.contains(sig))
}

/// 判定是否爬虫。命中任一特征串即认定。
///
/// 空 UA 返回 `false`——没有 UA 只说明「认不出」，不等于「是机器人」，
/// 这种情况由 `Bucket::Unknown` 单独表达，统计上按「非机器人但也不计入
/// 真实阅读」处理（见 [`human_condition`]）。
pub fn is_bot(ua: &str) -> bool {
    classify(ua).is_bot()
}

/// 流量分桶判定。
pub fn classify(ua: &str) -> Bucket {
    let ua = ua.trim();
    if ua.is_empty() {
        return Bucket::Unknown;
    }
    let lower = ua.to_ascii_lowercase();

    // 1) AI 代真人取页：必须最先判，否则会被下面的泛爬虫规则误伤
    if AI_USER_SIGNATURES.iter().any(|sig| lower.contains(sig)) {
        return Bucket::AiUser;
    }
    // 2) 有明确厂商标识的机器人（最可靠）
    if contains_any(&lower, SEARCH_SIGNATURES) {
        return Bucket::Search;
    }
    if contains_any(&lower, AI_CRAWLER_SIGNATURES) {
        return Bucket::AiCrawler;
    }
    if contains_any(&lower, SEO_TOOL_SIGNATURES) {
        return Bucket::SeoTool;
    }
    if contains_any(&lower, SCANNER_SIGNATURES) {
        return Bucket::Scanner;
    }
    // 3) 泛爬虫关键字（`bot` / `crawler` / `curl` …）
    if contains_any(&lower, GENERIC_BOT_SIGNATURES) {
        return Bucket::BotOther;
    }
    // 4) 伪装成浏览器的机器人：UA 自称浏览器，却缺少该浏览器必带的特征
    if detect_fake_browser(&lower) {
        return Bucket::Fake;
    }
    // 5) 兜底：真人浏览器
    Bucket::Human
}

/// UA 小写串是否命中任一特征串。
fn contains_any(lower: &str, signatures: &[&str]) -> bool {
    signatures.iter().any(|sig| lower.contains(sig))
}

/// 伪装成浏览器的结构特征。
///
/// 判定依据是「真浏览器一定带、伪装者常漏」的特征：
/// - 浏览器必有渲染引擎标识（`AppleWebKit` / `Gecko` / `Trident` / `Presto`），
///   缺了就不是浏览器；
/// - Chrome 系一定带 `AppleWebKit`；
/// - iOS Safari 一定带 `Version/x.y`（微信/QQ 等内置浏览器不带，故先排除）。
///
/// 这些特征与「伪装者用哪个版本号」无关，故对轮换版本号的机器人同样有效。
fn detect_fake_browser(lower: &str) -> bool {
    // 自称浏览器却没有任何引擎标识
    if lower.contains("mozilla/5.0") && !has_engine_marker(lower) {
        return true;
    }
    // 自称 Chrome 却没有 AppleWebKit
    if lower.contains("chrome/") && !lower.contains("applewebkit") && !lower.contains("gecko") {
        return true;
    }
    // iOS 设备缺 `Version/`：真 Safari 必带，内置浏览器除外
    if is_ios_ua(lower) && !lower.contains("version/") && !is_in_app_browser(lower) {
        return true;
    }
    false
}

/// 是否带渲染引擎标识。
fn has_engine_marker(lower: &str) -> bool {
    lower.contains("applewebkit")
        || lower.contains("gecko")
        || lower.contains("trident")
        || lower.contains("presto")
        || lower.contains("edg/")
        || lower.contains("edge/")
}

/// UA 是否「不像真人浏览器」：结构特征缺失，或浏览器 / 系统版本早已过时。
///
/// 用来给「伪装车队」判定加一道保险——只有本身就不像真人浏览器的 UA
/// （如声称自己是 iPhone Safari 13 却缺 `Version/`、或报 2015 年的版本号）
/// 才会被自动判成机器人；主流 Chrome / Safari UA 即便行为异常，也只
/// 列为候选等人工确认，避免误伤真实读者。
pub fn is_implausible_ua(ua: &str) -> bool {
    let ua = ua.trim();
    if ua.is_empty() {
        return false;
    }
    let lower = ua.to_ascii_lowercase();
    detect_fake_browser(&lower) || is_obsolete_version(&lower)
}

/// 版本过时判定（以 2026 年为基准：Chrome < 100、iOS < 15、Safari < 15
/// 都属于「今天还假装自己是这个版本」的可疑信号）。
fn is_obsolete_version(lower: &str) -> bool {
    if let Some(major) = major_after(lower, "chrome/") {
        if major < 100 {
            return true;
        }
    }
    if let Some(major) = major_after(lower, "cpu iphone os ") {
        if major < 15 {
            return true;
        }
    }
    if let Some(major) = major_after(lower, "cpu os ") {
        if major < 15 {
            return true;
        }
    }
    if let Some(major) = major_after(lower, "version/") {
        if major < 15 {
            return true;
        }
    }
    false
}

/// 取 UA 中某个标记之后的主版本号（第一段数字）。
fn major_after(lower: &str, marker: &str) -> Option<u32> {
    let idx = lower.find(marker)? + marker.len();
    let digits: String = lower[idx..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// 是否 iOS / iPadOS 设备 UA。
fn is_ios_ua(lower: &str) -> bool {
    lower.contains("iphone") || lower.contains("ipad") || lower.contains("ipod")
}

/// 是否 App 内置浏览器（微信 / QQ / 支付宝 / 百度 / UC 等）。
///
/// 它们刻意不带 `Version/`，不能当成伪装浏览器。
fn is_in_app_browser(lower: &str) -> bool {
    const IN_APP: &[&str] = &[
        "micromessenger",
        "qq/",
        "mqqbrowser",
        "alipayclient",
        "alipay",
        "baiduboxapp",
        "ucbrowser",
        "ucweb",
        "samsungbrowser",
        "quark",
        "miuibrowser",
        "huaweibrowser",
        "opera mini",
        "opera mobi",
        "electron",
        "wechat",
    ];
    contains_any(lower, IN_APP)
}

/// 解析 User-Agent。
///
/// 返回的 `browser` / `os` 为中文展示名（如「Chrome」「Windows」），
/// 便于后台直接展示而不必再维护一张映射表。
pub fn parse(ua: &str) -> UserAgentInfo {
    let ua = ua.trim();
    if ua.is_empty() {
        return UserAgentInfo::empty();
    }
    let lower = ua.to_ascii_lowercase();

    let bucket = classify(ua);
    if bucket.is_bot() {
        // 爬虫不细分浏览器/系统——归为「爬虫」比硬猜 Chrome 更有信息量。
        return UserAgentInfo {
            device_type: DeviceType::Bot,
            browser: "爬虫".into(),
            os: "爬虫".into(),
            bucket,
        };
    }

    // `ai_user` / `unknown` 仍是「像浏览器的 UA」，按真实设备继续解析，
    // 这样后台的设备构成不会因为一个 AI 引荐就把「移动端」占比抹掉。
    let device_type = detect_device(&lower);
    let browser = detect_browser(&lower);
    let os = detect_os(&lower);
    UserAgentInfo {
        device_type,
        browser,
        os,
        bucket,
    }
}

/// 设备类型判定（入参已转小写）。
fn detect_device(lower: &str) -> DeviceType {
    // 平板优先于手机：iPad UA 含 Mobile，Android 平板不含 Mobile 但含 Tablet
    if lower.contains("ipad")
        || lower.contains("tablet")
        || lower.contains("playbook")
        || lower.contains("kindle")
        || lower.contains("silk/")
        || (lower.contains("android") && !lower.contains("mobile"))
    {
        return DeviceType::Tablet;
    }
    if lower.contains("mobi")
        || lower.contains("iphone")
        || lower.contains("ipod")
        || lower.contains("android")
        || lower.contains("windows phone")
        || lower.contains("blackberry")
        || lower.contains("opera mini")
        || lower.contains("opera mobi")
    {
        return DeviceType::Mobile;
    }
    if lower.contains("windows")
        || lower.contains("macintosh")
        || lower.contains("mac os")
        || lower.contains("linux")
        || lower.contains("x11")
        || lower.contains("cros")
    {
        return DeviceType::Desktop;
    }
    DeviceType::Other
}

/// 浏览器判定（入参已转小写）。
///
/// 顺序：微信/QQ 等内置浏览器 → Edge → Chrome 系 → Firefox → Safari。
/// Chromium 内核的浏览器（Chrome/Edge/Opera/三星等）都含 `chrome`，
/// 故需靠各自更具体的特征串先行命中。
fn detect_browser(lower: &str) -> String {
    if lower.contains("micromessenger") {
        return "微信内置".into();
    }
    if lower.contains("qq/") || lower.contains("mqqbrowser") {
        return "QQ 内置".into();
    }
    if lower.contains("alipayclient") || lower.contains("alipay") {
        return "支付宝".into();
    }
    if lower.contains("baiduboxapp") {
        return "百度".into();
    }
    if lower.contains("edg/") || lower.contains("edge/") || lower.contains("edga/") {
        return "Edge".into();
    }
    if lower.contains("opr/") || lower.contains("opera") {
        return "Opera".into();
    }
    if lower.contains("samsungbrowser") {
        return "三星浏览器".into();
    }
    if lower.contains("ucbrowser") || lower.contains("ucweb") {
        return "UC 浏览器".into();
    }
    if lower.contains("firefox/") || lower.contains("fxios/") {
        return "Firefox".into();
    }
    if lower.contains("chrome/") || lower.contains("crios/") || lower.contains("chromium") {
        return "Chrome".into();
    }
    if lower.contains("safari/") || lower.contains("applewebkit") {
        return "Safari".into();
    }
    if lower.contains("msie ") || lower.contains("trident/") {
        return "IE".into();
    }
    "其他".into()
}

/// 操作系统判定（入参已转小写）。
///
/// 鸿蒙优先于 Android：HarmonyOS UA 通常同时含 Android 与 Harmony/Android
/// 兼容标识，若先判 Android 会把鸿蒙设备全归成 Android。
fn detect_os(lower: &str) -> String {
    if lower.contains("harmony") || lower.contains("openharmony") {
        return "鸿蒙".into();
    }
    if lower.contains("windows nt") || lower.contains("windows phone") {
        return "Windows".into();
    }
    if lower.contains("android") {
        return "Android".into();
    }
    if lower.contains("iphone") || lower.contains("ipad") || lower.contains("ipod") {
        return "iOS".into();
    }
    if lower.contains("mac os") || lower.contains("macintosh") {
        return "macOS".into();
    }
    if lower.contains("linux") || lower.contains("x11") {
        return "Linux".into();
    }
    "其他".into()
}

/// 真人流量的 SQL WHERE 条件（`alias` 为表别名，可为空串）。
///
/// 「真人」= `human` + `ai_user` 两个桶。历史行（`bucket` 为空）用
/// `device != 'bot'` 兜底——迁移未跑完时也不会把机器人算成真人。
pub fn human_condition(alias: &str) -> String {
    let p = if alias.is_empty() {
        String::new()
    } else {
        format!("{alias}.")
    };
    format!("({p}bucket IN ('human','ai_user') OR ({p}bucket = '' AND {p}device != 'bot'))")
}

/// 机器人流量的 SQL WHERE 条件（`alias` 为表别名，可为空串）。
pub fn bot_condition(alias: &str) -> String {
    let p = if alias.is_empty() {
        String::new()
    } else {
        format!("{alias}.")
    };
    format!("({p}bucket IN ('search','ai_crawler','seo_tool','scanner','fake','bot_other'))")
}

/// 全部流量的 SQL WHERE 条件（`alias` 为表别名，可为空串）。
///
/// 「含爬虫」口径：真人与机器人一起算，但**自家机器的互访任何时候都不算**
/// （它既不是读者也不是爬虫，是自家生态内部的跳转）。
pub fn all_condition(alias: &str) -> String {
    let p = if alias.is_empty() {
        String::new()
    } else {
        format!("{alias}.")
    };
    format!("({p}bucket != 'self')")
}

#[cfg(test)]
mod tests {
    use super::*;

    const IPHONE_SAFARI: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1";
    const WINDOWS_CHROME: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";
    const IPAD: &str = "Mozilla/5.0 (iPad; CPU OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1";
    const ANDROID_TABLET: &str = "Mozilla/5.0 (Linux; Android 13; SM-X700) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";
    const ANDROID_PHONE: &str = "Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Mobile Safari/537.36";
    const WECHAT: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148 MicroMessenger/8.0.42";
    const GOOGLEBOT: &str =
        "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)";

    #[test]
    fn empty_ua_is_other() {
        let info = parse("");
        assert_eq!(info.device_type, DeviceType::Other);
        assert_eq!(info.browser, "其他");
        assert_eq!(info.os, "其他");
        assert_eq!(info.bucket, Bucket::Unknown);
    }

    #[test]
    fn desktop_windows_chrome() {
        let info = parse(WINDOWS_CHROME);
        assert_eq!(info.device_type, DeviceType::Desktop);
        assert_eq!(info.browser, "Chrome");
        assert_eq!(info.os, "Windows");
        assert_eq!(info.bucket, Bucket::Human);
    }

    #[test]
    fn mobile_iphone_safari() {
        let info = parse(IPHONE_SAFARI);
        assert_eq!(info.device_type, DeviceType::Mobile);
        assert_eq!(info.browser, "Safari");
        assert_eq!(info.os, "iOS");
        assert_eq!(info.bucket, Bucket::Human);
    }

    #[test]
    fn ipad_counts_as_tablet_not_mobile() {
        // iPad UA 同时含 iPad 与 Mobile——平板必须先判
        let info = parse(IPAD);
        assert_eq!(info.device_type, DeviceType::Tablet);
        assert_eq!(info.os, "iOS");
    }

    #[test]
    fn android_tablet_without_mobile_is_tablet() {
        // Android 平板不含 Mobile——平板必须先判
        let info = parse(ANDROID_TABLET);
        assert_eq!(info.device_type, DeviceType::Tablet);
        assert_eq!(info.os, "Android");
    }

    #[test]
    fn android_phone_is_mobile() {
        let info = parse(ANDROID_PHONE);
        assert_eq!(info.device_type, DeviceType::Mobile);
    }

    #[test]
    fn wechat_embedded_browser_not_safari() {
        let info = parse(WECHAT);
        assert_eq!(info.browser, "微信内置");
        assert_eq!(info.device_type, DeviceType::Mobile);
        // 内置浏览器不是伪装：没有 Version/ 也要算真人
        assert_eq!(info.bucket, Bucket::Human);
    }

    #[test]
    fn bots_detected_and_not_treated_as_chrome() {
        // 爬虫 UA 含 Safari/Mozilla，若先判浏览器会误归 Chrome
        let info = parse(GOOGLEBOT);
        assert_eq!(info.device_type, DeviceType::Bot);
        assert_eq!(info.browser, "爬虫");
        assert!(is_bot(GOOGLEBOT));
        assert_eq!(info.bucket, Bucket::Search);
    }

    #[test]
    fn common_bots_detected() {
        for ua in [
            "Mozilla/5.0 (compatible; Baiduspider/2.0; +http://www.baidu.com/search/spider.html)",
            "curl/8.4.0",
            "python-requests/2.31.0",
            "Mozilla/5.0 (compatible; YandexBot/3.0)",
        ] {
            assert!(is_bot(ua), "应识别为爬虫: {ua}");
        }
    }

    #[test]
    fn regular_ua_is_not_bot() {
        assert!(!is_bot(WINDOWS_CHROME));
        assert!(!is_bot(IPHONE_SAFARI));
        assert!(!is_bot(""));
    }

    #[test]
    fn ai_crawlers_detected_as_bot_and_ai_bot() {
        for ua in [
            "Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko); compatible; GPTBot/1.2; +https://openai.com/gptbot",
            "Mozilla/5.0 (compatible; OAI-SearchBot/1.0; +https://openai.com/searchbot)",
            "Mozilla/5.0 (compatible; ClaudeBot/1.0; +claudebot@anthropic.com)",
            "Mozilla/5.0 (compatible; PerplexityBot/1.0; +https://perplexity.ai/perplexitybot)",
            "Mozilla/5.0 (compatible; Bytespider; spider-feedback@bytedance.com)",
            "Mozilla/5.0 (compatible; meta-externalagent/1.1 (+https://developers.facebook.com/docs/sharing/webmasters/crawler))",
        ] {
            assert!(is_bot(ua), "AI 爬虫应算爬虫: {ua}");
            assert!(is_ai_bot(ua), "应识别为 AI 爬虫: {ua}");
            assert_eq!(classify(ua), Bucket::AiCrawler, "桶应为 AI 爬虫: {ua}");
        }
        assert!(!is_ai_bot(GOOGLEBOT));
        assert!(!is_ai_bot(WINDOWS_CHROME));
        assert!(!is_ai_bot(""));
    }

    #[test]
    fn ai_user_agents_count_as_human_readers() {
        // AI 助手代真人取页：是真人带来的阅读，不能当爬虫剔掉
        for ua in [
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36; ChatGPT-User/1.0",
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36; Claude-User/1.0",
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36; Perplexity-User/1.0",
        ] {
            assert_eq!(classify(ua), Bucket::AiUser, "应归 AI 代真人桶: {ua}");
            assert!(!is_bot(ua), "AI 代真人不算爬虫: {ua}");
            assert!(!is_ai_bot(ua), "AI 代真人不算 AI 爬虫: {ua}");
            assert!(is_ai_user(ua));
            assert!(Bucket::AiUser.is_human());
        }
    }

    #[test]
    fn seo_tool_crawlers_get_their_own_bucket() {
        for ua in [
            "Mozilla/5.0 (compatible; SemrushBot/7~bl; +http://www.semrush.com/bot.html)",
            "Mozilla/5.0 (compatible; AhrefsBot/7.0; +http://ahrefs.com/robot/)",
            "Mozilla/5.0 (compatible; MJ12bot/v1.4.8)",
            "Mozilla/5.0 (compatible; DotBot/1.2)",
            "Mozilla/5.0 (compatible; SERankingBot)",
            "Mozilla/5.0 (compatible; DataForSeoBot/1.0)",
            "Mozilla/5.0 (compatible; ShapBot)",
        ] {
            assert_eq!(classify(ua), Bucket::SeoTool, "应归 SEO 工具桶: {ua}");
            assert!(is_bot(ua));
        }
    }

    #[test]
    fn scanners_get_their_own_bucket() {
        for ua in [
            "Mozilla/5.0 zgrab/0.x",
            "Mozilla/5.0 (compatible; masscan/1.3)",
            "Mozilla/5.0 (compatible; Nuclei - Open-source project)",
            "curl/7.81.0",
        ] {
            assert!(is_bot(ua), "应识别为扫描器/脚本: {ua}");
        }
    }

    #[test]
    fn fake_browsers_are_detected() {
        // 声称是浏览器却没有任何渲染引擎标识
        assert_eq!(
            classify("Mozilla/5.0 (iPhone; CPU iPhone OS 13_2_3 like Mac OS X) Safari/604.1"),
            Bucket::Fake
        );
        // 声称是 Chrome 却没有 AppleWebKit
        assert_eq!(
            classify("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/120.0.0.0 Safari/537.36"),
            Bucket::Fake
        );
        // iOS Safari 缺 Version/（内置浏览器除外）
        assert_eq!(
            classify(
                "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148 Safari/604.1"
            ),
            Bucket::Fake
        );
        // 真浏览器不能被误判
        assert_eq!(classify(IPHONE_SAFARI), Bucket::Human);
        assert_eq!(classify(WINDOWS_CHROME), Bucket::Human);
        assert_eq!(classify(WECHAT), Bucket::Human);
    }

    #[test]
    fn edge_and_firefox_recognized() {
        let edge = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36 Edg/120.0.0.0";
        assert_eq!(parse(edge).browser, "Edge");
        let firefox = "Mozilla/5.0 (X11; Linux x86_64; rv:121.0) Gecko/20100101 Firefox/121.0";
        let info = parse(firefox);
        assert_eq!(info.browser, "Firefox");
        assert_eq!(info.os, "Linux");
        assert_eq!(info.device_type, DeviceType::Desktop);
    }

    #[test]
    fn device_type_as_str_is_stable() {
        assert_eq!(DeviceType::Desktop.as_str(), "desktop");
        assert_eq!(DeviceType::Mobile.as_str(), "mobile");
        assert_eq!(DeviceType::Tablet.as_str(), "tablet");
        assert_eq!(DeviceType::Bot.as_str(), "bot");
        assert_eq!(DeviceType::Other.as_str(), "other");
    }

    #[test]
    fn bucket_helpers() {
        assert!(Bucket::Human.is_human());
        assert!(Bucket::AiUser.is_human());
        assert!(!Bucket::Unknown.is_human());
        assert!(!Bucket::Unknown.is_bot());
        assert!(Bucket::Search.is_bot());
        assert!(Bucket::Fake.is_bot());
        assert_eq!(Bucket::Human.as_str(), "human");
        assert_eq!(Bucket::AiUser.as_str(), "ai_user");
        assert_eq!(Bucket::BotOther.as_str(), "bot_other");
    }

    #[test]
    fn self_traffic_is_neither_human_nor_bot() {
        // 自家机器的互访：既不是读者，也不是爬虫
        assert!(!Bucket::SelfTraffic.is_human());
        assert!(!Bucket::SelfTraffic.is_bot());
        assert_eq!(Bucket::SelfTraffic.as_str(), "self");
    }

    #[test]
    fn sql_conditions_use_alias() {
        assert_eq!(
            human_condition(""),
            "(bucket IN ('human','ai_user') OR (bucket = '' AND device != 'bot'))"
        );
        assert!(human_condition("pv").starts_with("(pv.bucket IN"));
        assert!(bot_condition("pv").contains("'seo_tool'"));
    }
}
