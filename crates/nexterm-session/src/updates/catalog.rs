use super::*;
use semver::Version;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Clone, Deserialize)]
pub(super) struct Asset {
    pub name: String,
    pub state: String,
    pub browser_download_url: String,
    pub size: u64,
    pub digest: Option<String>,
}

impl Asset {
    pub fn sha(&self) -> Result<&str> {
        self.digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            .filter(|s| {
                s.len() == 64
                    && s.bytes()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            })
            .context(i18n::t("缺少 GitHub 提供的 SHA-256 校验值"))
    }
    pub fn verify(&self, bytes: &[u8]) -> Result<()> {
        ensure!(
            bytes.len() as u64 == self.size && hex(&Sha256::digest(bytes)) == self.sha()?,
            i18n::t("发布清单校验失败")
        );
        Ok(())
    }
}

#[derive(Deserialize)]
struct Metadata {
    tag_name: String,
    html_url: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Manifest {
    name: String,
    version: String,
    platform: String,
    commit: String,
    files: BTreeMap<String, Entry>,
}
#[derive(Deserialize)]
struct Entry {
    size: u64,
    sha256: String,
}

pub(super) fn platform() -> Result<(&'static str, &'static str)> {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Ok(("windows-x64", "msi"))
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Ok(("macos-arm64", "dmg"))
    } else {
        bail!(i18n::t("当前平台没有可用的安装包"))
    }
}

#[derive(Clone)]
pub struct Release {
    version: Version,
    notes: String,
    page: String,
    pub(super) sums: Asset,
    pub(super) manifest: Asset,
    pub(super) installer: Asset,
}
impl Release {
    pub fn version(&self) -> String {
        self.version.to_string()
    }
    pub fn newer(&self) -> bool {
        Version::parse(env!("CARGO_PKG_VERSION")).is_ok_and(|v| self.version > v)
    }
    pub fn notes(&self) -> &str {
        &self.notes
    }
    pub fn page(&self) -> &str {
        &self.page
    }
    pub fn filename(&self) -> &str {
        &self.installer.name
    }
    pub fn size(&self) -> u64 {
        self.installer.size
    }
    pub fn sha256(&self) -> &str {
        self.installer.sha().expect("checked by parse")
    }
    pub(super) fn validate(&self, checksums: &[u8], data: &[u8]) -> Result<()> {
        self.sums.verify(checksums)?;
        self.manifest.verify(data)?;
        let mut seen = BTreeMap::new();
        for line in std::str::from_utf8(checksums)
            .context(i18n::t("校验文件不是 UTF-8"))?
            .lines()
        {
            let (sha, file) = line.split_once("  ").context(i18n::t("无法读取校验文件"))?;
            ensure!(
                seen.insert(file, sha).is_none(),
                i18n::t("校验文件有重复条目")
            );
        }
        for asset in [&self.installer, &self.manifest] {
            ensure!(
                seen.get(asset.name.as_str()).copied() == Some(asset.sha()?),
                i18n::t("校验清单与 GitHub 的摘要不符")
            );
        }
        let m: Manifest = serde_json::from_slice(data).context(i18n::t("平台清单无效"))?;
        let entry = m
            .files
            .get(self.filename())
            .context(i18n::t("找不到安装包记录"))?;
        ensure!(
            m.name == "Nexterm"
                && m.version == self.version()
                && m.platform == platform()?.0
                && m.commit.len() == 40
                && m.commit.bytes().all(|b| b.is_ascii_hexdigit())
                && entry.size == self.size()
                && entry.sha256 == self.sha256(),
            i18n::t("安装包与版本记录不符")
        );
        Ok(())
    }
}

pub(super) fn parse(data: &[u8]) -> Result<Release> {
    let meta: Metadata =
        serde_json::from_slice(data).map_err(|_| anyhow::anyhow!(i18n::t("无法解析发布信息")))?;
    let tag = &meta.tag_name;
    let version = Version::parse(tag.strip_prefix('v').context(i18n::t("发布标签无效"))?)
        .context(i18n::t("版本号无效"))?;
    ensure!(
        !meta.draft
            && !meta.prerelease
            && version.pre.is_empty()
            && version.build.is_empty()
            && version.major < 256
            && version.minor < 256
            && version.patch <= 65535
            && meta.html_url == format!("{RELEASES}/tag/{tag}"),
        i18n::t("受信任的稳定版本信息不完整")
    );
    let (target, ext) = platform()?;
    let base = format!("Nexterm-{version}-{target}");
    let get = |name: &str, limit: u64| -> Result<Asset> {
        let mut assets = meta.assets.iter().filter(|a| a.name == name);
        let a = assets.next().context(i18n::t("发布缺少当前平台的文件"))?;
        ensure!(
            assets.next().is_none()
                && a.state == "uploaded"
                && (1..=limit).contains(&a.size)
                && a.browser_download_url == format!("{RELEASES}/download/{tag}/{name}"),
            i18n::t("已拒绝不完整或来源异常的发布文件")
        );
        a.sha()?;
        Ok(a.clone())
    };
    Ok(Release {
        sums: get("SHA256SUMS", 65536)?,
        manifest: get(&format!("{base}.json"), 65536)?,
        installer: get(&format!("{base}.{ext}"), 512 * 1024 * 1024)?,
        version,
        page: meta.html_url,
        // Plain text only. No remote HTML, escape codes or clickable links.
        notes: meta
            .body
            .unwrap_or_default()
            .chars()
            .filter(|c| {
                *c == '\n'
                    || !(c.is_control()
                        || matches!(*c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
            })
            .take(8192)
            .collect(),
    })
}
