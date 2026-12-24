use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[cfg(windows)]
use std::process::Stdio;

use anyhow::{Context, Result, bail};
use cccc_core::HomeLayout;

use crate::args::{ReleaseChannelArg, UpdateArgs};

#[path = "update_check.rs"]
mod check;
#[path = "update_running.rs"]
mod running;

#[cfg(test)]
pub(crate) use check::Installation;
pub(crate) use check::{CheckOutcome, Latest, Status, pip_command};

const RELEASE_REPOSITORY: &str = "ChesterRa/cccc";
const RELEASE_INDEX_URL: &str = "https://chesterra.github.io/cccc/releases.json";
const RELEASE_INDEX_MAX_BYTES: usize = 16 * 1024;

#[cfg(test)]
#[path = "update_release_tests.rs"]
mod release_tests;

#[cfg(not(windows))]
const UNIX_INSTALLER_URL: &str = "https://chesterra.github.io/cccc/install.sh";
#[cfg(windows)]
const WINDOWS_INSTALLER_URL: &str = "https://chesterra.github.io/cccc/install.ps1";
const INSTALL_MARKER: &str = ".cccc-standalone";
const INSTALL_MARKER_VERSION: &str = "standalone-v1";
const PIP_INSTALL_MARKER_VERSION: &str = "pip-v1";
#[cfg(any(windows, test))]
const WINDOWS_INSTALL_COMMAND: &str = concat!(
    "Wait-Process -Id $env:CCCC_UPDATE_PARENT_PID -ErrorAction SilentlyContinue; ",
    "[Net.ServicePointManager]::SecurityProtocol = ",
    "[Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; ",
    "Invoke-RestMethod -Uri $env:CCCC_INSTALLER_URL | Invoke-Expression",
);

pub async fn run(home: &HomeLayout, args: UpdateArgs) -> Result<()> {
    let executable = std::env::current_exe().context("could not resolve the CCCC executable")?;
    let channel = effective_channel(args.channel);

    if args.check {
        return check::report(
            &mut std::io::stdout(),
            &executable,
            crate::PRODUCT_VERSION,
            &args,
            latest_channel_version(channel),
        )
        .await;
    }

    let install_dir = standalone_install_dir(&executable, args.channel)?;
    let version = latest_channel_version(channel).await?;
    if !should_install(crate::PRODUCT_VERSION, &version, args.channel)? {
        println!(
            "CCCC {} is already current on the {} channel.",
            crate::PRODUCT_VERSION,
            channel_name(channel)
        );
        return Ok(());
    }
    if running::update(home, &install_dir, &version, &args).await? {
        return Ok(());
    }
    run_installer(&install_dir, &executable, Some(&version))
}

/// The running program's installation facts, read locally.
pub(crate) fn running_installation() -> Result<check::Installation> {
    let executable = std::env::current_exe().context("could not resolve the CCCC executable")?;
    check::installation(&executable, None)
}

/// One check of the running program, the same one `cccc update --check` makes.
pub(crate) async fn check_running_program() -> Result<CheckOutcome> {
    let executable = std::env::current_exe().context("could not resolve the CCCC executable")?;
    let channel = effective_channel(None);
    check::check(
        &executable,
        crate::PRODUCT_VERSION,
        None,
        false,
        latest_channel_version(channel),
    )
    .await
}

fn effective_channel(requested: Option<ReleaseChannelArg>) -> ReleaseChannelArg {
    requested.unwrap_or_else(|| {
        if crate::PRODUCT_VERSION.contains('-') {
            ReleaseChannelArg::Rc
        } else {
            ReleaseChannelArg::Stable
        }
    })
}

pub(crate) const fn channel_name(channel: ReleaseChannelArg) -> &'static str {
    match channel {
        ReleaseChannelArg::Stable => "stable",
        ReleaseChannelArg::Rc => "rc",
    }
}

async fn latest_channel_version(channel: ReleaseChannelArg) -> Result<String> {
    let repository =
        std::env::var("CCCC_GITHUB_REPOSITORY").unwrap_or_else(|_| RELEASE_REPOSITORY.into());
    if repository.split('/').count() != 2
        || repository.split('/').any(str::is_empty)
        || repository.bytes().any(|byte| {
            !(byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'/'))
        })
    {
        bail!("CCCC_GITHUB_REPOSITORY must use the owner/repository form");
    }
    let index_url = std::env::var("CCCC_RELEASE_INDEX_URL").ok();
    let url = release_index_url(&repository, index_url.as_deref())?;
    fetch_channel_version(&release_index_client()?, &url, &repository, channel)
        .await?
        .with_context(|| {
            format!(
                "no complete CCCC {} release is published in the index",
                channel_name(channel)
            )
        })
}

fn release_index_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}

