//! Detección de actualizaciones desde GitHub Releases.
//!
//! Usa `curl` en lugar de arrastrar un stack TLS al núcleo: el proyecto ya
//! depende de curl para el instalador y la API pública de GitHub no requiere
//! token. No descarga ni instala nada por sí solo.

use std::path::{Path, PathBuf};
use std::process::Command;

use semver::Version;
use serde::{Deserialize, Serialize};

const RELEASES_URL: &str = "https://api.github.com/repos/Omegaiso/models-apk/releases?per_page=20";

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("no se pudo ejecutar curl: {0}")]
    Curl(String),
    #[error("GitHub respondió con error: {0}")]
    Http(String),
    #[error("respuesta de GitHub inválida: {0}")]
    Json(String),
    #[error("versión inválida: {0}")]
    Version(String),
    #[error("no hay releases publicadas")]
    NoReleases,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateAsset {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub content_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub tag: String,
    pub available: bool,
    pub prerelease: bool,
    pub html_url: String,
    pub published_at: Option<String>,
    pub notes: String,
    pub assets: Vec<UpdateAsset>,
    pub checked_at: i64,
}

impl UpdateInfo {
    /// Asset `.deb` para amd64, si existe.
    pub fn deb_asset(&self) -> Option<&UpdateAsset> {
        self.assets.iter().find(|asset| {
            asset.name.ends_with(".deb")
                && (asset.name.contains("amd64") || asset.name.contains("x86_64"))
        })
    }

    /// Tarball portable x86_64, si existe.
    pub fn tarball_asset(&self) -> Option<&UpdateAsset> {
        self.assets
            .iter()
            .find(|asset| asset.name.ends_with(".tar.gz") && asset.name.contains("x86_64"))
    }
}

/// Consulta las releases públicas y devuelve la más nueva compatible con el
/// canal actual: si `current` es estable se ignoran prereleases; si es una
/// prerelease se incluyen.
pub fn check_for_update(current: &str) -> Result<UpdateInfo, UpdateError> {
    let current_version = Version::parse(current)
        .map_err(|error| UpdateError::Version(format!("{current}: {error}")))?;
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--retry",
            "2",
            "--retry-delay",
            "1",
            "--max-time",
            "15",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            &format!("User-Agent: models-apk/{current}"),
            RELEASES_URL,
        ])
        .output()
        .map_err(|error| UpdateError::Curl(error.to_string()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(UpdateError::Http(stderr.trim().to_string()));
    }
    let body = String::from_utf8_lossy(&output.stdout);
    parse_releases(&body, &current_version)
}

fn parse_releases(body: &str, current: &Version) -> Result<UpdateInfo, UpdateError> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|error| UpdateError::Json(error.to_string()))?;
    let releases = value
        .as_array()
        .ok_or_else(|| UpdateError::Json("se esperaba un array de releases".to_string()))?;

    let allow_prerelease = !current.pre.is_empty();
    let mut best: Option<(Version, &serde_json::Value)> = None;
    for release in releases {
        if release["draft"].as_bool().unwrap_or(false) {
            continue;
        }
        if release["prerelease"].as_bool().unwrap_or(false) && !allow_prerelease {
            continue;
        }
        let Some(tag) = release["tag_name"].as_str() else {
            continue;
        };
        let Ok(version) = Version::parse(tag.trim_start_matches('v')) else {
            continue;
        };
        if best
            .as_ref()
            .is_none_or(|(best_version, _)| version > *best_version)
        {
            best = Some((version, release));
        }
    }

    let Some((latest, release)) = best else {
        return Err(UpdateError::NoReleases);
    };
    let assets = release["assets"]
        .as_array()
        .map(|assets| {
            assets
                .iter()
                .filter_map(|asset| {
                    Some(UpdateAsset {
                        name: asset["name"].as_str()?.to_string(),
                        url: asset["browser_download_url"].as_str()?.to_string(),
                        size: asset["size"].as_u64().unwrap_or(0),
                        content_type: asset["content_type"].as_str().map(str::to_string),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    Ok(UpdateInfo {
        current: current.to_string(),
        latest: latest.to_string(),
        tag: release["tag_name"].as_str().unwrap_or("").to_string(),
        available: latest > *current,
        prerelease: release["prerelease"].as_bool().unwrap_or(false),
        html_url: release["html_url"].as_str().unwrap_or("").to_string(),
        published_at: release["published_at"].as_str().map(str::to_string),
        notes: release["body"].as_str().unwrap_or("").to_string(),
        assets,
        checked_at: crate::now_unix(),
    })
}

/// Descarga un asset a `dest`; crea el directorio padre.
pub fn download_asset(asset: &UpdateAsset, dest: &Path) -> Result<PathBuf, UpdateError> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|error| UpdateError::Curl(error.to_string()))?;
    }
    let output = Command::new("curl")
        .args(["-fL", "--retry", "2", "--max-time", "120", "-o"])
        .arg(dest)
        .arg(&asset.url)
        .output()
        .map_err(|error| UpdateError::Curl(error.to_string()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(UpdateError::Http(format!(
            "descarga falló: {}",
            stderr.trim()
        )));
    }
    Ok(dest.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = r#"[
        {
            "tag_name": "v0.2.0-beta.1",
            "draft": false,
            "prerelease": true,
            "html_url": "https://example.test/beta",
            "published_at": "2026-12-01T00:00:00Z",
            "body": "beta",
            "assets": []
        },
        {
            "tag_name": "v0.2.0",
            "draft": false,
            "prerelease": false,
            "html_url": "https://example.test/stable",
            "published_at": "2026-12-01T01:00:00Z",
            "body": "stable",
            "assets": [
                {"name":"models-apk_0.2.0_amd64.deb","browser_download_url":"https://example.test/a.deb","size":123,"content_type":"application/vnd.debian.binary-package"},
                {"name":"models-apk-0.2.0-x86_64-linux.tar.gz","browser_download_url":"https://example.test/a.tar.gz","size":456,"content_type":"application/gzip"}
            ]
        }
    ]"#;

    #[test]
    fn stable_channel_ignores_prereleases() {
        let current = Version::parse("0.1.0").unwrap();
        let info = parse_releases(FIXTURE, &current).unwrap();
        assert_eq!(info.latest, "0.2.0");
        assert!(info.available);
        assert!(!info.prerelease);
        assert!(info.deb_asset().is_some());
        assert!(info.tarball_asset().is_some());
    }

    #[test]
    fn beta_channel_sees_prereleases() {
        let fixture = r#"[{
            "tag_name": "v0.2.0-beta.2",
            "draft": false,
            "prerelease": true,
            "html_url": "https://example.test/beta2",
            "published_at": "2026-12-01T00:00:00Z",
            "body": "beta 2",
            "assets": []
        }]"#;
        let current = Version::parse("0.2.0-beta.1").unwrap();
        let info = parse_releases(fixture, &current).unwrap();
        assert_eq!(info.latest, "0.2.0-beta.2");
        assert!(info.available);
        assert!(info.prerelease);
    }

    #[test]
    fn no_update_when_current_is_latest() {
        let current = Version::parse("0.2.0").unwrap();
        let info = parse_releases(FIXTURE, &current).unwrap();
        assert!(!info.available);
    }

    #[test]
    fn rejects_invalid_payload() {
        let current = Version::parse("0.1.0").unwrap();
        assert!(parse_releases("{}", &current).is_err());
        assert!(parse_releases("[]", &current).is_err());
    }
}
