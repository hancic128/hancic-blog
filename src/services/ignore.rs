//! 忽略名单：自家机器的 IP / 网段。
//!
//! 自家机器之间的互访（自己那台服务器跳到博客、再跳回博客）不是读者流量，
//! 却会实打实地抬高访问量——后台的「来源明细」里那一大坨站内自引用多半
//! 就是它。这类访问单独归入「自家互访」桶：**既不计入真实阅读，也不计入
//! 爬虫量**，任何口径下都不算访问量。
//!
//! 配置在后台「站点设置 → 统计忽略 IP」，一行一条，支持单个 IP 与 CIDR 网段：
//!
//! ```text
//! 111.202.149.5
//! 111.202.149.0/24
//! ```

use std::net::IpAddr;

/// 一条忽略规则：地址 + 前缀长度。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    addr: IpAddr,
    prefix: u8,
}

impl Rule {
    /// 规则是否命中给定 IP。
    pub fn matches(&self, ip: &IpAddr) -> bool {
        match (self.addr, ip) {
            (IpAddr::V4(net), IpAddr::V4(target)) => {
                let mask = v4_mask(self.prefix);
                u32::from(net) & mask == u32::from(*target) & mask
            }
            (IpAddr::V6(net), IpAddr::V6(target)) => {
                let net = net.octets();
                let target = target.octets();
                let full = (self.prefix / 8) as usize;
                let rem = self.prefix % 8;
                if net[..full] != target[..full] {
                    return false;
                }
                if rem == 0 {
                    return true;
                }
                let mask = 0xffu8 << (8 - rem);
                net[full] & mask == target[full] & mask
            }
            // IPv4 与 IPv6 不互通
            _ => false,
        }
    }
}

/// IPv4 前缀掩码（`prefix = 0` 表示匹配全部地址）。
fn v4_mask(prefix: u8) -> u32 {
    if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix.min(32))
    }
}

/// 解析忽略名单（逗号 / 换行 / 空格分隔均可）。
///
/// 单条格式：`<地址>` 或 `<地址>/<前缀>`。非法条目直接跳过——配置里手滑
/// 写错一个 shouldn't 让整份名单失效。
pub fn parse_spec(spec: &str) -> Vec<Rule> {
    let mut out = Vec::new();
    for item in spec.split([',', '\n', '\r', ' ', '\t']) {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let (addr_part, prefix_part) = match item.split_once('/') {
            Some((a, p)) => (a.trim(), Some(p.trim())),
            None => (item, None),
        };
        let Ok(addr) = addr_part.parse::<IpAddr>() else {
            continue;
        };
        let max_prefix = if addr.is_ipv4() { 32 } else { 128 };
        let prefix = match prefix_part {
            Some(p) => match p.parse::<u8>() {
                Ok(v) if v <= max_prefix => v,
                _ => continue,
            },
            None => max_prefix,
        };
        out.push(Rule { addr, prefix });
    }
    out
}

/// IP 是否命中忽略名单。
pub fn is_ignored(spec: &str, ip: &str) -> bool {
    if spec.trim().is_empty() {
        return false;
    }
    let Ok(target) = ip.trim().parse::<IpAddr>() else {
        return false;
    };
    parse_spec(spec).iter().any(|r| r.matches(&target))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_ip_and_cidr() {
        let rules = parse_spec("111.202.149.5, 111.202.149.0/24");
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].prefix, 32);
        assert_eq!(rules[1].prefix, 24);
    }

    #[test]
    fn skips_invalid_entries() {
        let rules = parse_spec("not-an-ip, 111.202.149.0/99, 10.0.0.1");
        assert_eq!(rules.len(), 1);
    }

    #[test]
    fn cidr_matches_range() {
        let spec = "111.202.149.0/24";
        assert!(is_ignored(spec, "111.202.149.1"));
        assert!(is_ignored(spec, "111.202.149.254"));
        assert!(!is_ignored(spec, "111.202.150.1"));
        assert!(!is_ignored(spec, "8.8.8.8"));
    }

    #[test]
    fn exact_ip_match() {
        assert!(is_ignored("111.202.149.5", "111.202.149.5"));
        assert!(!is_ignored("111.202.149.5", "111.202.149.6"));
    }

    #[test]
    fn empty_spec_matches_nothing() {
        assert!(!is_ignored("", "111.202.149.5"));
        assert!(!is_ignored("   ", "111.202.149.5"));
        // 非法 IP 不应命中
        assert!(!is_ignored("111.202.149.5", "not-an-ip"));
    }

    #[test]
    fn ipv6_cidr_matches() {
        let spec = "2001:db8::/32";
        assert!(is_ignored(spec, "2001:db8::1"));
        assert!(!is_ignored(spec, "2001:db9::1"));
    }

    #[test]
    fn mixed_separators() {
        let spec = "111.202.149.0/24\n10.0.0.1,192.168.1.1";
        assert!(is_ignored(spec, "111.202.149.9"));
        assert!(is_ignored(spec, "10.0.0.1"));
        assert!(is_ignored(spec, "192.168.1.1"));
        assert!(!is_ignored(spec, "192.168.1.2"));
    }
}
