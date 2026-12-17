use std::{
    fs::{self, File},
    io::Read,
    os::windows::fs::MetadataExt,
    path::Path,
};

use crate::{
    InferenceError as Error,
    engine_registry::{MODEL_SHA256, verify_file},
    owned_engine::{MODEL_FILE, project_file},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelSelection {
    #[default]
    Qwen35FourBQ5,
}

impl ModelSelection {
    pub fn relative_path(self) -> &'static str {
        match self {
            Self::Qwen35FourBQ5 => MODEL_FILE,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ModelCompatibility {
    Pinned(ModelSelection),
    Projector,
    InvalidGguf,
    Unverified,
}

pub struct ModelCandidate {
    pub name: String,
    pub bytes: u64,
    pub compatibility: ModelCompatibility,
}

pub fn model_candidates(root: &Path) -> Result<Vec<ModelCandidate>, Error> {
    for dir in [root.join("model"), root.join("model/gguf")] {
        let metadata = fs::symlink_metadata(dir).map_err(|_| Error::ModelUnavailable)?;
        if !metadata.is_dir() || metadata.file_attributes() & 0x400 != 0 {
            return Err(Error::EngineIntegrity);
        }
    }
    let mut entries = Vec::new();
    for entry in fs::read_dir(root.join("model/gguf")).map_err(|_| Error::Worker)? {
        let entry = entry.map_err(|_| Error::Worker)?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !name.to_ascii_lowercase().ends_with(".gguf") {
            continue;
        }
        if entries.len() >= 128 {
            return Err(Error::Protocol);
        }
        let relative = format!("model/gguf/{name}");
        let path = project_file(root, &relative)?;
        let file = File::open(path).map_err(|_| Error::Worker)?;
        let bytes = file.metadata().map_err(|_| Error::Worker)?.len();
        let mut header = [0; 24];
        let compatibility = if (&file).read_exact(&mut header).is_err()
            || &header[..4] != b"GGUF"
            || !matches!(header[4..8], [2 | 3, 0, 0, 0])
        {
            ModelCompatibility::InvalidGguf
        } else if name.to_ascii_lowercase().ends_with(".mmproj.gguf") {
            ModelCompatibility::Projector
        } else if relative == MODEL_FILE && bytes == 3_108_758_848 {
            ModelCompatibility::Pinned(ModelSelection::Qwen35FourBQ5)
        } else {
            ModelCompatibility::Unverified
        };
        entries.push(ModelCandidate {
            name,
            bytes,
            compatibility,
        });
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(entries)
}

pub fn verify_model_selection(selection: ModelSelection) -> Result<(), Error> {
    let root = crate::lu::project_root()?;
    verify_file(
        &project_file(&root, selection.relative_path())?,
        MODEL_SHA256,
    )
}
