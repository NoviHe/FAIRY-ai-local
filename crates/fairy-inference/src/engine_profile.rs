use std::{
    fs::{self, File},
    io::{Read, Write},
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::Path,
};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Storage::FileSystem::{
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

use crate::{ContextProfile, InferenceError as Error, ModelSelection, lu::project_root};

const PROFILE_PATH: &str = "config/engine-profile.json";
const KNOWN_GOOD_PATH: &str = "config/engine-last-known-good.json";
const MAX_BYTES: u64 = 1024;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ProfileRecord {
    schema: u8,
    context: ContextProfile,
    #[serde(default)]
    model: ModelSelection,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct KnownGoodProfile {
    schema: u8,
    pub version: String,
    pub context: ContextProfile,
    pub effective_context: u16,
    pub model: ModelSelection,
}

fn checked_metadata(path: &Path, directory: bool) -> Result<bool, Error> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            let expected_type = if directory {
                metadata.is_dir()
            } else {
                metadata.is_file()
            };
            if !expected_type || metadata.file_attributes() & 0x400 != 0 {
                return Err(Error::EngineIntegrity);
            }
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(Error::Worker),
    }
}

pub fn load_engine_preferences() -> Result<(ContextProfile, ModelSelection), Error> {
    let root = project_root()?;
    let Some(record): Option<ProfileRecord> = read_record(&root, PROFILE_PATH)? else {
        return Ok((ContextProfile::default(), ModelSelection::default()));
    };
    if record.schema != 1 {
        return Err(Error::Protocol);
    }
    Ok((record.context, record.model))
}

fn read_record<T: serde::de::DeserializeOwned>(
    root: &Path,
    relative: &str,
) -> Result<Option<T>, Error> {
    let path = root.join(relative);
    if !checked_metadata(&root.join("config"), true)? || !checked_metadata(&path, false)? {
        return Ok(None);
    }
    let file = File::open(path).map_err(|_| Error::Worker)?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Worker)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(Error::Protocol);
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| Error::Protocol)
}

pub fn save_engine_preferences(
    context: ContextProfile,
    model: ModelSelection,
) -> Result<(), Error> {
    let root = project_root()?;
    write_record(
        &root,
        PROFILE_PATH,
        "engine-profile",
        &ProfileRecord {
            schema: 1,
            context,
            model,
        },
    )
}

pub(crate) fn record_known_good(
    root: &Path,
    context: ContextProfile,
    effective_context: u16,
    model: ModelSelection,
) -> Result<(), Error> {
    write_record(
        root,
        KNOWN_GOOD_PATH,
        "engine-last-known-good",
        &KnownGoodProfile {
            schema: 1,
            version: crate::owned_engine::ENGINE_VERSION.into(),
            context,
            effective_context,
            model,
        },
    )
}

pub(crate) fn read_known_good(root: &Path) -> Result<Option<KnownGoodProfile>, Error> {
    let record: Option<KnownGoodProfile> = read_record(root, KNOWN_GOOD_PATH)?;
    if let Some(record) = &record
        && (record.schema != 1
            || record.version != crate::owned_engine::ENGINE_VERSION
            || !matches!(record.effective_context, 2048 | 4096)
            || (record.context == ContextProfile::Pressure && record.effective_context != 2048))
    {
        return Err(Error::Protocol);
    }
    Ok(record)
}

fn write_record(
    root: &Path,
    relative: &str,
    temporary_prefix: &str,
    record: &impl Serialize,
) -> Result<(), Error> {
    let config = root.join("config");
    match fs::create_dir(&config) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(Error::Worker),
    }
    if !checked_metadata(&config, true)? {
        return Err(Error::Worker);
    }
    let target = root.join(relative);
    checked_metadata(&target, false)?;
    let staged = config.join(format!(".{temporary_prefix}-{}.tmp", std::process::id()));
    let bytes = serde_json::to_vec_pretty(record).map_err(|_| Error::Protocol)?;
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .open(&staged)
        .map_err(|_| Error::Worker)?;
    let result = file.write_all(&bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = result.map_err(|_| Error::Worker).and_then(|()| {
        let wide = |path: &Path| -> Vec<u16> {
            path.as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect()
        };
        let from = wide(&staged);
        let to = wide(&target);
        if unsafe {
            MoveFileExW(
                from.as_ptr(),
                to.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            return Err(Error::Worker);
        }
        Ok(())
    });
    if result.is_err() {
        let _ = fs::remove_file(staged);
    }
    result
}
