//! Carpeta compartida host <-> Android.
//!
//! El emulador no expone una carpeta del host por 9p/virtiofs, así que la
//! sincronización se hace con `adb push`/`adb pull`. Se guarda una firma
//! (tamaño + mtime) por lado en SQLite para distinguir qué lado cambió:
//!
//! - si solo cambió el host, se sube;
//! - si solo cambió Android, se baja;
//! - si cambiaron los dos, se conserva la versión de Android como
//!   `archivo.conflict-AAAAMMDD-HHMMSS-guest.ext` y la del host pasa a ser la
//!   versión canónica;
//! - si se borró en el host, se borra en Android; si se borró en Android pero
//!   el host no cambió, se restaura (el host manda en los borrados).
//!
//! `adb push` conserva el mtime del host; `adb pull` no, por eso tras bajar un
//! archivo se vuelve a leer su firma local antes de guardar el estado.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use apkstart_core::{Config, Db, SharedFileState, now_unix};
use serde::{Deserialize, Serialize};

use crate::Adb;
use crate::adb::shell_quote;

/// Estado resumido para la CLI y la UI de ajustes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedStatus {
    pub enabled: bool,
    pub host_dir: PathBuf,
    pub guest_dir: String,
    pub host_files: usize,
    pub guest_files: usize,
    pub last_sync: Option<i64>,
}

/// Resultado de una pasada de sincronización.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SharedSyncReport {
    pub pushed: usize,
    pub pulled: usize,
    pub deleted_host: usize,
    pub deleted_guest: usize,
    pub conflicts: usize,
    pub skipped: usize,
    pub errors: Vec<String>,
}

impl SharedSyncReport {
    pub fn is_clean(&self) -> bool {
        self.errors.is_empty() && self.skipped == 0
    }

    pub fn summary(&self) -> String {
        format!(
            "{} subidos, {} bajados, {} conflictos, {} borrados, {} omitidos",
            self.pushed,
            self.pulled,
            self.conflicts,
            self.deleted_host + self.deleted_guest,
            self.skipped
        )
    }
}

pub struct SharedFolder {
    config: Config,
}

impl SharedFolder {
    pub fn new(config: Config) -> Self {
        Self { config }
    }

    /// Estado de la carpeta. No necesita el runtime encendido: el número de
    /// archivos de Android sale de la última firma persistida.
    pub fn status(&self) -> Result<SharedStatus, String> {
        let host = scan_host(&self.config.shared_dir).map_err(|error| error.to_string())?;
        let db = Db::open(&self.config.db_path()).map_err(|error| error.to_string())?;
        let baseline = db.list_shared_files().map_err(|error| error.to_string())?;
        let last_sync = baseline.iter().map(|file| file.updated_at).max();
        let guest_files = baseline
            .iter()
            .filter(|file| file.guest_size.is_some())
            .count();
        Ok(SharedStatus {
            enabled: self.config.shared_enabled,
            host_dir: self.config.shared_dir.clone(),
            guest_dir: self.config.shared_guest_dir.clone(),
            host_files: host.len(),
            guest_files,
            last_sync,
        })
    }

