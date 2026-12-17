use std::{
    fs::{self, File},
    io::{Read, Write},
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::Path,
    sync::OnceLock,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    InferenceError as Error,
    owned_engine::{ENGINE_FILE, ENGINE_VERSION, MODEL_FILE, project_file},
};

const REGISTRY: &str = "config/engine-registry.json";
const ENGINE_SHA256: &str = "183d46bb17e1882673a7ace0047a6e9eae12603b18394c456dbb5b158b5bb893";
pub(crate) const MODEL_SHA256: &str =
    "a93fe75df87619da6f28bef8faf895799a8bbda238c29bc0dbb40ae418054ad4";
const PACKAGE_DIR: &str = "engines/llama.cpp/b13335";
const OFFLINE_DIR: &str = "engines/offline/b13335";
const STAGING_ROOT: &str = "engines/.staging";
const STAGED_PACKAGE: &str = "engines/.staging/b13335";
const MIN_DISK_RESERVE: u64 = 15 * 1024 * 1024 * 1024;

pub(crate) fn install_available(root: &Path) -> bool {
    matches!(
        fs::symlink_metadata(root.join(PACKAGE_DIR)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound
    ) && project_file(root, &format!("{STAGED_PACKAGE}/llama-server.exe")).is_ok()
}
const MANIFEST: &str = include_str!("llama-b13335-manifest.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackageFile {
    name: String,
    bytes: u64,
    sha256: String,
}

pub struct InstallPreview {
    pub version: &'static str,
    pub target: &'static str,
    pub file_count: usize,
    pub extracted_bytes: u64,
    pub offline_source: &'static str,
    pub staging_target: &'static str,
}

fn manifest() -> Result<&'static [PackageFile], Error> {
    static FILES: OnceLock<Result<Vec<PackageFile>, Error>> = OnceLock::new();
    FILES
        .get_or_init(|| serde_json::from_str(MANIFEST).map_err(|_| Error::EngineIntegrity))
        .as_deref()
        .map_err(|error| *error)
}

pub fn pinned_install_preview() -> Result<InstallPreview, Error> {
    let files = manifest()?;
    Ok(InstallPreview {
        version: ENGINE_VERSION,
        target: PACKAGE_DIR,
        file_count: files.len(),
        extracted_bytes: files.iter().map(|file| file.bytes).sum(),
        offline_source: OFFLINE_DIR,
        staging_target: STAGED_PACKAGE,
    })
}

/// Check the existing extracted package against the local baseline captured
/// from the M1 installation. This does not execute files or inspect the GGUF.
pub fn verify_pinned_package() -> Result<(), Error> {
    let root = crate::lu::project_root()?;
    verify_package_at(&root, PACKAGE_DIR)
}

/// Publishes the staged release only when the version's destination is vacant.
pub fn install_staged_pinned_package() -> Result<(), Error> {
    let root = crate::lu::project_root()?;
    let _slot = crate::lu::require_idle_slot(crate::lu::lock_local_slot(&root)?)?;
    let destination = root.join(PACKAGE_DIR);
    match fs::symlink_metadata(&destination) {
        Ok(_) => return Err(Error::InstallTargetExists),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(Error::Worker),
    }
    verify_package_at(&root, STAGED_PACKAGE)?;
    let parent = destination.parent().ok_or(Error::Worker)?;
    match fs::create_dir(parent) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(Error::Worker),
    }
    let metadata = fs::symlink_metadata(parent).map_err(|_| Error::Worker)?;
    if !metadata.is_dir() || metadata.file_attributes() & 0x400 != 0 {
        return Err(Error::EngineIntegrity);
    }
    let wide = |path: &Path| -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let source = wide(&root.join(STAGED_PACKAGE));
    let target = wide(&destination);
    // MoveFileW refuses to replace a destination created concurrently.
    if unsafe {
        windows_sys::Win32::Storage::FileSystem::MoveFileW(source.as_ptr(), target.as_ptr())
    } == 0
    {
        return Err(if fs::symlink_metadata(&destination).is_ok() {
            Error::InstallTargetExists
        } else {
            Error::Worker
        });
    }
    Ok(())
}

fn verify_package_at(root: &Path, relative: &str) -> Result<(), Error> {
    verify_manifest_at(root, relative, manifest()?)
}

