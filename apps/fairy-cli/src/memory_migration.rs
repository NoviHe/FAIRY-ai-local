use std::{
    env, fs,
    path::{Path, PathBuf},
};

use fairy_memory::{Error, MigrationResult, backup, dry_run, restore};

fn project_root() -> Result<PathBuf, Error> {
    let exe = env::current_exe()?;
    exe.ancestors()
        .skip(1)
        .find(|directory| {
            directory.join("AGENTS.md").is_file() && directory.join("Cargo.toml").is_file()
        })
        .map(Path::to_path_buf)
        .ok_or(Error::Invalid("Root workspace FAIRY tidak ditemukan."))
}

pub fn verify_backup() -> Result<(), Error> {
    let root = project_root()?;
    let backup_path = root.join("backups").join("legacy-memory.db");
    let working_path = root.join("data").join("memory.db");
    for path in [&backup_path, &working_path] {
        require_directory(path.parent().expect("project subdirectory"))?;
        require_file_or_absent(path)?;
    }
    let saved = fairy_memory::verify_backup(&backup_path)?;
    let working = dry_run(&working_path)?;
    println!(
        "Backup: {} catatan, {} pengingat.",
        saved.memories, saved.reminders
    );
    println!(
        "Database aktif: {} catatan, {} pengingat.",
        working.memories, working.reminders
    );
    println!(
        "Fingerprint logis backup dan database aktif sama: {}",
        saved == working
    );
    Ok(())
}

pub fn run() -> Result<(), Error> {
    let root = project_root()?;
    let legacy = env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .ok_or(Error::Invalid(
            "Lokasi database Python lama tidak ditemukan.",
        ))?
        .join("ProjectFAIRY")
        .join("data")
        .join("memory.db");
    let backups = root.join("backups");
    let data = root.join("data");
    require_directory(&backups)?;
    require_directory(&data)?;
    let saved = backups.join("legacy-memory.db");
    let target = data.join("memory.db");
    require_file_or_absent(&saved)?;
    require_file_or_absent(&target)?;

    let preview = dry_run(&legacy)?;
    println!(
        "Sumber: {} catatan, {} reminder.",
        preview.memories, preview.reminders
    );
    let snapshot = if saved.try_exists()? {
        dry_run(&saved)?
    } else {
        backup(&legacy, &saved)?
    };
    // A later edit to legacy becomes a new explicit migration, never a silent merge.
    if snapshot != preview {
        return Err(Error::Invalid(
            "Snapshot backup berbeda dari sumber. Tinjau sebelum mengimpor.",
        ));
    }
    let result = restore(&saved, &target)?;
    let result_label = match result {
        MigrationResult::Imported(_) => "Impor selesai",
        MigrationResult::AlreadyApplied(_) => "Impor sudah tercatat; tidak ada duplikasi",
    };
    let destination = dry_run(&target)?;
    if matches!(result, MigrationResult::Imported(_)) && destination != preview {
        return Err(Error::Invalid("Verifikasi database tujuan gagal."));
    }
    println!("{result_label}.");
    println!(
        "Tujuan: {} catatan, {} reminder.",
        destination.memories, destination.reminders
    );
    println!("Fingerprint sumber dan backup cocok: true");
    println!(
        "Fingerprint sumber dan tujuan cocok: {}",
        destination == preview
    );
    Ok(())
}

fn require_directory(path: &Path) -> Result<(), Error> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() || is_redirect(&metadata) {
        return Err(Error::Invalid(
            "Folder data atau backup bukan folder lokal yang sah.",
        ));
    }
    Ok(())
}

fn require_file_or_absent(path: &Path) -> Result<(), Error> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && !is_redirect(&metadata) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
        _ => Err(Error::Invalid(
            "File database tujuan bukan file lokal yang sah.",
        )),
    }
}

fn is_redirect(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    metadata.is_symlink()
}