    /// Sincroniza una vez. Es seguro llamarla repetidamente: solo actúa sobre
    /// archivos cuya firma cambió.
    pub async fn sync(&self, adb: &Adb) -> Result<SharedSyncReport, String> {
        let mut report = SharedSyncReport::default();
        if !self.config.shared_enabled {
            return Ok(report);
        }
        fs::create_dir_all(&self.config.shared_dir).map_err(|error| {
            format!(
                "no se pudo crear {}: {error}",
                self.config.shared_dir.display()
            )
        })?;

        let guest_dir = normalize_guest_dir(&self.config.shared_guest_dir);
        adb.mkdirs(&guest_dir)
            .await
            .map_err(|error| format!("no se pudo crear {guest_dir} en Android: {error}"))?;

        let host = scan_host(&self.config.shared_dir).map_err(|error| error.to_string())?;
        let guest = scan_guest(adb, &guest_dir).await?;
        let max_bytes = self.config.shared_max_mb.saturating_mul(1024 * 1024);
        let db = Db::open(&self.config.db_path()).map_err(|error| error.to_string())?;
        let baseline = db.list_shared_files().map_err(|error| error.to_string())?;
        let mut baseline = baseline
            .into_iter()
            .map(|state| (state.path.clone(), state))
            .collect::<BTreeMap<_, _>>();

        let mut paths = BTreeSet::new();
        paths.extend(host.keys().cloned());
        paths.extend(guest.keys().cloned());
        paths.extend(baseline.keys().cloned());

        for path in paths {
            let host_sig = host.get(&path).copied();
            let guest_sig = guest.get(&path).copied();
            let base = baseline.get(&path);
            match decide(base, host_sig, guest_sig) {
                Action::None => {}
                Action::Record { host, guest } => {
                    let state = state_for(&path, host, guest);
                    if let Err(error) = db.upsert_shared_file(&state) {
                        report.errors.push(format!("{path}: {error}"));
                    } else {
                        baseline.insert(path, state);
                    }
                }
                Action::Push => {
                    let Some(host_sig) = host_sig else {
                        continue;
                    };
                    if too_large(host_sig, max_bytes) {
                        report.skipped += 1;
                        continue;
                    }
                    let local = self.config.shared_dir.join(&path);
                    let remote = remote_path(&guest_dir, &path);
                    match push_file(adb, &local, &remote, &path, host_sig).await {
                        Ok(state) => {
                            if let Err(error) = db.upsert_shared_file(&state) {
                                report.errors.push(format!("{path}: {error}"));
                            } else {
                                baseline.insert(path, state);
                                report.pushed += 1;
                            }
                        }
                        Err(error) => report.errors.push(format!("{path}: {error}")),
                    }
                }
                Action::Pull => {
                    let Some(guest_sig) = guest_sig else {
                        continue;
                    };
                    if too_large(guest_sig, max_bytes) {
                        report.skipped += 1;
                        continue;
                    }
                    let local = self.config.shared_dir.join(&path);
                    let remote = remote_path(&guest_dir, &path);
                    match pull_file(adb, &remote, &local, &path, guest_sig).await {
                        Ok(state) => {
                            if let Err(error) = db.upsert_shared_file(&state) {
                                report.errors.push(format!("{path}: {error}"));
                            } else {
                                baseline.insert(path, state);
                                report.pulled += 1;
                            }
                        }
                        Err(error) => report.errors.push(format!("{path}: {error}")),
                    }
                }
                Action::DeleteGuest => {
                    let remote = remote_path(&guest_dir, &path);
                    match adb.remove_file(&remote).await {
                        Ok(()) => {
                            if let Err(error) = db.delete_shared_file(&path) {
                                report.errors.push(format!("{path}: {error}"));
                            } else {
                                baseline.remove(&path);
                                report.deleted_guest += 1;
                            }
                        }
                        Err(error) => report.errors.push(format!("{path}: {error}")),
                    }
                }
                Action::DeleteBaseline => {
                    if let Err(error) = db.delete_shared_file(&path) {
                        report.errors.push(format!("{path}: {error}"));
                    } else {
                        baseline.remove(&path);
                        report.deleted_host += 1;
                    }
                }
                Action::Conflict => {
                    let (Some(host_sig), Some(guest_sig)) = (host_sig, guest_sig) else {
                        continue;
                    };
                    if too_large(host_sig, max_bytes) || too_large(guest_sig, max_bytes) {
                        report.skipped += 1;
                        continue;
                    }
                    match resolve_conflict(
                        adb,
                        &self.config.shared_dir,
                        &guest_dir,
                        &path,
                        host_sig,
                        guest_sig,
                    )
                    .await
                    {
                        Ok(mut states) => {
                            for state in states.drain(..) {
                                if let Err(error) = db.upsert_shared_file(&state) {
                                    report.errors.push(format!("{}: {error}", state.path));
                                }
                            }
                            report.conflicts += 1;
                        }
                        Err(error) => report.errors.push(format!("{path}: {error}")),
                    }
                }
            }
        }

        Ok(report)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileSig {
    size: i64,
    mtime: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    None,
    Record {
        host: Option<FileSig>,
        guest: Option<FileSig>,
    },
    Push,
    Pull,
    DeleteGuest,
    DeleteBaseline,
    Conflict,
}

/// Decide qué hacer con una ruta a partir de la última firma persistida.
fn decide(base: Option<&SharedFileState>, host: Option<FileSig>, guest: Option<FileSig>) -> Action {
    match (host, guest) {
        (Some(host), Some(guest)) => match base {
            None => {
                if host == guest {
                    Action::Record {
                        host: Some(host),
                        guest: Some(guest),
                    }
                } else {
                    Action::Conflict
                }
            }
            Some(base) => {
                let host_changed = sig_changed(base.host_size, base.host_mtime, Some(host));
                let guest_changed = sig_changed(base.guest_size, base.guest_mtime, Some(guest));
                match (host_changed, guest_changed) {
                    (false, false) => Action::None,
                    (true, false) => Action::Push,
                    (false, true) => Action::Pull,
                    (true, true) => {
                        if host == guest {
                            Action::Record {
                                host: Some(host),
                                guest: Some(guest),
                            }
                        } else {
                            Action::Conflict
                        }
                    }
                }
            }
        },
        (Some(_), None) => Action::Push,
        (None, Some(guest)) => match base {
            None => Action::Pull,
            Some(base) => {
                if sig_changed(base.guest_size, base.guest_mtime, Some(guest)) {
                    // Android cambió el archivo y el host lo borró: se rescata.
                    Action::Pull
                } else {
                    // El host lo borró: se propaga el borrado.
                    Action::DeleteGuest
                }
            }
        },
        (None, None) => {
            if base.is_some() {
                Action::DeleteBaseline
            } else {
                Action::None
            }
        }
    }
}

fn sig_changed(size: Option<i64>, mtime: Option<i64>, current: Option<FileSig>) -> bool {
    match current {
        Some(current) => size != Some(current.size) || mtime != Some(current.mtime),
        None => size.is_some() || mtime.is_some(),
    }
}

fn state_for(path: &str, host: Option<FileSig>, guest: Option<FileSig>) -> SharedFileState {
    SharedFileState {
        path: path.to_string(),
        host_size: host.map(|sig| sig.size),
        host_mtime: host.map(|sig| sig.mtime),
        guest_size: guest.map(|sig| sig.size),
        guest_mtime: guest.map(|sig| sig.mtime),
        updated_at: now_unix(),
    }
}

async fn push_file(
    adb: &Adb,
    local: &Path,
    remote: &str,
    relative: &str,
    host_sig: FileSig,
) -> Result<SharedFileState, String> {
    if let Some(parent) = remote.rsplit_once('/').map(|(parent, _)| parent) {
        adb.mkdirs(parent)
            .await
            .map_err(|error| format!("mkdir {parent}: {error}"))?;
    }
    adb.push(local, remote)
        .await
        .map_err(|error| format!("push: {error}"))?;
    let guest = stat_guest(adb, remote).await.unwrap_or(host_sig);
    Ok(state_for(relative, Some(host_sig), Some(guest)))
}

async fn pull_file(
    adb: &Adb,
    remote: &str,
    local: &Path,
    relative: &str,
    guest_sig: FileSig,
) -> Result<SharedFileState, String> {
    if let Some(parent) = local.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("mkdir {}: {error}", parent.display()))?;
    }
    adb.pull(remote, local)
        .await
        .map_err(|error| format!("pull: {error}"))?;
    let host = stat_host(local).map_err(|error| error.to_string())?;
    Ok(state_for(relative, Some(host), Some(guest_sig)))
}

