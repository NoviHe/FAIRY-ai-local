#[cfg(windows)]
mod ocr;
mod telemetry;
mod uia;
mod workspace;

use std::{
    fmt,
    path::PathBuf,
    time::{Duration, Instant},
};

#[cfg(windows)]
pub use ocr::{Crop, OcrError, ocr_language, recognize_screenshot};
pub use telemetry::{SystemStatus, animations_enabled, system_status};
pub use workspace::{Workspace, WorkspaceError, validate_filename};

#[derive(Debug)]
pub enum ToolError {
    InvalidCommand,
    InvalidScope,
    Expired,
    Elevated,
    NeedsApproval,
    Unavailable,
    Workspace(WorkspaceError),
}

impl fmt::Display for ToolError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidCommand => {
                output.write_str("Perintah tidak dikenal atau argumen tidak valid. Gunakan /tools.")
            }
            Self::InvalidScope => {
                output.write_str("Workspace FAIRY tidak tersedia atau berada di luar scope.")
            }
            Self::Expired => output.write_str("Persetujuan kedaluwarsa. Minta aksi lagi."),
            Self::Elevated => {
                output.write_str("Aksi ini memerlukan FAIRY yang berjalan tanpa hak administrator.")
            }
            Self::NeedsApproval => {
                output.write_str("Aksi ini memerlukan konfirmasi di desktop FAIRY.")
            }
            Self::Unavailable => output.write_str("Tool Windows tidak tersedia."),
            Self::Workspace(error) => write!(output, "{error}"),
        }
    }
}

