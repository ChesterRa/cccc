use std::time::Duration;

use anyhow::{Context, Result, bail};
use cccc_core::upgrade::{
    GitHubRelease, SHA256SUMS_ASSET_NAME, extract_binary_from_archive, platform_asset_name,
    select_release, verify_bytes_against_sha256sums,
};

pub const DEFAULT_GITHUB_API_BASE: &str = "https://api.github.com";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedRelease {
    pub tag_name: String,
    pub version: String,
    pub asset_name: String,
    pub asset_sha256: String,
    pub binary_bytes: Vec<u8>,
    pub html_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseCandidate {
    pub tag_name: String,
    pub version: String,
    pub asset_name: String,
    pub prerelease: bool,
    pub html_url: Option<String>,
}

pub trait ReleaseFetcher: Send + Sync {
    fn fetch_releases(&self, repo: &str) -> Result<Vec<GitHubRelease>>;
    fn download_bytes(&self, url: &str) -> Result<Vec<u8>>;
}

pub struct HttpReleaseFetcher {
    api_base_url: String,
    client: reqwest::blocking::Client,
}

impl HttpReleaseFetcher {
    pub fn new() -> Result<Self> {
        Self::with_api_base(DEFAULT_GITHUB_API_BASE)
    }

    pub fn with_api_base(api_base_url: impl Into<String>) -> Result<Self> {
        let client = reqwest::blocking::Client::builder()
            .user_agent(format!("cccc-upgrade/{}", crate::PRODUCT_VERSION))
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(120))
            .build()
            .context("failed to build HTTP client for release fetcher")?;
        Ok(Self {
            api_base_url: api_base_url.into().trim_end_matches('/').to_owned(),
            client,
        })
    }
}

impl ReleaseFetcher for HttpReleaseFetcher {
    fn fetch_releases(&self, repo: &str) -> Result<Vec<GitHubRelease>> {
        let url = format!("{}/repos/{}/releases", self.api_base_url, repo.trim());
        let response = self
            .client
            .get(&url)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send()
            .with_context(|| format!("failed to fetch releases from {url}"))?;
        let status = response.status();
        if !status.is_success() {
            bail!("GitHub releases request {url} returned HTTP {status}");
        }
        response
            .json::<Vec<GitHubRelease>>()
            .with_context(|| format!("failed to parse GitHub releases JSON from {url}"))
    }

    fn download_bytes(&self, url: &str) -> Result<Vec<u8>> {
        let response = self
            .client
            .get(url)
            .send()
            .with_context(|| format!("failed to download release asset from {url}"))?;
        let status = response.status();
        if !status.is_success() {
            bail!("asset download {url} returned HTTP {status}");
        }
        let bytes = response
            .bytes()
            .with_context(|| format!("failed to read response body from {url}"))?;
        Ok(bytes.to_vec())
    }
}

/// Orders a live version against a candidate release version. Both sides
/// must parse as semver (a single leading `v`/`V` is tolerated); returns
/// `candidate.cmp(live)` so `Less` means the candidate is a downgrade.
pub fn compare_versions(live_version: &str, candidate_version: &str) -> Result<std::cmp::Ordering> {
    let parse = |raw: &str, label: &str| -> Result<semver::Version> {
        let trimmed = raw
            .trim()
            .strip_prefix('v')
            .or_else(|| raw.trim().strip_prefix('V'))
            .unwrap_or(raw.trim());
        semver::Version::parse(trimmed).with_context(|| format!("invalid {label} semver `{raw}`"))
    };
    let live = parse(live_version, "live")?;
    let candidate = parse(candidate_version, "target")?;
    Ok(candidate.cmp(&live))
}

/// Resolves the newest matching release and expected platform asset name
/// without downloading the binary archive.
pub fn check_release(
    fetcher: &dyn ReleaseFetcher,
    repo: &str,
    channel: &str,
    requested_tag: Option<&str>,
    os: &str,
    arch: &str,
) -> Result<ReleaseCandidate> {
    let releases = fetcher.fetch_releases(repo)?;
    let selected = select_release(&releases, channel, requested_tag)?;
    let version = selected.normalized_version().to_owned();
    let asset_name = platform_asset_name(&selected.tag_name, os, arch)?;
    // Never report "available" for a release that cannot actually serve
    // this platform: both the sums and the platform archive must exist.
    if selected.find_asset(SHA256SUMS_ASSET_NAME).is_none() {
        bail!(
            "release {} is missing required `{}` asset",
            selected.tag_name,
            SHA256SUMS_ASSET_NAME
        );
    }
    if selected.find_asset(&asset_name).is_none() {
        bail!(
            "release {} does not contain expected platform asset `{}`",
            selected.tag_name,
            asset_name
        );
    }
    Ok(ReleaseCandidate {
        tag_name: selected.tag_name.clone(),
        version,
        asset_name,
        prerelease: selected.prerelease,
        html_url: selected.html_url.clone(),
    })
}

/// Fetches release metadata, downloads `SHA256SUMS` and the platform archive,
/// verifies the archive bytes against `SHA256SUMS` BEFORE extracting or
/// touching disk (failing closed on missing sum or mismatch), and returns the
/// extracted binary bytes and metadata.
pub fn fetch_and_verify_release(
    fetcher: &dyn ReleaseFetcher,
    repo: &str,
    channel: &str,
    requested_tag: Option<&str>,
    os: &str,
    arch: &str,
) -> Result<VerifiedRelease> {
    let releases = fetcher.fetch_releases(repo)?;
    let selected = select_release(&releases, channel, requested_tag)?;
    let version = selected.normalized_version().to_owned();
    let asset_name = platform_asset_name(&selected.tag_name, os, arch)?;

    let sums_asset = selected.find_asset(SHA256SUMS_ASSET_NAME).ok_or_else(|| {
        anyhow::anyhow!(
            "release {} is missing required `{}` asset",
            selected.tag_name,
            SHA256SUMS_ASSET_NAME
        )
    })?;
    let archive_asset = selected.find_asset(&asset_name).ok_or_else(|| {
        anyhow::anyhow!(
            "release {} does not contain expected platform asset `{}`",
            selected.tag_name,
            asset_name
        )
    })?;

    let sums_bytes = fetcher.download_bytes(&sums_asset.browser_download_url)?;
    let sums_text = String::from_utf8(sums_bytes).context("SHA256SUMS asset is not valid UTF-8")?;

    let archive_bytes = fetcher.download_bytes(&archive_asset.browser_download_url)?;

    // Fail closed BEFORE extracting or touching disk.
    let asset_sha256 = verify_bytes_against_sha256sums(&asset_name, &archive_bytes, &sums_text)?;
    let binary_bytes = extract_binary_from_archive(&asset_name, &archive_bytes)?;

    Ok(VerifiedRelease {
        tag_name: selected.tag_name.clone(),
        version,
        asset_name,
        asset_sha256,
        binary_bytes,
        html_url: selected.html_url.clone(),
    })
}