/// Whether the release workflow built this program. Any other build is a
/// source build, whatever its version says.
pub(crate) fn is_release_build() -> bool {
    option_env!("CCCC_RELEASE_ARTIFACT") == Some("1")
}

/// The command users run to install the published release. Its installer never
/// replaces a program that another installation owns.
pub(crate) const INSTALL_COMMAND: &str = if cfg!(windows) {
    "powershell.exe -NoProfile -ExecutionPolicy Bypass -Command \"[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12; Invoke-RestMethod 'https://chesterra.github.io/cccc/install.ps1' | Invoke-Expression\""
} else {
    "curl -fsSL https://chesterra.github.io/cccc/install.sh | sh"
};

pub(crate) fn uses_official_release_source() -> bool {
    official_release_source(|variable| std::env::var_os(variable))
}

fn official_release_source(read: impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
    let matches = |variable, expected| read(variable).is_none_or(|value| value == expected);
    matches("CCCC_GITHUB_REPOSITORY", RELEASE_REPOSITORY)
        && matches("CCCC_RELEASE_INDEX_URL", RELEASE_INDEX_URL)
        && matches(
            "CCCC_RELEASE_BASE_URL",
            "https://github.com/ChesterRa/cccc/releases",
        )
        && matches("CCCC_RELEASE_TAG_PREFIX", "v")
}

/// A scheduled check only reads the official index. An empty RC channel is a valid answer.
pub(crate) async fn check_official_release(channel: ReleaseChannelArg) -> Result<Option<String>> {
    let url = release_index_url(RELEASE_REPOSITORY, None)?;
    fetch_channel_version(&release_index_client()?, &url, RELEASE_REPOSITORY, channel).await
}

pub(crate) fn is_newer_release(current: &str, latest: &str) -> bool {
    matches!(
        (release_version(current), release_version(latest)),
        (Ok(current), Ok(latest)) if latest.cmp_precedence(&current).is_gt()
    )
}

fn release_index_url(repository: &str, configured: Option<&str>) -> Result<reqwest::Url> {
    let url = match configured {
        Some(value) => value,
        None if repository.eq_ignore_ascii_case(RELEASE_REPOSITORY) => RELEASE_INDEX_URL,
        None => bail!(
            "set CCCC_RELEASE_INDEX_URL to the fork's HTTPS release index when using CCCC_GITHUB_REPOSITORY"
        ),
    };
    let url = reqwest::Url::parse(url).context("invalid CCCC_RELEASE_INDEX_URL")?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        bail!("CCCC_RELEASE_INDEX_URL must be HTTPS without embedded credentials or a fragment");
    }
    Ok(url)
}