impl From<WorkspaceError> for ToolError {
    fn from(error: WorkspaceError) -> Self {
        Self::Workspace(error)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Help,
    Clock,
    Status,
    Ui,
    List,
    Read(String),
    Create { name: String, content: String },
    Open(AppId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppId {
    Notepad,
    Calculator,
    Explorer,
}

impl AppId {
    fn label(self) -> &'static str {
        match self {
            Self::Notepad => "Notepad",
            Self::Calculator => "Calculator",
            Self::Explorer => "File Explorer",
        }
    }
}

pub fn parse(input: &str) -> Result<Option<Command>, ToolError> {
    let input = input.trim();
    let Some(input) = input.strip_prefix('/') else {
        let plain = input.trim_end_matches('?').trim_end().to_ascii_lowercase();
        return Ok(match plain.as_str() {
            "jam berapa" | "sekarang jam berapa" | "jam berapa sekarang" => Some(Command::Clock),
            "status sistem" | "status komputer" => Some(Command::Status),
            _ => None,
        });
    };
    let (name, args) = input.split_once(char::is_whitespace).unwrap_or((input, ""));
    let args = args.trim();
    let command = match (name, args) {
        ("tools", "") => Command::Help,
        ("jam", "") => Command::Clock,
        ("status", "") => Command::Status,
        ("ui", "") => Command::Ui,
        ("file", "") => Command::List,
        ("baca", file) if simple_filename(file) => Command::Read(file.into()),
        ("catat", payload) => {
            let (file, text) = payload.split_once('|').ok_or(ToolError::InvalidCommand)?;
            let name = file.trim();
            let content = text.trim();
            if !simple_filename(name)
                || content.is_empty()
                || content.len() > 4096
                || content.contains('\0')
            {
                return Err(ToolError::InvalidCommand);
            }
            Command::Create {
                name: name.into(),
                content: content.into(),
            }
        }
        ("buka", "notepad") => Command::Open(AppId::Notepad),
        ("buka", "kalkulator") => Command::Open(AppId::Calculator),
        ("buka", "explorer") => Command::Open(AppId::Explorer),
        _ => return Err(ToolError::InvalidCommand),
    };
    Ok(Some(command))
}

fn simple_filename(name: &str) -> bool {
    validate_filename(name).is_ok()
}

pub fn workspace_root() -> Result<PathBuf, ToolError> {
    let exe = std::env::current_exe().map_err(|_| ToolError::InvalidScope)?;
    exe.ancestors()
        .skip(1)
        .find(|path| path.join("AGENTS.md").is_file() && path.join("Cargo.toml").is_file())
        .map(|path| path.join("workspace"))
        .ok_or(ToolError::InvalidScope)
}

pub enum Outcome {
    Output(String),
    Approval(PendingAction),
}

pub struct PendingAction {
    action: Effect,
    expires: Instant,
    detail: String,
}

enum Effect {
    Create {
        workspace: Workspace,
        name: String,
        content: String,
    },
    Open {
        app: AppId,
        executable: PathBuf,
        workspace: Option<(PathBuf, Workspace)>,
    },
}

impl PendingAction {
    pub fn preview(&self) -> &str {
        &self.detail
    }

    pub fn expires_at(&self) -> Instant {
        self.expires
    }

    pub fn confirm(self) -> Result<String, ToolError> {
        if Instant::now() >= self.expires {
            return Err(ToolError::Expired);
        }
        require_standard_token()?;
        match self.action {
            Effect::Create {
                workspace,
                name,
                content,
            } => {
                workspace.create_note(&name, &content)?;
                Ok(format!("Catatan dibuat: {name}"))
            }
            Effect::Open {
                app,
                executable,
                workspace,
            } => {
                // Explorer receives only the validated workspace path, never model or user argv.
                if let Some((_, scope)) = &workspace {
                    scope.verify_scope()?;
                }
                let mut command = std::process::Command::new(&executable);
                let directory = executable.parent().ok_or(ToolError::Unavailable)?;
                command.current_dir(directory);
                if let Some((root, _)) = &workspace {
                    command.arg(root);
                }
                command
                    .env_remove("LU_LOCAL_TOKEN")
                    .env_remove("OPENAI_API_KEY");
                let _process = command.spawn().map_err(|_| ToolError::Unavailable)?;
                drop(workspace);
                Ok(format!(
                    "Permintaan buka {} dikirim ke Windows.",
                    app.label()
                ))
            }
        }
    }
}

pub fn run(command: Command) -> Result<Outcome, ToolError> {
    run_in(command, workspace_root()?)
}

fn run_in(command: Command, workspace: PathBuf) -> Result<Outcome, ToolError> {
    let text = match command {
        Command::Help => "/jam, /status, /ui, /file, /baca <nama.txt>, /catat <nama.txt> | <isi>, /buka <notepad|kalkulator|explorer>".into(),
        Command::Clock => clock_wib(),
        Command::Status => {
            let root = workspace.parent().ok_or(ToolError::InvalidScope)?;
            format!("{}\n{}", clock_wib(), system_status(root))
        }
        Command::Ui => {
            require_standard_token()?;
            uia::own_controls().ok_or(ToolError::Unavailable)?
        }
        Command::List => {
            let files = Workspace::new(workspace)?.list()?;
            if files.is_empty() { "Workspace kosong.".into() } else { files.join("\n") }
        }
        Command::Read(name) => {
            let content = Workspace::new(workspace)?.read(&name)?;
            if content.len() <= 16_384 {
                content
            } else {
                format!("{}\n[Tampilan dibatasi 16 KiB.]", &content[..content.floor_char_boundary(16_384)])
            }
        }
        Command::Create { name, content } => {
            if !simple_filename(&name) || content.is_empty() || content.len() > 4096 || content.contains('\0') {
                return Err(ToolError::InvalidCommand);
            }
            let detail = format!("Buat catatan baru\nTujuan: {}\nIsi: {content}", workspace.join(&name).display());
            let scope = Workspace::new(workspace)?;
            return Ok(approval(Effect::Create { workspace: scope, name, content }, detail));
        }
        Command::Open(app) => {
            let executable = app_executable(app)?;
            let workspace = if app == AppId::Explorer {
                Some((workspace.clone(), Workspace::new(workspace)?))
            } else { None };
            let mut detail = format!("Buka {}\nProgram: {}", app.label(), executable.display());
            if let Some((root, _)) = &workspace { detail.push_str(&format!("\nFolder: {}", root.display())); }
            return Ok(approval(Effect::Open { app, executable, workspace }, detail));
        }
    };
    Ok(Outcome::Output(text))
}

fn clock_wib() -> String {
    let time = jiff::Timestamp::now().to_zoned(jiff::tz::TimeZone::fixed(jiff::tz::offset(7)));
    format!("{} WIB (Asia/Jakarta)", time.strftime("%Y-%m-%d %H:%M:%S"))
}

fn approval(action: Effect, detail: String) -> Outcome {
    Outcome::Approval(PendingAction {
        action,
        expires: Instant::now() + Duration::from_secs(120),
        detail,
    })
}

#[cfg(windows)]
fn require_standard_token() -> Result<(), ToolError> {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    let mut token = std::ptr::null_mut();
    // The pseudo process handle is borrowed. Close only the acquired token handle.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(ToolError::Unavailable);
    }
    let mut elevation = TOKEN_ELEVATION::default();
    let mut length = 0;
    let result = unsafe {
        let result = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        );
        CloseHandle(token);
        result
    };
    if result == 0 {
        Err(ToolError::Unavailable)
    } else if elevation.TokenIsElevated != 0 {
        Err(ToolError::Elevated)
    } else {
        Ok(())
    }
}

