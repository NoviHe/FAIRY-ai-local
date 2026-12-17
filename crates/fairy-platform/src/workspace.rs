//! Scoped access to small, flat text files in FAIRY's project-owned workspace.
//!
//! Windows access is anchored by an open directory handle that denies delete sharing.
//! Files are opened without write/delete sharing, with reparse-point following disabled,
//! then checked by handle for reparse attributes, regular-file attributes and link count.
//! This is defense in depth; it cannot revoke access through handles another process
//! opened before this module.

use std::{
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};

const MAX_NOTE_BYTES: u64 = 1024 * 1024;
const MAX_NAME_BYTES: usize = 100;

#[derive(Debug)]
pub enum WorkspaceError {
    InvalidRoot,
    InvalidName,
    NotFound,
    AlreadyExists,
    TooLarge,
    InvalidUtf8,
    Io(io::Error),
    UnsafeFile,
}

impl fmt::Display for WorkspaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRoot => f.write_str("Direktori workspace tidak valid atau tidak aman."),
            Self::InvalidName => f.write_str("Nama file harus nama datar .txt atau .md yang aman."),
            Self::NotFound => f.write_str("File workspace tidak ditemukan."),
            Self::AlreadyExists => f.write_str("File workspace sudah ada."),
            Self::TooLarge => f.write_str("File workspace melebihi batas 1 MiB."),
            Self::InvalidUtf8 => f.write_str("File workspace bukan teks UTF-8 yang valid."),
            Self::Io(error) => write!(f, "Operasi workspace gagal ({:?}).", error.kind()),
            Self::UnsafeFile => f.write_str("File workspace bukan file biasa yang aman."),
        }
    }
}

impl std::error::Error for WorkspaceError {}

impl From<io::Error> for WorkspaceError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::NotFound,
            io::ErrorKind::AlreadyExists => Self::AlreadyExists,
            _ => Self::Io(error),
        }
    }
}

pub struct Workspace {
    root: PathBuf,
    #[cfg(windows)]
    pinned_directories: Vec<(PathBuf, File, FileIdentity)>,
}

impl Workspace {
    /// Opens an existing absolute local Windows directory as the trusted workspace root.
    pub fn new(root: PathBuf) -> Result<Self, WorkspaceError> {
        validate_root_path(&root)?;
        #[cfg(windows)]
        {
            let pinned_directories = pin_directory_chain(&root)?;
            Ok(Self {
                root,
                pinned_directories,
            })
        }
        #[cfg(not(windows))]
        {
            let root = fs::canonicalize(&root).map_err(|_| WorkspaceError::InvalidRoot)?;
            let metadata = fs::symlink_metadata(&root).map_err(|_| WorkspaceError::InvalidRoot)?;
            if !metadata.is_dir() || metadata.file_type().is_symlink() {
                return Err(WorkspaceError::InvalidRoot);
            }
            Ok(Self { root })
        }
    }

    pub fn list(&self) -> Result<Vec<String>, WorkspaceError> {
        self.verify_root()?;
        let mut names = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if validate_filename(&name).is_err() {
                continue;
            }
            match self.open_read(&name) {
                Ok(_) => names.push(name),
                Err(WorkspaceError::NotFound | WorkspaceError::UnsafeFile) => {}
                Err(error) => return Err(error),
            }
        }
        names.sort();
        self.verify_root()?;
        Ok(names)
    }

    pub fn read(&self, name: &str) -> Result<String, WorkspaceError> {
        validate_filename(name)?;
        self.verify_root()?;
        let file = self.open_read(name)?;
        let length = file.metadata()?.len();
        if length > MAX_NOTE_BYTES {
            return Err(WorkspaceError::TooLarge);
        }
        let mut bytes = Vec::with_capacity(length as usize);
        file.take(MAX_NOTE_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_NOTE_BYTES {
            return Err(WorkspaceError::TooLarge);
        }
        self.verify_root()?;
        String::from_utf8(bytes).map_err(|_| WorkspaceError::InvalidUtf8)
    }

    /// Creates a UTF-8 note atomically with respect to name collisions; never overwrites.
    pub fn create_note(&self, name: &str, content: &str) -> Result<(), WorkspaceError> {
        validate_filename(name)?;
        if content.len() as u64 > MAX_NOTE_BYTES {
            return Err(WorkspaceError::TooLarge);
        }
        self.verify_root()?;
        let mut file = self.open_create_new(name)?;
        file.write_all(content.as_bytes())?;
        file.flush()?;
        self.verify_root()?;
        Ok(())
    }

    fn verify_root(&self) -> Result<(), WorkspaceError> {
        #[cfg(windows)]
        {
            for (path, held, expected) in &self.pinned_directories {
                let held_now = file_identity(held)?;
                let path_now = open_directory_handle(path)?;
                let path_identity = file_identity(&path_now)?;
                if held_now != *expected
                    || path_identity != *expected
                    || expected.attributes & FILE_ATTRIBUTE_DIRECTORY == 0
                    || expected.attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
                {
                    return Err(WorkspaceError::InvalidRoot);
                }
            }
        }
        #[cfg(not(windows))]
        {
            let metadata =
                fs::symlink_metadata(&self.root).map_err(|_| WorkspaceError::InvalidRoot)?;
            if !metadata.is_dir() || metadata.file_type().is_symlink() {
                return Err(WorkspaceError::InvalidRoot);
            }
        }
        Ok(())
    }

    /// Confirms the configured root still identifies the same safe directory.
    pub fn verify_scope(&self) -> Result<(), WorkspaceError> {
        self.verify_root()
    }

    fn open_read(&self, name: &str) -> Result<File, WorkspaceError> {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let file = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(self.root.join(name))?;
            validate_file_handle(&file)?;
            Ok(file)
        }
        #[cfg(not(windows))]
        {
            let path = self.root.join(name);
            let file = File::open(&path)?;
            let metadata = fs::symlink_metadata(path)?;
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                return Err(WorkspaceError::UnsafeFile);
            }
            Ok(file)
        }
    }

    fn open_create_new(&self, name: &str) -> Result<File, WorkspaceError> {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .share_mode(0)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(self.root.join(name))?;
            validate_file_handle(&file)?;
            Ok(file)
        }
        #[cfg(not(windows))]
        {
            let file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(self.root.join(name))?;
            let metadata = file.metadata()?;
            if !metadata.is_file() {
                return Err(WorkspaceError::UnsafeFile);
            }
            Ok(file)
        }
    }
}

