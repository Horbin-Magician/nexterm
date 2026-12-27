//! Stable releases only. The caller can choose a directory but never an
//! origin, redirect policy, tag, filename or expected checksum.
mod catalog;
mod download;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result, bail, ensure};
pub use catalog::Release;
pub use download::Package;
use reqwest::{Client, Response, StatusCode, Url, header, redirect};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/Horbin-Magician/nexterm/releases/latest";
pub const RELEASES: &str = "https://github.com/Horbin-Magician/nexterm/releases";
const MAX_METADATA: u64 = 1024 * 1024;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub automatic: bool,
    pub checked: u64,
    pub later: u64,
}
impl crate::settings::Settings for Options {
    const FILE: &'static str = "updates.toml";
    fn validate(&self) -> Result<()> {
        Ok(())
    }
}
impl Options {
    pub fn due(&self, now: u64) -> bool {
        self.automatic && now >= self.later && now.saturating_sub(self.checked) >= 86400
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        write!(text, "{b:02x}").unwrap();
    }
    text
}

fn client() -> Result<Client> {
    Client::builder()
        .https_only(true)
        .user_agent(concat!("Nexterm/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .read_timeout(Duration::from_secs(20))
        .redirect(redirect::Policy::none())
        .build()
        .map_err(|_| anyhow::anyhow!(i18n::t("无法初始化 HTTPS 客户端")))
}

/// Strict allowlist for GitHub's release download redirect. Never follow
/// cross-origin redirects from the API or forward a credential to a CDN.
fn cdn(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port_or_known_default() == Some(443)
        && url.fragment().is_none()
        && matches!(
            url.host_str(),
            Some(
                "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
                    | "github-releases.githubusercontent.com"
            )
        )
}

async fn asset_response(client: &Client, asset: &catalog::Asset) -> Result<Response> {
    // This exact string was matched against the fixed owner, repo and tag.
    let mut url = Url::parse(&asset.browser_download_url)?;
    for _ in 0..4 {
        let response = client
            .get(url)
            .timeout(Duration::from_secs(300))
            .send()
            .await
            .map_err(|_| anyhow::anyhow!(i18n::t("下载中断，请检查网络后重试")))?;
        if response.status() == StatusCode::OK {
            ensure!(
                response.content_length().is_none_or(|n| n == asset.size),
                i18n::t("下载大小与发布记录不一致")
            );
            return Ok(response);
        }
        ensure!(
            response.status().is_redirection(),
            i18n::t("下载服务暂不可用")
        );
        url = response
            .headers()
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| Url::parse(s).ok())
            .filter(cdn)
            .context(i18n::t("已拒绝不受信任的下载来源"))?;
    }
    bail!(i18n::t("下载重定向过多"))
}

async fn bounded(mut response: Response, limit: u64) -> Result<Vec<u8>> {
    ensure!(
        response.content_length().is_none_or(|n| n <= limit),
        i18n::t("更新信息超过大小限制")
    );
    let mut buf = Vec::new();
    while let Some(bytes) = response
        .chunk()
        .await
        .map_err(|_| anyhow::anyhow!(i18n::t("读取更新信息中断")))?
    {
        ensure!(
            buf.len() + bytes.len() <= limit as usize,
            i18n::t("更新信息超过大小限制")
        );
        buf.extend_from_slice(&bytes);
    }
    Ok(buf)
}

pub async fn check() -> Result<Option<Release>> {
    use crate::recovery::{Code, record};
    record(Code::UpdateCheck);
    let result = async {
        let response = client()?
            .get(LATEST)
            .header(header::ACCEPT, "application/vnd.github+json")
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|_| anyhow::anyhow!(i18n::t("无法连接 GitHub Releases，请检查网络")))?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        ensure!(
            response.status() == StatusCode::OK,
            i18n::t("更新服务暂不可用，请稍后重试")
        );
        let raw = bounded(response, MAX_METADATA).await?;
        Ok(Some(catalog::parse(&raw)?))
    }
    .await;
    if result.is_err() {
        record(Code::UpdateFailure)
    }
    result
}