async fn fetch_channel_version(
    client: &reqwest::Client,
    url: &reqwest::Url,
    repository: &str,
    channel: ReleaseChannelArg,
) -> Result<Option<String>> {
    let mut response = client
        .get(url.clone())
        .header(reqwest::header::USER_AGENT, "cccc-standalone-updater")
        .header(reqwest::header::ACCEPT, "application/json")
        .header(reqwest::header::CACHE_CONTROL, "no-cache")
        .send()
        .await
        .context(
            "could not fetch the published CCCC release index; the installation was not changed",
        )?
        .error_for_status()
        .context(
            "the CCCC release index is unavailable; retry after Pages publication completes",
        )?;
    if !response.status().is_success() {
        bail!("the CCCC release index returned an unexpected redirect");
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .context("could not read the CCCC release index")?
    {
        if chunk.len() > RELEASE_INDEX_MAX_BYTES - bytes.len() {
            bail!("the CCCC release index exceeds {RELEASE_INDEX_MAX_BYTES} bytes");
        }
        bytes.extend_from_slice(&chunk);
    }
    let index: serde_json::Value =
        serde_json::from_slice(&bytes).context("invalid CCCC release index JSON")?;
    index_channel_version(&index, repository, channel)
}

fn index_channel_version(
    index: &serde_json::Value,
    repository: &str,
    channel: ReleaseChannelArg,
) -> Result<Option<String>> {
    if index["schema_version"].as_u64() != Some(1) {
        bail!("unsupported CCCC release index schema");
    }
    if !index["repository"]
        .as_str()
        .is_some_and(|value| value.eq_ignore_ascii_case(repository))
    {
        bail!("the CCCC release index belongs to a different repository");
    }
    let version = index["channels"].get(channel_name(channel));
    if channel == ReleaseChannelArg::Rc && version.is_some_and(serde_json::Value::is_null) {
        return Ok(None);
    }
    let version = version
        .and_then(serde_json::Value::as_str)
        .with_context(|| {
            format!(
                "no complete CCCC {} release is published in the index",
                channel_name(channel)
            )
        })?;
    let parsed = release_version(version)?;
    if parsed.pre.is_empty() != (channel == ReleaseChannelArg::Stable) {
        bail!("the CCCC release index mixes stable and prerelease channels");
    }
    Ok(Some(version.to_owned()))
}

fn release_version(value: &str) -> Result<semver::Version> {
    let mut version = semver::Version::parse(value).context("invalid CCCC release version")?;
    for phase in ["alpha", "beta", "rc"] {
        if let Some(number) = version.pre.as_str().strip_prefix(phase)
            && !number.is_empty()
            && number.bytes().all(|byte| byte.is_ascii_digit())
            && (number == "0" || !number.starts_with('0'))
        {
            version.pre = semver::Prerelease::new(&format!("{phase}.{number}"))?;
            break;
        }
    }
    Ok(version)
}

fn should_install(
    current: &str,
    target: &str,
    requested_channel: Option<ReleaseChannelArg>,
) -> Result<bool> {
    let current = release_version(current)?;
    let target = release_version(target)?;
    let explicit_switch = requested_channel
        .is_some_and(|channel| (channel == ReleaseChannelArg::Stable) != current.pre.is_empty());
    match target.cmp_precedence(&current) {
        std::cmp::Ordering::Less if !explicit_switch => bail!(
            "published version {target} is older than installed {current}; refusing a downgrade (the release index may be stale)"
        ),
        std::cmp::Ordering::Equal => Ok(false),
        _ => Ok(true),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InstallationOwner {
    Standalone,
    Pip,
    Unmanaged,
    Unrecognized,
}

fn installation_owner(executable: &Path) -> Result<InstallationOwner> {
    let install_dir = executable
        .parent()
        .context("CCCC executable has no parent directory")?;
    let marker = install_dir.join(INSTALL_MARKER);
    match std::fs::read_to_string(&marker) {
        Ok(value) if value.trim() == INSTALL_MARKER_VERSION => Ok(InstallationOwner::Standalone),
        Ok(value) if value.trim() == PIP_INSTALL_MARKER_VERSION => Ok(InstallationOwner::Pip),
        Ok(_) => Ok(InstallationOwner::Unrecognized),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(InstallationOwner::Unmanaged)
        }
        Err(error) => Err(error).context(format!("could not read {}", marker.display())),
    }
}

/// What `cccc update` says about a pip-owned executable: the same "stop CCCC
/// first" as the check, the Web and the terminal panel, and the check for this
/// channel to name the exact pip command, rather than a command guessed before
/// the release lookup.
fn pip_refusal(channel: ReleaseChannelArg) -> String {
    format!(
        "this CCCC executable is managed by pip; stop CCCC first, then run `cccc update --check --channel {}` for the exact pip command to run in the Python environment that installed it",
        channel_name(channel)
    )
}

/// The standalone installation a release replaces. Any other owner is refused;
/// a pip refusal names the check for the requested channel, or for the
/// installed release family when none was requested.
pub(crate) fn standalone_install_dir(
    executable: &Path,
    requested_channel: Option<ReleaseChannelArg>,
) -> Result<PathBuf> {
    match installation_owner(executable)? {
        InstallationOwner::Standalone => {}
        InstallationOwner::Pip => bail!("{}", pip_refusal(effective_channel(requested_channel))),
        InstallationOwner::Unrecognized => bail!(
            "this Rust executable is managed by another installation or has an unrecognized owner; update it through that installer"
        ),
        InstallationOwner::Unmanaged => bail!(
            "this CCCC executable is not an owned standalone installation; update it through its package manager (for pip: python -m pip install --upgrade \"cccc-pair>=0.4.36\")"
        ),
    }
    Ok(executable
        .parent()
        .context("CCCC executable has no parent directory")?
        .to_path_buf())
}

#[cfg(not(windows))]
#[expect(
    clippy::disallowed_methods,
    reason = "The foreground installer inherits the user's terminal"
)]
fn run_installer(install_dir: &Path, executable: &Path, version: Option<&str>) -> Result<()> {
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg("curl -fsSL \"$CCCC_INSTALLER_URL\" | sh")
        .env("CCCC_INSTALLER_URL", UNIX_INSTALLER_URL)
        .env("CCCC_INSTALL_DIR", install_dir)
        .env("CCCC_TRUSTED_EXISTING_CLI", executable);
    if let Some(version) = version {
        command.env("CCCC_VERSION", version);
    }
    let status = command
        .status()
        .context("could not start the CCCC installer")?;
    if !status.success() {
        bail!("CCCC installer exited with {status}");
    }
    Ok(())
}