pub fn validate_filename(name: &str) -> Result<(), WorkspaceError> {
    if name.is_empty()
        || name.len() > MAX_NAME_BYTES
        || name == "."
        || name == ".."
        || name.starts_with('.')
        || name.ends_with('.')
        || name.ends_with(' ')
        || !name.is_ascii()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        || !(name.ends_with(".txt") || name.ends_with(".md"))
        || name[..name.rfind('.').unwrap_or(0)].is_empty()
        || is_windows_device_name(name)
    {
        return Err(WorkspaceError::InvalidName);
    }
    Ok(())
}

fn is_windows_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

fn validate_root_path(root: &Path) -> Result<(), WorkspaceError> {
    if !root.is_absolute()
        || root
            .components()
            .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
    {
        return Err(WorkspaceError::InvalidRoot);
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        match root.components().next() {
            Some(Component::Prefix(prefix))
                if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) => {}
            _ => return Err(WorkspaceError::InvalidRoot),
        }
        if root.to_string_lossy().contains(':') && root.components().count() < 2 {
            return Err(WorkspaceError::InvalidRoot);
        }
    }
    Ok(())
}

#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    GetFileInformationByHandle,
};

#[cfg(windows)]
const FILE_SHARE_READ: u32 = 0x0000_0001;
#[cfg(windows)]
const FILE_SHARE_WRITE: u32 = 0x0000_0002;

#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileIdentity {
    volume: u32,
    index_high: u32,
    index_low: u32,
    attributes: u32,
}

#[cfg(windows)]
fn file_identity(file: &File) -> Result<FileIdentity, WorkspaceError> {
    use std::os::windows::io::AsRawHandle;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let success = unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) };
    if success == 0 {
        return Err(WorkspaceError::Io(io::Error::last_os_error()));
    }
    Ok(FileIdentity {
        volume: info.dwVolumeSerialNumber,
        index_high: info.nFileIndexHigh,
        index_low: info.nFileIndexLow,
        attributes: info.dwFileAttributes,
    })
}

#[cfg(windows)]
fn open_directory_handle(path: &Path) -> Result<File, WorkspaceError> {
    use std::os::windows::fs::OpenOptionsExt;
    OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        // Deny delete sharing so the directory cannot be renamed or replaced while held.
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| WorkspaceError::InvalidRoot)
}

#[cfg(windows)]
fn pin_directory_chain(root: &Path) -> Result<Vec<(PathBuf, File, FileIdentity)>, WorkspaceError> {
    use std::path::Prefix;

    let mut components = root.components();
    let prefix = match components.next() {
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) =>
        {
            prefix
        }
        _ => return Err(WorkspaceError::InvalidRoot),
    };
    if !matches!(components.next(), Some(Component::RootDir)) {
        return Err(WorkspaceError::InvalidRoot);
    }

    let mut path = PathBuf::from(prefix.as_os_str());
    path.push("\\");
    let mut pinned = Vec::new();
    let drive = open_directory_handle(&path)?;
    push_verified_directory(&mut pinned, path.clone(), drive)?;

    for component in components {
        let Component::Normal(part) = component else {
            return Err(WorkspaceError::InvalidRoot);
        };
        let component_name = part.to_string_lossy();
        if component_name.contains(':')
            || component_name.ends_with('.')
            || component_name.ends_with(' ')
        {
            return Err(WorkspaceError::InvalidRoot);
        }
        path.push(part);
        let handle = open_directory_handle(&path)?;
        push_verified_directory(&mut pinned, path.clone(), handle)?;
    }
    Ok(pinned)
}