pub(crate) fn verified_candidate(root: &Path) -> Result<std::path::PathBuf, Error> {
    const DIRECTORY: &str = "cache/llama-u4-b13359/verified-package";
    let files: Vec<PackageFile> = serde_json::from_str(include_str!("llama-b13359-manifest.json"))
        .map_err(|_| Error::EngineIntegrity)?;
    verify_manifest_at(root, DIRECTORY, &files)?;
    project_file(root, &format!("{DIRECTORY}/llama-server.exe"))
}

fn verify_manifest_at(root: &Path, relative: &str, files: &[PackageFile]) -> Result<(), Error> {
    let directory = root.join(relative);
    let entries = fs::read_dir(directory)
        .map_err(|_| Error::ModelUnavailable)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| Error::Worker)?;
    if entries.len() != files.len() {
        return Err(Error::EngineIntegrity);
    }
    for file in files {
        let path = project_file(root, &format!("{relative}/{}", file.name))?;
        if fs::metadata(&path).map_err(|_| Error::Worker)?.len() != file.bytes {
            return Err(Error::EngineIntegrity);
        }
        verify_file(&path, &file.sha256)?;
    }
    Ok(())
}

/// Stages a pre-extracted offline package. Published versions and runtime
/// configuration stay outside this operation.
pub fn stage_offline_pinned_package() -> Result<(), Error> {
    let root = crate::lu::project_root()?;
    let plan = pinned_install_preview()?;
    let free = fairy_platform::system_status(&root).disk_available_bytes;
    if free.is_none_or(|bytes| bytes < plan.extracted_bytes + MIN_DISK_RESERVE) {
        return Err(Error::ResourcePressure);
    }
    verify_package_at(&root, OFFLINE_DIR)?;
    let staging_root = root.join(STAGING_ROOT);
    match fs::create_dir(&staging_root) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(Error::Worker),
    }
    for path in [root.join("engines"), staging_root.clone()] {
        let metadata = fs::symlink_metadata(path).map_err(|_| Error::Worker)?;
        if !metadata.is_dir() || metadata.file_attributes() & 0x400 != 0 {
            return Err(Error::EngineIntegrity);
        }
    }
    let target = root.join(STAGED_PACKAGE);
    match fs::symlink_metadata(&target) {
        Ok(_) => return Err(Error::Busy),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(Error::Worker),
    }
    let stage = format!("{STAGING_ROOT}/b13335-{}", std::process::id());
    let pending = root.join(&stage);
    fs::create_dir(&pending).map_err(|_| Error::Worker)?;
    let files = manifest()?;
    let result = (|| {
        for entry in files {
            let source = project_file(&root, &format!("{OFFLINE_DIR}/{}", entry.name))?;
            let file = File::open(source).map_err(|_| Error::Worker)?;
            let mut destination = File::options()
                .write(true)
                .create_new(true)
                .open(pending.join(&entry.name))
                .map_err(|_| Error::Worker)?;
            let copied = std::io::copy(&mut file.take(entry.bytes + 1), &mut destination)
                .map_err(|_| Error::Worker)?;
            if copied != entry.bytes {
                return Err(Error::EngineIntegrity);
            }
            destination.sync_all().map_err(|_| Error::Worker)?;
        }
        verify_package_at(&root, &stage)?;
        fs::rename(&pending, target).map_err(|_| Error::Worker)
    })();
    if result.is_err() {
        for entry in files {
            let _ = fs::remove_file(pending.join(&entry.name));
        }
        let _ = fs::remove_dir(pending);
    }
    result
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RegistrationStatus {
    Unregistered,
    Registered,
    Invalid,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VersionState {
    Pinned,
    Unverified,
    Incomplete,
}

pub struct InstalledVersion {
    pub tag: String,
    pub state: VersionState,
}

pub(crate) fn installed_versions(root: &Path) -> Result<Vec<InstalledVersion>, Error> {
    let parent = root.join("engines/llama.cpp");
    for directory in [root.join("engines"), parent.clone()] {
        match fs::symlink_metadata(directory) {
            Ok(metadata) if metadata.is_dir() && metadata.file_attributes() & 0x400 == 0 => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            _ => return Err(Error::EngineIntegrity),
        }
    }
    let mut versions = Vec::new();
    for entry in fs::read_dir(parent).map_err(|_| Error::Worker)? {
        let entry = entry.map_err(|_| Error::Worker)?;
        let Ok(tag) = entry.file_name().into_string() else {
            continue;
        };
        if tag
            .strip_prefix('b')
            .and_then(|number| number.parse::<u32>().ok())
            .is_none()
        {
            continue;
        }
        if versions.len() >= 128 {
            return Err(Error::Protocol);
        }
        let binary = format!("engines/llama.cpp/{tag}/llama-server.exe");
        let state = if project_file(root, &binary).is_err() {
            VersionState::Incomplete
        } else if tag == ENGINE_VERSION {
            VersionState::Pinned
        } else {
            VersionState::Unverified
        };
        versions.push(InstalledVersion { tag, state });
    }
    versions.sort_by_key(|version| version.tag[1..].parse::<u32>().unwrap_or_default());
    Ok(versions)
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct EngineRecord {
    schema: u8,
    backend: String,
    version: String,
    build: String,
    platform: String,
    origin: String,
    executable: String,
    executable_sha256: String,
    model: String,
    model_sha256: String,
}

fn pinned_record() -> EngineRecord {
    EngineRecord {
        schema: 1,
        backend: "llama_cpp_cuda".into(),
        version: ENGINE_VERSION.into(),
        build: "c873d177e".into(),
        platform: "windows-x86_64".into(),
        origin: format!("https://github.com/ggml-org/llama.cpp/releases/tag/{ENGINE_VERSION}"),
        executable: ENGINE_FILE.into(),
        executable_sha256: ENGINE_SHA256.into(),
        model: MODEL_FILE.into(),
        model_sha256: MODEL_SHA256.into(),
    }
}

pub(crate) fn registration_status(root: &Path) -> RegistrationStatus {
    match fs::symlink_metadata(root.join("config")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return RegistrationStatus::Unregistered;
        }
        Ok(metadata) if metadata.is_dir() && metadata.file_attributes() & 0x400 == 0 => {}
        _ => return RegistrationStatus::Invalid,
    }
    match fs::symlink_metadata(root.join(REGISTRY)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return RegistrationStatus::Unregistered;
        }
        Ok(metadata)
            if metadata.is_file()
                && metadata.file_attributes() & 0x400 == 0
                && metadata.len() <= 4096 => {}
        _ => return RegistrationStatus::Invalid,
    }
    let record = project_file(root, REGISTRY)
        .ok()
        .and_then(|path| File::open(path).ok())
        .and_then(|file| {
            let mut bytes = Vec::new();
            file.take(4097).read_to_end(&mut bytes).ok()?;
            serde_json::from_slice::<EngineRecord>(&bytes).ok()
        });
    if record.as_ref() == Some(&pinned_record()) {
        RegistrationStatus::Registered
    } else {
        RegistrationStatus::Invalid
    }
}