/// Conserva la versión de Android como copia de conflicto, deja la del host
/// como canónica y sube ambas para que las dos partes vean el mismo estado.
async fn resolve_conflict(
    adb: &Adb,
    host_dir: &Path,
    guest_dir: &str,
    path: &str,
    host_sig: FileSig,
    _guest_sig: FileSig,
) -> Result<Vec<SharedFileState>, String> {
    let timestamp = format_timestamp(now_unix());
    let conflict_rel = unique_conflict_path(host_dir, path, &timestamp);
    let conflict_local = host_dir.join(&conflict_rel);
    let conflict_remote = remote_path(guest_dir, &conflict_rel);
    let local = host_dir.join(path);
    let remote = remote_path(guest_dir, path);

    if let Some(parent) = conflict_local.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("mkdir {}: {error}", parent.display()))?;
    }
    adb.pull(&remote, &conflict_local)
        .await
        .map_err(|error| format!("pull conflicto: {error}"))?;
    let conflict_host = stat_host(&conflict_local).map_err(|error| error.to_string())?;

    // Primero aseguramos que la versión de Android está a salvo en el host;
    // después el host pasa a ser la versión canónica en ambos lados.
    adb.push(&local, &remote)
        .await
        .map_err(|error| format!("push versión host: {error}"))?;
    let canonical_guest = stat_guest(adb, &remote).await.unwrap_or(host_sig);

    if let Some(parent) = conflict_remote.rsplit_once('/').map(|(parent, _)| parent) {
        adb.mkdirs(parent)
            .await
            .map_err(|error| format!("mkdir conflicto: {error}"))?;
    }
    adb.push(&conflict_local, &conflict_remote)
        .await
        .map_err(|error| format!("push conflicto: {error}"))?;
    let conflict_guest = stat_guest(adb, &conflict_remote)
        .await
        .unwrap_or(conflict_host);

    Ok(vec![
        state_for(path, Some(host_sig), Some(canonical_guest)),
        state_for(&conflict_rel, Some(conflict_host), Some(conflict_guest)),
    ])
}

