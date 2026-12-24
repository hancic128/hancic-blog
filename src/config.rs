use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub data_dir: PathBuf,
    /// 站点部署子路径（如 `/blog`）；空表示根路径部署。
    /// 非空时页面链接/静态资源/重定向均带此前缀，nginx 反代需剥前缀转发。
    pub base_path: String,
    pub site_url: String,
    pub site_name: String,
    pub site_desc: String,
    pub active_theme: String,
    pub image_compress: bool,
    pub image_max_edge: u32,
    pub image_quality: u8,
    pub upload_max_image: u64,
    pub upload_max_video: u64,
    pub upload_max_file: u64,
    /// 评论系统（remark42）内部 API 地址，如 `http://host.docker.internal:8091`。
    /// 为空表示未配置，后台「评论审核」页只显示配置提示。生产由环境变量
    /// `COMMENTS_API_URL` 注入（见 `apply_env_overrides`）。
    pub comments_api_url: String,
    /// 评论系统 site id（remark42 的 `SITE`），由 `COMMENTS_SITE_ID` 注入。
    pub comments_site_id: String,
    /// 评论系统 admin 口令（remark42 的 `ADMIN_PASSWD`），仅由服务端用于
    /// Basic Auth 调用管理 API；由 `COMMENTS_ADMIN_PASSWD` 注入，**不下发浏览器**。
    pub comments_admin_passwd: String,
    /// 评论本地索引的后台同步间隔（秒）；0 = 关闭后台同步（测试用）。
    /// 由 `COMMENTS_SYNC_INTERVAL_SECS` 覆盖，默认 300 秒。
    pub comments_sync_interval_secs: u64,
    /// 受信任反代（统一入口 SSO）的共享密钥：nginx 的 `auth_request` 通过后注入
    /// `X-Hancic-Proxy-Secret` 头，值与本项一致时后台会话直接标记为管理员。
    /// 为空 = 关闭该通道，后台仍走自建的口令登录。由 `TRUSTED_PROXY_SECRET` 注入。
    pub trusted_proxy_secret: String,
}

impl Config {
    pub fn defaults() -> Self {
        Self {
            host: "0.0.0.0".into(),
            port: 8090,
            data_dir: PathBuf::from("data"),
            base_path: String::new(),
            site_url: String::new(),
            site_name: "我的博客".into(),
            site_desc: String::new(),
            active_theme: "default".into(),
            image_compress: true,
            image_max_edge: 2000,
            image_quality: 85,
            upload_max_image: 10 * 1024 * 1024,
            upload_max_video: 100 * 1024 * 1024,
            upload_max_file: 50 * 1024 * 1024,
            comments_api_url: String::new(),
            comments_site_id: String::new(),
            comments_admin_passwd: String::new(),
            comments_sync_interval_secs: 300,
            trusted_proxy_secret: String::new(),
        }
    }

    /// 用环境变量覆盖评论系统配置（生产由容器 `.env` 注入；配置文件里留空即可）。
    /// 只读这三个非空环境变量；未设置或为空时保留原值。
    /// 口令只放环境变量、不进镜像/仓库/模板，Debug 打印 Config 时也不应出现在日志。
    pub fn apply_env_overrides(&mut self) {
        fn nonempty(key: &str) -> Option<String> {
            std::env::var(key)
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        }
        // 站点公开地址（canonical/OG/Twitter 与评论计数 URL 都用它）。生产在
        // 宿主 .env 里设 SITE_URL=https://blog.hancic.site；配置文件中仍是占位符。
        if let Some(v) = nonempty("SITE_URL") {
            self.site_url = v;
        }
        if let Some(v) = nonempty("COMMENTS_API_URL") {
            self.comments_api_url = v;
        }
        if let Some(v) = nonempty("COMMENTS_SITE_ID") {
            self.comments_site_id = v;
        }
        if let Some(v) = nonempty("COMMENTS_ADMIN_PASSWD") {
            self.comments_admin_passwd = v;
        }
        if let Some(v) = nonempty("COMMENTS_SYNC_INTERVAL_SECS").and_then(|v| v.parse::<u64>().ok()) {
            self.comments_sync_interval_secs = v;
        }
        // 受信任反代（统一入口 SSO）共享密钥：与 nginx 宿主 .env 里的同名项一致。
        if let Some(v) = nonempty("TRUSTED_PROXY_SECRET") {
            self.trusted_proxy_secret = v;
        }
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        // 文件不存在时全部用默认值；存在时用 toml 覆盖（serde(default) 处理缺省字段）
        match std::fs::read_to_string(path) {
            Ok(content) => toml::from_str::<Config>(&content)
                .map_err(|e| format!("解析配置文件 {} 失败: {e}", path.display())),
            Err(_) => Ok(Self::defaults()),
        }
    }

    pub fn default_for_temp_dir() -> Self {
        Self::defaults().with_data_dir(std::env::temp_dir().join("hancic-dev"))
    }

    pub fn with_data_dir(mut self, dir: PathBuf) -> Self {
        self.data_dir = dir;
        self
    }
}

impl Default for Config {
    fn default() -> Self {
        Self::defaults()
    }
}
