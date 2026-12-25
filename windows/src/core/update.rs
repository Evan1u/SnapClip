//! Picks the newest usable build from the GitHub Releases list.

use crate::core::lang::tr;
use serde_json::Value;

const DOWNLOADS: &str = "https://github.com/Evan1u/SnapClip/releases/download/";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub sha256: [u8; 32],
}

/// Accepts exactly `MAJOR.MINOR.PATCH`.
pub fn parse_version(s: &str) -> Option<[u32; 3]> {
    let mut out = [0; 3];
    let mut parts = s.split('.');
    for n in &mut out {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|c| c.is_ascii_digit()) || (part.len() > 1 && part.starts_with('0')) {
            return None;
        }
        *n = part.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

fn parse_sha256(s: &str) -> Option<[u8; 32]> {
    let hex = s.strip_prefix("sha256:")?;
    if hex.len() != 64 || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// The newest release with a Windows build, if it is newer than `current`.
/// Pre-releases count; Mac-only releases are skipped.
pub fn newer(json: &[u8], current: &str) -> Result<Option<Release>, String> {
    let bad = || tr("GitHub 返回的数据无法识别", "GitHub returned data that SnapClip can't read").to_string();
    let list: Value = serde_json::from_slice(json).map_err(|_| bad())?;
    let best = list
        .as_array()
        .ok_or_else(bad)?
        .iter()
        .filter(|r| r["draft"] != true)
        .filter_map(|r| {
            let version = r["tag_name"].as_str()?.strip_prefix('v')?;
            let number = parse_version(version)?;
            let name = format!("SnapClip-v{version}-windows-x64.exe");
            let asset = r["assets"].as_array()?.iter().find(|a| a["name"] == name.as_str())?;
            Some((number, version, asset))
        })
        .max_by_key(|r| r.0);
    let Some((number, version, asset)) = best else { return Ok(None) };
    if number <= parse_version(current).ok_or_else(bad)? {
        return Ok(None);
    }
    let url = asset["browser_download_url"].as_str().filter(|u| u.starts_with(DOWNLOADS)).ok_or_else(bad)?;
    let sha256 = asset["digest"].as_str().and_then(parse_sha256).ok_or(tr("更新包缺少 SHA-256 校验值", "The update has no SHA-256 checksum"))?;
    Ok(Some(Release { version: version.into(), url: url.into(), sha256 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, asset: &str, digest: &str) -> String {
        format!(
            r#"{{"tag_name":"{tag}","draft":false,"prerelease":true,"assets":[
                {{"name":"SnapClip-{tag}-arm64.zip","browser_download_url":"x"}},
                {{"name":"{asset}","browser_download_url":"{DOWNLOADS}{tag}/{asset}","digest":"{digest}"}}]}}"#
        )
    }

    fn windows(tag: &str) -> String {
        release(tag, &format!("SnapClip-{tag}-windows-x64.exe"), &format!("sha256:{}", "0a".repeat(32)))
    }

    fn pick(items: &[String], current: &str) -> Result<Option<Release>, String> {
        newer(format!("[{}]", items.join(",")).as_bytes(), current)
    }

    #[test]
    fn versions_are_strict() {
        assert_eq!(parse_version("1.10.2"), Some([1, 10, 2]));
        for bad in ["1.2", "1.2.3.4", "01.2.3", "1.2.x", "", "1..2", "+1.2.3", "1.2.99999999999"] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
    }

    #[test]
    fn picks_the_highest_version_not_the_first() {
        let found = pick(&[windows("v1.9.0"), windows("v1.10.0"), windows("v1.2.0")], "1.5.1").unwrap().unwrap();
        assert_eq!(found.version, "1.10.0");
        assert_eq!(found.sha256, [0x0a; 32]);
        assert!(found.url.ends_with("v1.10.0/SnapClip-v1.10.0-windows-x64.exe"));
    }

    #[test]
    fn never_offers_the_same_or_an_older_version() {
        assert_eq!(pick(&[windows("v1.5.1")], "1.5.1"), Ok(None));
        assert_eq!(pick(&[windows("v1.5.0")], "1.5.1"), Ok(None));
        assert_eq!(pick(&[], "1.5.1"), Ok(None));
    }

    #[test]
    fn skips_mac_only_releases_and_drafts() {
        let mac = release("v2.0.0", "SnapClip-v2.0.0-arm64.dmg", "");
        let draft = windows("v3.0.0").replace("\"draft\":false", "\"draft\":true");
        assert_eq!(pick(&[mac, draft, windows("v1.6.0")], "1.5.1").unwrap().unwrap().version, "1.6.0");
    }

    #[test]
    fn refuses_unverifiable_or_foreign_downloads() {
        assert!(pick(&[release("v2.0.0", "SnapClip-v2.0.0-windows-x64.exe", "")], "1.5.1").is_err());
        assert!(pick(&[windows("v2.0.0").replace("github.com/Evan1u", "example.com/x")], "1.5.1").is_err());
        assert!(newer(b"{\"message\":\"rate limited\"}", "1.5.1").is_err());
        assert!(newer(b"<html>", "1.5.1").is_err());
    }
}