fn too_large(sig: FileSig, max_bytes: u64) -> bool {
    max_bytes > 0 && sig.size.max(0) as u64 > max_bytes
}

fn normalize_guest_dir(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        "/sdcard/ApkStartShared".to_string()
    } else {
        trimmed.trim_end_matches('/').to_string()
    }
}

fn remote_path(guest_dir: &str, relative: &str) -> String {
    format!("{guest_dir}/{relative}")
}

fn scan_host(root: &Path) -> std::io::Result<BTreeMap<String, FileSig>> {
    let mut files = BTreeMap::new();
    if !root.is_dir() {
        return Ok(files);
    }
    walk_host(root, root, &mut files)?;
    Ok(files)
}

fn walk_host(
    root: &Path,
    current: &Path,
    files: &mut BTreeMap<String, FileSig>,
) -> std::io::Result<()> {
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            walk_host(root, &path, files)?;
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let Some(relative) = safe_relative(relative) else {
            continue;
        };
        let metadata = entry.metadata()?;
        let sig = FileSig {
            size: metadata.len() as i64,
            mtime: modified_secs(&metadata),
        };
        files.insert(relative, sig);
    }
    Ok(())
}

fn safe_relative(path: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn modified_secs(metadata: &fs::Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn stat_host(path: &Path) -> std::io::Result<FileSig> {
    let metadata = fs::metadata(path)?;
    Ok(FileSig {
        size: metadata.len() as i64,
        mtime: modified_secs(&metadata),
    })
}

async fn stat_guest(adb: &Adb, remote: &str) -> Option<FileSig> {
    let output = adb
        .shell_command(&format!("stat -c '%s|%Y' {}", shell_quote(remote)))
        .await
        .ok()?;
    parse_stat(&output)
}

async fn scan_guest(adb: &Adb, guest_dir: &str) -> Result<BTreeMap<String, FileSig>, String> {
    let command = format!(
        "find {} -type f -exec stat -c '%s|%Y|%n' {{}} +",
        shell_quote(guest_dir)
    );
    let output = adb
        .shell_command(&command)
        .await
        .map_err(|error| format!("no se pudo listar {guest_dir}: {error}"))?;
    let mut files = BTreeMap::new();
    for line in output.lines() {
        let Some((size, mtime, path)) = parse_manifest_line(line) else {
            continue;
        };
        let Some(relative) = path.strip_prefix(guest_dir) else {
            continue;
        };
        let relative = relative.trim_start_matches('/');
        if relative.is_empty() {
            continue;
        }
        if relative.split('/').any(|part| part == "..") {
            continue;
        }
        files.insert(relative.to_string(), FileSig { size, mtime });
    }
    Ok(files)
}

fn parse_manifest_line(line: &str) -> Option<(i64, i64, &str)> {
    let mut parts = line.splitn(3, '|');
    let size = parts.next()?.trim().parse::<i64>().ok()?;
    let mtime = parts.next()?.trim().parse::<i64>().ok()?;
    let path = parts.next()?.trim();
    if path.is_empty() {
        None
    } else {
        Some((size, mtime, path))
    }
}

fn parse_stat(output: &str) -> Option<FileSig> {
    let mut parts = output.trim().splitn(2, '|');
    let size = parts.next()?.trim().parse::<i64>().ok()?;
    let mtime = parts.next()?.trim().parse::<i64>().ok()?;
    Some(FileSig { size, mtime })
}

fn unique_conflict_path(host_dir: &Path, path: &str, timestamp: &str) -> String {
    let base = conflict_path(path, timestamp);
    if !host_dir.join(&base).exists() {
        return base;
    }
    for counter in 2..1000 {
        let candidate = with_counter(&base, counter);
        if !host_dir.join(&candidate).exists() {
            return candidate;
        }
    }
    base
}

fn conflict_path(path: &str, timestamp: &str) -> String {
    let (dir, name) = match path.rsplit_once('/') {
        Some((dir, name)) => (Some(dir), name),
        None => (None, path),
    };
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() => {
            (stem, Some(extension))
        }
        _ => (name, None),
    };
    let conflict = match extension {
        Some(extension) => {
            format!("{stem}.conflict-{timestamp}-guest.{extension}")
        }
        None => format!("{stem}.conflict-{timestamp}-guest"),
    };
    match dir {
        Some(dir) => format!("{dir}/{conflict}"),
        None => conflict,
    }
}

fn with_counter(path: &str, counter: u32) -> String {
    let (dir, name) = match path.rsplit_once('/') {
        Some((dir, name)) => (Some(dir), name),
        None => (None, path),
    };
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) => (stem, Some(extension)),
        None => (name, None),
    };
    let name = match extension {
        Some(extension) => format!("{stem}-{counter}.{extension}"),
        None => format!("{stem}-{counter}"),
    };
    match dir {
        Some(dir) => format!("{dir}/{name}"),
        None => name,
    }
}