#[cfg(windows)]
fn app_executable(app: AppId) -> Result<PathBuf, ToolError> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::{
        GetSystemDirectoryW, GetWindowsDirectoryW,
    };
    let mut buffer = [0; 512];
    // Paths come from Windows, not an environment override or the executable search path.
    let length = unsafe {
        if app == AppId::Explorer {
            GetWindowsDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32)
        } else {
            GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32)
        }
    } as usize;
    if length == 0 || length >= buffer.len() {
        return Err(ToolError::Unavailable);
    }
    let folder = PathBuf::from(std::ffi::OsString::from_wide(&buffer[..length]));
    let name = match app {
        AppId::Explorer => "explorer.exe",
        AppId::Notepad => "notepad.exe",
        AppId::Calculator => "calc.exe",
    };
    let executable = folder.join(name);
    if executable.is_file() {
        Ok(executable)
    } else {
        Err(ToolError::Unavailable)
    }
}

#[cfg(not(windows))]
fn require_standard_token() -> Result<(), ToolError> {
    Err(ToolError::Unavailable)
}

#[cfg(not(windows))]
fn app_executable(_: AppId) -> Result<PathBuf, ToolError> {
    Err(ToolError::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_is_typed_and_never_treats_unknown_commands_as_chat() {
        assert_eq!(parse("hello").unwrap(), None);
        assert_eq!(parse("Sekarang jam berapa?").unwrap(), Some(Command::Clock));
        assert_eq!(parse("Jangan cek status sistem").unwrap(), None);
        assert_eq!(parse("/jam").unwrap(), Some(Command::Clock));
        assert_eq!(
            parse("/buka kalkulator").unwrap(),
            Some(Command::Open(AppId::Calculator))
        );
        for input in [
            "/buka cmd.exe",
            "/buka notepad & whoami",
            "/status lalu",
            "/baca ../data",
            "/baca note.txt:stream",
        ] {
            assert!(matches!(parse(input), Err(ToolError::InvalidCommand)));
        }
    }

    #[test]
    fn expires_before_any_process_launch() {
        let stale = PendingAction {
            action: Effect::Open {
                app: AppId::Notepad,
                executable: PathBuf::new(),
                workspace: None,
            },
            expires: Instant::now(),
            detail: "test".into(),
        };
        assert!(matches!(stale.confirm(), Err(ToolError::Expired)));
    }
}