#[cfg(windows)]
fn push_verified_directory(
    pinned: &mut Vec<(PathBuf, File, FileIdentity)>,
    path: PathBuf,
    handle: File,
) -> Result<(), WorkspaceError> {
    let identity = file_identity(&handle)?;
    if identity.attributes & FILE_ATTRIBUTE_DIRECTORY == 0
        || identity.attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
    {
        return Err(WorkspaceError::InvalidRoot);
    }
    pinned.push((path, handle, identity));
    Ok(())
}

#[cfg(windows)]
fn validate_file_handle(file: &File) -> Result<(), WorkspaceError> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    use std::os::windows::io::AsRawHandle;
    let success = unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) };
    if success == 0 {
        return Err(WorkspaceError::Io(io::Error::last_os_error()));
    }
    if info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0
        || info.nNumberOfLinks != 1
    {
        return Err(WorkspaceError::UnsafeFile);
    }
    let len = ((info.nFileSizeHigh as u64) << 32) | info.nFileSizeLow as u64;
    if len > MAX_NOTE_BYTES {
        return Err(WorkspaceError::TooLarge);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let project_root =
                fs::canonicalize(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
                    .expect("resolve project root");
            let base = project_root.join("cache/test-fixtures/workspace");
            fs::create_dir_all(&base).expect("create synthetic fixture base under project cache");
            let root = base.join(format!(
                "{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).expect("create synthetic fixture under project cache");
            Self(root)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../cache/test-fixtures/workspace");
            let candidate = fs::canonicalize(&self.0).expect("fixture still exists");
            let canonical_base = fs::canonicalize(base).expect("fixture base exists");
            assert!(
                candidate.starts_with(canonical_base),
                "cleanup confined to synthetic fixture"
            );
            fs::remove_dir_all(&self.0).expect("remove synthetic fixture");
        }
    }

    #[test]
    fn create_read_list_and_no_clobber() {
        let fixture = Fixture::new();
        let workspace = Workspace::new(fixture.0.clone()).unwrap();
        workspace.create_note("hello.md", "hai FAIRY").unwrap();
        assert_eq!(workspace.read("hello.md").unwrap(), "hai FAIRY");
        assert_eq!(workspace.list().unwrap(), vec!["hello.md"]);
        assert!(matches!(
            workspace.create_note("hello.md", "overwrite"),
            Err(WorkspaceError::AlreadyExists)
        ));
        assert_eq!(workspace.read("hello.md").unwrap(), "hai FAIRY");
    }

    #[test]
    fn rejects_path_syntax_and_devices() {
        for name in [
            "../x.md",
            "a/b.md",
            "a\\b.md",
            "x.md:stream",
            "CON.txt",
            "LPT1.md",
            ".hidden.md",
            "bad name.md",
            "UPPER.TXT",
            "x.csv",
        ] {
            assert!(
                matches!(validate_filename(name), Err(WorkspaceError::InvalidName)),
                "{name}"
            );
        }
    }

    #[test]
    fn rejects_non_absolute_root() {
        assert!(matches!(
            Workspace::new(PathBuf::from("relative")),
            Err(WorkspaceError::InvalidRoot)
        ));
    }

    #[test]
    fn rejects_non_utf8_existing_note() {
        let fixture = Fixture::new();
        fs::write(fixture.0.join("invalid.txt"), [0xff]).unwrap();
        let workspace = Workspace::new(fixture.0.clone()).unwrap();
        assert!(matches!(
            workspace.read("invalid.txt"),
            Err(WorkspaceError::InvalidUtf8)
        ));
    }

    #[cfg(windows)]
    #[test]
    fn rejects_root_and_ancestor_directory_symlinks_when_creation_is_available() {
        use std::os::windows::fs::symlink_dir;

        let fixture = Fixture::new();
        let base = fixture.0.parent().expect("fixture parent").to_path_buf();
        let link = base.join(format!("link-{}", std::process::id()));
        let target_child = fixture.0.join("child");
        fs::create_dir(&target_child).unwrap();
        match symlink_dir(&fixture.0, &link) {
            Ok(()) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::PermissionDenied | io::ErrorKind::Unsupported
                ) || error.raw_os_error() == Some(1314) =>
            {
                eprintln!("Fixture symlink dilewati: {error}");
                return;
            }
            Err(error) => panic!("could not create synthetic directory symlink: {error}"),
        }

        let root_rejected = matches!(
            Workspace::new(link.clone()),
            Err(WorkspaceError::InvalidRoot)
        );
        let ancestor_rejected = matches!(
            Workspace::new(link.join("child")),
            Err(WorkspaceError::InvalidRoot)
        );

        let candidate =
            fs::canonicalize(&link).expect("resolve link target for fixture scope check");
        let canonical_base = fs::canonicalize(&base).expect("resolve fixture base");
        assert!(candidate.starts_with(canonical_base));
        fs::remove_dir(&link).expect("remove synthetic symlink");
        assert!(root_rejected, "workspace root symlink must be rejected");
        assert!(ancestor_rejected, "ancestor symlink must be rejected");
    }
}