/// Fecha UTC compacta `AAAAMMDD-HHMMSS` sin dependencias de fecha.
fn format_timestamp(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400) as u32;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (year + i64::from(month <= 2), month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use apkstart_core::SharedFileState;

    fn sig(size: i64, mtime: i64) -> FileSig {
        FileSig { size, mtime }
    }

    fn base(host: Option<FileSig>, guest: Option<FileSig>) -> SharedFileState {
        SharedFileState {
            path: "a.txt".to_string(),
            host_size: host.map(|s| s.size),
            host_mtime: host.map(|s| s.mtime),
            guest_size: guest.map(|s| s.size),
            guest_mtime: guest.map(|s| s.mtime),
            updated_at: 0,
        }
    }

    #[test]
    fn decides_push_when_only_host_changed() {
        let base = base(Some(sig(1, 10)), Some(sig(1, 10)));
        assert_eq!(
            decide(Some(&base), Some(sig(2, 20)), Some(sig(1, 10))),
            Action::Push
        );
    }

    #[test]
    fn decides_pull_when_only_guest_changed() {
        let base = base(Some(sig(1, 10)), Some(sig(1, 10)));
        assert_eq!(
            decide(Some(&base), Some(sig(1, 10)), Some(sig(2, 20))),
            Action::Pull
        );
    }

    #[test]
    fn decides_conflict_when_both_changed_differently() {
        let base = base(Some(sig(1, 10)), Some(sig(1, 10)));
        assert_eq!(
            decide(Some(&base), Some(sig(2, 20)), Some(sig(3, 30))),
            Action::Conflict
        );
    }

    #[test]
    fn identical_changes_are_recorded_without_copy() {
        let base = base(Some(sig(1, 10)), Some(sig(1, 10)));
        assert!(matches!(
            decide(Some(&base), Some(sig(2, 20)), Some(sig(2, 20))),
            Action::Record { .. }
        ));
    }

    #[test]
    fn host_deletion_propagates_unless_guest_changed() {
        let base = base(Some(sig(1, 10)), Some(sig(1, 10)));
        assert_eq!(
            decide(Some(&base), None, Some(sig(1, 10))),
            Action::DeleteGuest
        );
        assert_eq!(decide(Some(&base), None, Some(sig(2, 20))), Action::Pull);
    }

    #[test]
    fn guest_deletion_is_restored_from_host() {
        let base = base(Some(sig(1, 10)), Some(sig(1, 10)));
        assert_eq!(decide(Some(&base), Some(sig(1, 10)), None), Action::Push);
    }

    #[test]
    fn new_files_choose_direction() {
        assert_eq!(decide(None, Some(sig(1, 10)), None), Action::Push);
        assert_eq!(decide(None, None, Some(sig(1, 10))), Action::Pull);
        assert_eq!(decide(None, None, None), Action::None);
    }

    #[test]
    fn conflict_name_preserves_directory_and_extension() {
        assert_eq!(
            conflict_path("fotos/playa.jpg", "20261130-150000"),
            "fotos/playa.conflict-20261130-150000-guest.jpg"
        );
        assert_eq!(
            conflict_path("LEEME", "20261130-150000"),
            "LEEME.conflict-20261130-150000-guest"
        );
    }

    #[test]
    fn timestamp_is_utc_and_compact() {
        assert_eq!(format_timestamp(0), "19700101-000000");
        assert_eq!(format_timestamp(1_700_000_000), "20231114-221320");
    }

    #[test]
    fn parses_guest_manifest_with_vertical_bars_in_name() {
        let line = "12|1700000000|/sdcard/ApkStartShared/a|b.txt";
        let (size, mtime, path) = parse_manifest_line(line).unwrap();
        assert_eq!(size, 12);
        assert_eq!(mtime, 1_700_000_000);
        assert_eq!(path, "/sdcard/ApkStartShared/a|b.txt");
    }

    #[test]
    fn scans_host_recursively_and_skips_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("a.txt"), b"hola").unwrap();
        fs::write(dir.path().join("sub/b.txt"), b"mundo").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("a.txt"), dir.path().join("link.txt")).unwrap();

        let files = scan_host(dir.path()).unwrap();
        assert_eq!(files.len(), 2);
        assert!(files.contains_key("a.txt"));
        assert!(files.contains_key("sub/b.txt"));
        assert!(!files.contains_key("link.txt"));
    }
}