pub(crate) fn verify_file(path: &Path, expected: &str) -> Result<(), Error> {
    let mut file = File::open(path).map_err(|_| Error::ModelUnavailable)?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|_| Error::Worker)?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    let actual: String = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if actual != expected {
        return Err(Error::EngineIntegrity);
    }
    Ok(())
}

/// Registers the already approved release after verifying the pinned files.
/// The registry is inventory metadata and cannot change engine activation.
pub fn register_pinned_engine() -> Result<(), Error> {
    let root = crate::lu::project_root()?;
    if registration_status(&root) == RegistrationStatus::Invalid {
        return Err(Error::EngineIntegrity);
    }
    verify_file(&project_file(&root, ENGINE_FILE)?, ENGINE_SHA256)?;
    verify_file(&project_file(&root, MODEL_FILE)?, MODEL_SHA256)?;
    if registration_status(&root) == RegistrationStatus::Registered {
        return Ok(());
    }
    let config = root.join("config");
    match fs::create_dir(&config) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(Error::Worker),
    }
    let metadata = fs::symlink_metadata(&config).map_err(|_| Error::Worker)?;
    if !metadata.is_dir() || metadata.file_attributes() & 0x400 != 0 {
        return Err(Error::EngineIntegrity);
    }
    let staged = config.join(format!(".engine-registry-{}.tmp", std::process::id()));
    let bytes = serde_json::to_vec_pretty(&pinned_record()).map_err(|_| Error::Protocol)?;
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .open(&staged)
        .map_err(|_| Error::Worker)?;
    let result = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| fs::hard_link(&staged, root.join(REGISTRY)));
    let _ = fs::remove_file(staged);
    match result {
        Ok(()) => Ok(()),
        Err(error)
            if error.kind() == std::io::ErrorKind::AlreadyExists
                && registration_status(&root) == RegistrationStatus::Registered =>
        {
            Ok(())
        }
        Err(_) => Err(Error::Worker),
    }
}