#[cfg(windows)]
#[expect(
    clippy::disallowed_methods,
    reason = "The updater preserves progress output in the user's terminal"
)]
fn run_installer(install_dir: &Path, executable: &Path, version: Option<&str>) -> Result<()> {
    let mut command = Command::new("powershell.exe");
    command
        .args([
            "-NoLogo",
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            WINDOWS_INSTALL_COMMAND,
        ])
        .env("CCCC_UPDATE_PARENT_PID", std::process::id().to_string())
        .env("CCCC_INSTALLER_URL", WINDOWS_INSTALLER_URL)
        .env("CCCC_INSTALL_DIR", install_dir)
        .env("CCCC_TRUSTED_EXISTING_CLI", executable)
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    if let Some(version) = version {
        command.env("CCCC_VERSION", version);
    }
    let child = command
        .spawn()
        .context("could not start the CCCC updater")?;
    println!("Started CCCC updater (process {}).", child.id());
    Ok(())
}

#[cfg(not(windows))]
fn installer_url() -> &'static str {
    UNIX_INSTALLER_URL
}

#[cfg(windows)]
fn installer_url() -> &'static str {
    WINDOWS_INSTALLER_URL
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_self_update_requires_the_complete_ownership_marker() {
        let temp = tempfile::tempdir().expect("tempdir");
        let executable = temp
            .path()
            .join(if cfg!(windows) { "cccc.exe" } else { "cccc" });
        std::fs::write(&executable, b"binary").expect("binary");
        let missing = standalone_install_dir(&executable, None).expect_err("missing marker");
        assert!(
            missing
                .to_string()
                .contains("python -m pip install --upgrade \"cccc-pair>=0.4.36\"")
        );

        std::fs::write(temp.path().join(INSTALL_MARKER), b"foreign-v1\n").expect("foreign marker");
        assert!(standalone_install_dir(&executable, None).is_err());

        std::fs::write(
            temp.path().join(INSTALL_MARKER),
            format!("{INSTALL_MARKER_VERSION}\n"),
        )
        .expect("marker");
        assert_eq!(
            standalone_install_dir(&executable, None).expect("standalone install"),
            temp.path()
        );

        std::fs::write(temp.path().join(INSTALL_MARKER), b"pip-v1\n").expect("pip marker");
        let pip_owned = standalone_install_dir(&executable, Some(ReleaseChannelArg::Rc))
            .expect_err("pip ownership must override a stale standalone marker");
        assert!(pip_owned.to_string().contains("managed by pip"));
        // The refusal follows the channel `cccc update` was asked for.
        assert!(
            pip_owned
                .to_string()
                .contains("cccc update --check --channel rc"),
            "{pip_owned}"
        );
    }

    #[test]
    fn pip_refusal_says_stop_first_and_names_the_check_for_its_channel() {
        for (channel, name) in [
            (ReleaseChannelArg::Stable, "stable"),
            (ReleaseChannelArg::Rc, "rc"),
        ] {
            let text = pip_refusal(channel);
            assert!(text.contains("managed by pip"), "{text}");
            assert!(text.contains("stop CCCC first"), "{text}");
            assert!(
                text.contains(&format!("cccc update --check --channel {name}")),
                "{text}"
            );
            // Only the check knows the release; no pip command is guessed here.
            assert!(!text.contains("pip install"), "{text}");
        }
    }

    #[test]
    fn update_channel_defaults_to_the_installed_release_family() {
        assert_eq!(
            effective_channel(None),
            if crate::PRODUCT_VERSION.contains('-') {
                ReleaseChannelArg::Rc
            } else {
                ReleaseChannelArg::Stable
            }
        );
        assert_eq!(
            effective_channel(Some(ReleaseChannelArg::Stable)),
            ReleaseChannelArg::Stable
        );
    }

    #[test]
    fn validates_release_versions_before_passing_them_to_the_installer() {
        assert!(release_version("0.4.34-rc2").is_ok());
        assert!(release_version("1.2.3").is_ok());
        assert!(release_version("latest").is_err());
        assert!(release_version("1.2.3/../../escape").is_err());
    }

    #[test]
    fn windows_updater_enables_tls_before_downloading_the_installer() {
        let tls = WINDOWS_INSTALL_COMMAND
            .find("[Net.SecurityProtocolType]::Tls12")
            .expect("Windows updater TLS bootstrap");
        let download = WINDOWS_INSTALL_COMMAND
            .find("Invoke-RestMethod")
            .expect("Windows updater download");
        assert!(tls < download);
    }

    #[test]
    fn release_selection_keeps_stable_and_prerelease_channels_separate() {
        let index = serde_json::json!({
            "schema_version":1,"repository":"ChesterRa/cccc",
            "channels":{"stable":"1.2.3","rc":"1.3.0-rc2"}
        });
        assert_eq!(
            index_channel_version(&index, "ChesterRa/cccc", ReleaseChannelArg::Stable)
                .expect("stable")
                .as_deref(),
            Some("1.2.3")
        );
        assert_eq!(
            index_channel_version(&index, "ChesterRa/cccc", ReleaseChannelArg::Rc)
                .expect("rc")
                .as_deref(),
            Some("1.3.0-rc2")
        );
    }
}
