param(
    [switch]$Keyboard,
    [switch]$WorkspaceKeyboard,
    [switch]$MemoryKeyboard,
    [switch]$GamingPolicy,
    [switch]$DailyLoad,
    [switch]$Chat,
    [switch]$Essential,
    [switch]$HybridPreview,
    [switch]$HybridLivePreview,
    [switch]$HybridLiveSubmit,
    [switch]$HybridReconcileFixture,
    [switch]$Memory,
    [switch]$Tools,
    [switch]$Voice,
    [switch]$Reminders,
    [switch]$VerifyNotepadLaunch,
    [string]$InstallFixture,
    [switch]$PersistProfile,
    [switch]$PickModel,
    [switch]$EngineBusy,
    [switch]$EngineLifecycle,
    [switch]$EngineIdle,
    [switch]$EngineKnownGood,
    [switch]$EngineSwitch,
    [switch]$EngineSwitchFailure,
    [switch]$EngineCrashRecovery,
    [switch]$RestoreProfile,
    [switch]$VersionList,
    [ValidateRange(1000, 120000)]
    [int]$ForegroundTimeoutMs = 6000,
    [ValidateRange(96, 480)]
    [int]$MinimumDpi = 96,
    [ValidateSet('fairy-desktop.exe','fairy-desktop-redesign.exe')]
    [string]$DesktopExe = 'fairy-desktop.exe'
)

$ErrorActionPreference = 'Stop'
if ($MemoryKeyboard) { $Memory = $true }
if ($WorkspaceKeyboard) { $Essential = $true }
if ($HybridPreview) { $Essential = $true }
if ($HybridLiveSubmit -or $HybridReconcileFixture) { $HybridLivePreview = $true }
if ($HybridReconcileFixture -and (!$InstallFixture -or $HybridLiveSubmit)) {
    throw 'Reconciliation smoke requires an isolated fixture and excludes live submission.'
}
if ($EngineIdle) { $EngineLifecycle = $true }
if ($EngineKnownGood) { $Chat = $true }
if ($EngineCrashRecovery) { $EngineSwitch = $true }
if (($PersistProfile -or $PickModel -or $RestoreProfile -or $VersionList -or $EngineSwitchFailure) -and !$InstallFixture) { throw 'This smoke requires an isolated fixture.' }
if ($Essential -and ($Keyboard -or $Chat -or $Memory -or $Tools -or $Voice -or $Reminders)) {
    throw 'Use -Essential as a separate smoke run.'
}
if ($Reminders -and ($Voice -or $Chat -or $Keyboard -or $Tools -or $Memory)) {
    throw 'Use -Reminders as a separate smoke run.'
}
if ($VerifyNotepadLaunch -and !$Tools) { throw 'Use -VerifyNotepadLaunch with -Tools.' }
if ($Voice -and ($Chat -or $Keyboard -or $Tools -or $Memory)) { throw 'Use -Voice as a separate smoke run.' }
if (($Memory -or $Tools) -and ($Chat -or $Keyboard -or ($Memory -and $Tools))) {
    throw 'Use -Memory or -Tools as a separate smoke run.'
}
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class FairySmokeNative {
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool ScreenToClient(IntPtr hwnd, ref Point point);
    [DllImport("user32.dll", SetLastError=true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static extern bool PostMessage(IntPtr hwnd, uint message, UIntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")]
    public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")]
    public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll", SetLastError=true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static extern bool SetWindowPos(IntPtr hwnd, IntPtr insertAfter, int x, int y, int width, int height, uint flags);
    [DllImport("winsqlite3.dll")]
    private static extern int sqlite3_open_v2([MarshalAs(UnmanagedType.LPUTF8Str)] string path, out IntPtr db, int flags, IntPtr vfs);
    [DllImport("winsqlite3.dll")]
    private static extern int sqlite3_exec(IntPtr db, string sql, IntPtr callback, IntPtr arg, IntPtr error);
    [DllImport("winsqlite3.dll")]
    private static extern int sqlite3_close(IntPtr db);
    public static void CreateFixture(string path, bool includeReminder) {
        IntPtr db;
        var result = sqlite3_open_v2(path, out db, 6, IntPtr.Zero);
        try {
            if (result != 0) throw new Exception("Fixture SQLite open failed: " + result);
            result = sqlite3_exec(db, "CREATE TABLE memories (id INTEGER PRIMARY KEY AUTOINCREMENT, content TEXT NOT NULL, created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP, updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP); INSERT INTO memories(id, content) VALUES (2, 'Kucing sintetis');", IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
            if (result != 0) throw new Exception("Fixture SQLite seed failed: " + result);
            if (includeReminder) {
                result = sqlite3_exec(db, "CREATE TABLE reminders (id INTEGER PRIMARY KEY, title TEXT NOT NULL, due_utc INTEGER NOT NULL, delivered INTEGER NOT NULL); INSERT INTO reminders VALUES (1, 'Pengingat sintetis', 1704067200, 0);", IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
                if (result != 0) throw new Exception("Fixture reminder seed failed: " + result);
            }
        } finally {
            if (db != IntPtr.Zero) sqlite3_close(db);
        }
    }
}
'@

function Wait-Condition([scriptblock]$Condition, [string]$Failure, [int]$TimeoutMs = 6000) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        $result = & $Condition
        if ($result) { return $result }
        Start-Sleep -Milliseconds 100
    } while ($clock.ElapsedMilliseconds -lt $TimeoutMs)
    throw $Failure
}

function Send-OwnedMessage([IntPtr]$Handle, [uint32]$Message, [uint32]$Code = 0, [long]$Flags = 0) {
    if (![FairySmokeNative]::PostMessage($Handle, $Message, [UIntPtr]::new($Code), [IntPtr]::new($Flags))) {
        throw "PostMessage failed for message $Message."
    }
}

function Find-Node($Window, [string]$Name) {
    $property = [Windows.Automation.AutomationElement]::NameProperty
    $query = [Windows.Automation.PropertyCondition]::new($property, $Name)
    $Window.FindFirst([Windows.Automation.TreeScope]::Descendants, $query)
}

function Show-Tree($Window) {
    $nodes=$Window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
    foreach($node in $nodes){
        $current=$node.Current
        "{0} | {1} | Focusable={2} Focus={3}" -f $current.Name,$current.ControlType.ProgrammaticName,$current.IsKeyboardFocusable,$current.HasKeyboardFocus
    }
}

function Start-Fairy {
    $exe = Join-Path (Split-Path -Parent $PSScriptRoot) "target\debug\$DesktopExe"
    if ($GamingPolicy) {
        return Start-Process -FilePath $exe -ArgumentList '--gaming','--no-reminder-scheduler' -PassThru
    }
    if ($DailyLoad) {
        return Start-Process -FilePath $exe -ArgumentList '--no-reminder-scheduler' -PassThru
    }
    if ($InstallFixture) {
        $cache = (Resolve-Path -LiteralPath (Join-Path (Split-Path -Parent $PSScriptRoot) 'cache')).Path
        $fixture = (Resolve-Path -LiteralPath $InstallFixture).Path
        if (!(Split-Path -Leaf $fixture).StartsWith('fairy-install-ui-') -or
            (Split-Path -Parent $fixture) -ne $cache) {throw 'Invalid install fixture path.'}
        $appArgs = @('--no-reminder-scheduler')
        if ($HybridReconcileFixture) { $appArgs += '--hybrid-live' }
        elseif (!$EngineSwitchFailure) { $appArgs += '--essential' }
        Start-Process -FilePath (Join-Path $fixture 'fairy-desktop.exe') -ArgumentList $appArgs -PassThru
    }
    elseif ($HybridLivePreview) {
        Start-Process -FilePath $exe -ArgumentList '--hybrid-live','--no-reminder-scheduler' -PassThru
    }
    elseif ($Reminders) { Start-Process -FilePath (Join-Path $fixtureRoot 'fairy-desktop.exe') -PassThru }
    elseif ($Memory -or $Tools) { Start-Process -FilePath (Join-Path $fixtureRoot 'fairy-desktop.exe') -ArgumentList '--no-reminder-scheduler' -PassThru }
    elseif ($Chat -or $Voice -or $EngineBusy -or $EngineLifecycle -or $EngineSwitch) { Start-Process -FilePath $exe -ArgumentList '--no-reminder-scheduler' -PassThru }
    elseif ($Essential) {
        $appArgs = @('--essential','--no-reminder-scheduler')
        if ($HybridPreview) { $appArgs += '--hybrid-mock' }
        Start-Process -FilePath $exe -ArgumentList $appArgs -PassThru
    }
    else { Start-Process -FilePath $exe -ArgumentList '--smoke' -PassThru }
}

function Wait-Window($App) {
    return Wait-Condition {
        $App.Refresh()
        if ($App.HasExited) { throw "FAIRY exited with $($App.ExitCode) before creating a window." }
        if ($App.MainWindowTitle -eq 'FAIRY') { $App.MainWindowHandle }
    } 'FAIRY window did not appear.'
}

function Close-Fairy($App) {
    if (!$App.HasExited) {
        if (!$App.CloseMainWindow() -or !$App.WaitForExit(6000)) {
            throw 'FAIRY did not exit after closing its owned window.'
        }
    }
    if ($App.ExitCode -ne 0) { throw "FAIRY exit code $($App.ExitCode)." }
}

function Invoke-Node($Window, [string]$Name) {
    $nameCondition = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::NameProperty, $Name)
    $invokeCondition = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::IsInvokePatternAvailableProperty, $true)
    $buttonCondition = [Windows.Automation.AndCondition]::new($nameCondition, $invokeCondition)
    $node = Wait-Condition {
        $Window.FindFirst([Windows.Automation.TreeScope]::Descendants, $buttonCondition)
    } "Missing invokable control: $Name." 12000
    $node.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
}

function Get-MemoryWindow($App, [IntPtr]$Handle) {
    Wait-Condition {
        $element = [Windows.Automation.AutomationElement]::FromHandle($Handle)
        if ($element.Current.ProcessId -eq $App.Id -and (Find-Node $element 'Memory')) {
            $element
        }
    } 'FAIRY did not publish its memory navigation.' 12000
}

function Enter-Text($Window, [IntPtr]$Handle, [string]$Label, [string]$Text, [string]$Expected) {
    $node = Wait-Condition { Find-Node $Window $Label } "Missing input: $Label."
    $rect = $node.Current.BoundingRectangle
    $point = New-Object 'FairySmokeNative+Point'
    $point.X = [int]($rect.Left + $rect.Width / 2)
    $point.Y = [int]($rect.Top + $rect.Height / 2)
    if (![FairySmokeNative]::ScreenToClient($Handle, [ref]$point)) { throw 'ScreenToClient failed.' }
    $coordinates = ($point.Y -shl 16) -bor $point.X
    Send-OwnedMessage $Handle 0x200 0 $coordinates
    Send-OwnedMessage $Handle 0x201 1 $coordinates
    Send-OwnedMessage $Handle 0x202 0 $coordinates
    Start-Sleep -Milliseconds 250
    foreach ($character in $Text.ToCharArray()) {
        Send-OwnedMessage $Handle 0x102 ([uint32]$character) 1
    }
    $null = Wait-Condition {
        (Find-Node $Window $Label).GetCurrentPropertyValue(
            [Windows.Automation.ValuePattern]::ValueProperty
        ) -eq $Expected
    } "Expected text did not reach the $Label field."
}

if ($Memory -or $Tools -or $Reminders) {
    $root = Split-Path -Parent $PSScriptRoot
    $cache = [IO.Path]::GetFullPath((Join-Path $root 'cache'))
    $fixtureRoot = Join-Path $cache ('fairy-ui-fixture-' + [guid]::NewGuid().ToString('N'))
    if (![IO.Path]::GetFullPath($fixtureRoot).StartsWith($cache + '\', [StringComparison]::OrdinalIgnoreCase)) {
        throw 'Invalid fixture root.'
    }
    $legacy = Join-Path $fixtureRoot 'test-profile\ProjectFAIRY\data\memory.db'
    try {
        foreach ($dir in @((Split-Path -Parent $legacy), (Join-Path $fixtureRoot 'data'), (Join-Path $fixtureRoot 'backups'))) {
            $null = [IO.Directory]::CreateDirectory($dir)
        }
        [IO.File]::WriteAllText((Join-Path $fixtureRoot 'AGENTS.md'), 'Synthetic fixture')
        [IO.File]::WriteAllText((Join-Path $fixtureRoot 'Cargo.toml'), '# Synthetic fixture')
        foreach ($exe in 'fairy-cli.exe', 'fairy-desktop.exe') {
            Copy-Item -LiteralPath (Join-Path $root "target\debug\$exe") -Destination $fixtureRoot
        }
        if ($Tools) {
            $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
            $principal = [Security.Principal.WindowsPrincipal]::new($identity)
            $elevated = $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
            $workspace = Join-Path $fixtureRoot 'workspace'
            $null = [IO.Directory]::CreateDirectory($workspace)
            [IO.File]::WriteAllText((Join-Path $workspace 'seed.txt'), 'Isi sintetis lokal.')
            $app = Start-Fairy
            try {
                $handle = Wait-Window $app
                $window = Get-MemoryWindow $app $handle
                Enter-Text $window $handle 'Pesan' '/jam' '/jam'
                Invoke-Node $window 'Kirim'
                $null = Wait-Condition {
                    $nodes = $window.FindAll(
                        [Windows.Automation.TreeScope]::Descendants,
                        [Windows.Automation.Condition]::TrueCondition
                    )
                    foreach ($node in $nodes) {
                        if (([string]$node.Current.Name).EndsWith('WIB (Asia/Jakarta)')) { return $true }
                    }
                } 'Deterministic WIB tool did not render.'
                Enter-Text $window $handle 'Pesan' '/ui' '/ui'
                Invoke-Node $window 'Kirim'
                if ($elevated) {
                    $null = Wait-Condition {
                        Find-Node $window 'Aksi ini memerlukan FAIRY yang berjalan tanpa hak administrator.'
                    } 'Elevated UI Automation was not denied.'
                    'Elevated UI Automation correctly denied.'
                } else {
                    $null = Wait-Condition {
                        $nodes = $window.FindAll(
                            [Windows.Automation.TreeScope]::Descendants,
                            [Windows.Automation.Condition]::TrueCondition
                        )
                        foreach ($node in $nodes) {
                            if ($node.Current.Name -match 'UI FAIRY sendiri: [1-9]\d* tombol, [1-9]\d* input') {
                                return $true
                            }
                        }
                    } 'Read-only UIA did not report owned FAIRY controls.' 12000
                    'Standard-token read-only UI Automation passed.'
                }
                Enter-Text $window $handle 'Pesan' '/baca seed.txt' '/baca seed.txt'
                Invoke-Node $window 'Kirim'
                $prefix = 'FAIRY ' + [char]0x00B7 + ' '
                $null = Wait-Condition {
                    Find-Node $window ($prefix + 'Isi sintetis lokal.')
                } 'Workspace read did not render fixture content.'
                Enter-Text $window $handle 'Pesan' '/catat dibuat.txt | Teks persis' '/catat dibuat.txt | Teks persis'
                Invoke-Node $window 'Kirim'
                $preview = "Buat catatan baru`nTujuan: $(Join-Path $workspace 'dibuat.txt')`nIsi: Teks persis"
                $null = Wait-Condition { Find-Node $window $preview } 'Exact workspace approval preview missing.'
                Invoke-Node $window 'Tolak aksi lokal'
                $null = Wait-Condition { Find-Node $window 'Aksi lokal ditolak.' } 'Note denial did not finish.'
                if (Test-Path -LiteralPath (Join-Path $workspace 'dibuat.txt')) { throw 'Denial created a note.' }
                Enter-Text $window $handle 'Pesan' '/catat dibuat.txt | Teks persis' '/catat dibuat.txt | Teks persis'
                Invoke-Node $window 'Kirim'
                Invoke-Node $window 'Konfirmasi aksi lokal'
                if ($elevated) {
                    $null = Wait-Condition {
                        Find-Node $window 'Aksi ini memerlukan FAIRY yang berjalan tanpa hak administrator.'
                    } 'Elevated action was not denied.'
                    if (Test-Path -LiteralPath (Join-Path $workspace 'dibuat.txt')) { throw 'Elevated action created a note.' }
                    'Elevated note creation correctly denied.'
                } else {
                    $null = Wait-Condition { Test-Path -LiteralPath (Join-Path $workspace 'dibuat.txt') } 'Approved note was not created.'
                    if ([IO.File]::ReadAllText((Join-Path $workspace 'dibuat.txt')) -ne 'Teks persis') {
                        throw 'Created note content did not match approval.'
                    }
                    $null = Wait-Condition { Find-Node $window 'Tool lokal selesai.' } 'Approved note UI did not settle.'
                    'Standard-token note creation passed.'
                }
                Enter-Text $window $handle 'Pesan' '/buka notepad' '/buka notepad'
                Invoke-Node $window 'Kirim'
                Invoke-Node $window 'Tolak aksi lokal'
                $null = Wait-Condition { Find-Node $window 'Aksi lokal ditolak.' } 'App launch denial missing.'
                if ($VerifyNotepadLaunch) {
                    if ($elevated) { throw 'Notepad launch test requires an unelevated session.' }
                    $before = @(Get-Process notepad -ErrorAction SilentlyContinue | ForEach-Object Id)
                    Enter-Text $window $handle 'Pesan' '/buka notepad' '/buka notepad'
                    Invoke-Node $window 'Kirim'
                    Invoke-Node $window 'Konfirmasi aksi lokal'
                    $null = Wait-Condition {
                        Get-Process notepad -ErrorAction SilentlyContinue | Where-Object {
                            $_.Id -notin $before -and $_.SessionId -eq $app.SessionId -and $_.MainWindowHandle
                        } | Select-Object -First 1
                    } 'A new Notepad window was not observed.' 15000
                    'Standard-token Notepad launch passed. The Notepad window remains open.'
                }
            } finally { Close-Fairy $app }
            'WIB clock, workspace read, exact preview, deny, and privilege policy passed.'
            return
        }
        [FairySmokeNative]::CreateFixture($legacy, $Reminders.IsPresent)
        $start = [Diagnostics.ProcessStartInfo]::new()
        $start.FileName = Join-Path $fixtureRoot 'fairy-cli.exe'
        $start.Arguments = 'memory-migrate-legacy --approved'
        $start.EnvironmentVariables['LOCALAPPDATA'] = Join-Path $fixtureRoot 'test-profile'
        $start.UseShellExecute = $false
        $start.CreateNoWindow = $true
        $start.RedirectStandardOutput = $true
        $import = [Diagnostics.Process]::Start($start)
        $null = $import.StandardOutput.ReadToEnd()
        $import.WaitForExit()
        if ($import.ExitCode) { throw 'Synthetic fixture migration failed.' }
        $import.Dispose()

        if ($Reminders) {
            $app = Start-Fairy
            try {
                $handle = Wait-Window $app
                $window = Get-MemoryWindow $app $handle
                $null = Wait-Condition { Find-Node $window 'Pengingat & status (1)' } 'Overdue reminder was not notified after restart.' 18000
                Invoke-Node $window 'Pengingat & status (1)'
                $dot = [char]0x00B7
                $null = Wait-Condition { Find-Node $window "Jatuh tempo $dot 2024-01-01 07:00 $dot Pengingat sintetis" } 'Delivered reminder not shown in WIB.'
                $draft = '2090-06-01 14:00 | Jadwal sintetis'
                Enter-Text $window $handle 'Waktu WIB | Judul pengingat' $draft $draft
                Invoke-Node $window 'Tambah pengingat'
                $null = Wait-Condition { Find-Node $window 'Pengingat #2 tersimpan.' } 'Reminder not saved.'
            } finally { Close-Fairy $app }
            $app = Start-Fairy
            try {
                $handle = Wait-Window $app
                $window = Get-MemoryWindow $app $handle
                Invoke-Node $window 'Pengingat & status'
                $null = Wait-Condition { Find-Node $window "Terjadwal $dot 2090-06-01 14:00 $dot Jadwal sintetis" } 'Reminder not persisted after restart.'
                $null = Wait-Condition { Find-Node $window "Jatuh tempo $dot 2024-01-01 07:00 $dot Pengingat sintetis" } 'Delivered state not persisted.'
                Invoke-Node $window 'Kembali ke chat'
                $null = Wait-Condition { Find-Node $window 'Pengingat & status' } 'Overdue reminder was delivered twice.'
            } finally { Close-Fairy $app }
            'Reminder schedule, WIB, overdue delivery and restart persistence passed.'
            return
        }

        $app = Start-Fairy
        try {
            $handle = Wait-Window $app
            $window = Get-MemoryWindow $app $handle
            Invoke-Node $window 'Memory'
            Invoke-Node $window '#2 Kucing sintetis'
            Enter-Text $window $handle 'Isi catatan' ' edit' 'Kucing sintetis edit'
            if ($MemoryKeyboard) {
                $memoryKeySender = New-Object -ComObject WScript.Shell
                $null = $memoryKeySender.AppActivate($app.Id)
                $null = Wait-Condition {
                    [FairySmokeNative]::GetForegroundWindow() -eq $handle
                } 'Memory fixture did not get Windows foreground.' $ForegroundTimeoutMs
                (Find-Node $window 'Kembali ke chat').SetFocus()
                $seen = @()
                for ($step = 0; $step -lt 24; $step++) {
                    if ([FairySmokeNative]::GetForegroundWindow() -ne $handle) { throw 'Memory fixture lost Windows foreground.' }
                    if ((Find-Node $window 'Tinjau perubahan').Current.HasKeyboardFocus) { break }
                    $memoryKeySender.SendKeys('{TAB}')
                    Start-Sleep -Milliseconds 100
                    $seen += [Windows.Automation.AutomationElement]::FocusedElement.Current.Name
                }
                if (!(Find-Node $window 'Tinjau perubahan').Current.HasKeyboardFocus) {
                    throw "Tab did not reach the Memory preview button: $($seen -join ', ')."
                }
                $memoryKeySender.SendKeys('{ENTER}')
                'Memory Tab reached preview and Enter activated it.'
            } else {
                Invoke-Node $window 'Tinjau perubahan'
            }
            $null = Wait-Condition {
                Find-Node $window "Ubah catatan #2`nSebelum: Kucing sintetis`nSesudah: Kucing sintetis edit"
            } 'Edit preview did not show the exact before and after.'
            Invoke-Node $window 'Batal perubahan'
            $null = Wait-Condition { Find-Node $window '#2 Kucing sintetis' } 'Cancel changed the stored note.'
            Invoke-Node $window 'Tinjau perubahan'
            Invoke-Node $window 'Konfirmasi perubahan'
            $null = Wait-Condition { Find-Node $window '#2 Kucing sintetis edit' } 'Confirmed edit failed.'
            Invoke-Node $window 'Catatan baru'
            Enter-Text $window $handle 'Isi catatan' 'Catatan uji baru' 'Catatan uji baru'
            Invoke-Node $window 'Tinjau perubahan'
            Invoke-Node $window 'Konfirmasi perubahan'
            Invoke-Node $window '#3 Catatan uji baru'
            Invoke-Node $window 'Tinjau hapus'
            Invoke-Node $window 'Konfirmasi perubahan'
            $null = Wait-Condition {
                (Find-Node $window 'Perubahan memory tersimpan.') -and !(Find-Node $window '#3 Catatan uji baru')
            } 'Confirmed delete failed.'
        } finally { Close-Fairy $app }
        'Memory list, preview, cancel, add, edit and delete passed.'

        $app = Start-Fairy
        try {
            $handle = Wait-Window $app
            $window = Get-MemoryWindow $app $handle
            Invoke-Node $window 'Memory'
            $null = Wait-Condition { Find-Node $window '#2 Kucing sintetis edit' } 'Edited note did not survive restart.'
            if (Find-Node $window '#3 Catatan uji baru') { throw 'Deleted note returned after restart.' }
            Invoke-Node $window 'Kembali ke chat'
            Enter-Text $window $handle 'Pesan' 'Kucing' 'Kucing'
            Invoke-Node $window 'Cari memory untuk pesan'
            $null = Wait-Condition { Find-Node $window 'Kirim dengan memory' } 'Recall approval control missing.'
            $null = Wait-Condition { Find-Node $window 'Kucing sintetis edit' } 'Updated FTS5 preview missing.'
            if (!(Find-Node $window 'Kirim')) { throw 'Send without memory must remain available.' }
        } finally { Close-Fairy $app }
        'Memory persistence and opt-in FTS5 preview passed after restart. No inference request sent.'
    } finally {
        if (Test-Path -LiteralPath $fixtureRoot) {
            $resolved = (Resolve-Path -LiteralPath $fixtureRoot).Path
            $entry = Get-Item -LiteralPath $resolved -Force
            if (!$resolved.StartsWith($cache + '\', [StringComparison]::OrdinalIgnoreCase) -or
                ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                throw 'Unsafe fixture cleanup path.'
            }
            [IO.Directory]::Delete($resolved, $true)
        }
    }
    return
}

$app = Start-Fairy
try {
    $handle = Wait-Window $app
    $window = [Windows.Automation.AutomationElement]::FromHandle($handle)
    if ($DailyLoad) {
        $null = Get-Process steam,chrome -ErrorAction Stop
        if (!(Get-Process Discord,DiscordPTB -ErrorAction SilentlyContinue)) { throw 'Discord must be running.' }
        if (Get-NetTCPConnection -State Listen -LocalPort 8080 -ErrorAction SilentlyContinue) { throw 'Inference port must be idle.' }
        Start-Sleep -Seconds 3
        $draft = 'Berapa 2 + 2? Jawab hanya angka.'
        Enter-Text $window $handle 'Pesan' $draft $draft
        "RAM available before submit: $((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory) KiB."
        $timer = [Diagnostics.Stopwatch]::StartNew()
        Invoke-Node $window 'Kirim'
        $result = Wait-Condition {
            $names = $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition).Current.Name
            $names -match '^(Pekerjaan lokal ditunda|Resource Windows belum cukup|VRAM bebas.*(tidak cukup|minimum)|Dijawab dalam )'
        } 'Chat did not return a resource decision or reply.' 190000
        "Chat result after $($timer.ElapsedMilliseconds) ms: $result"
        Invoke-Node $window 'Sesi baru'
        Enter-Text $window $handle 'Pesan' '/jam' '/jam'
        Invoke-Node $window 'Kirim'
        $null = Wait-Condition {
            $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition).Current.Name -match 'WIB \(Asia/Jakarta\)'
        } 'Local clock did not respond under daily workload.'
        'Local clock passed with Steam, Discord and Chrome open.'
        return
    }
    if ($GamingPolicy) {
        $before = @(Get-NetTCPConnection -State Listen -LocalPort 8080 -ErrorAction SilentlyContinue)
        if ($before.Count) { throw 'Gaming smoke requires an idle inference port.' }
        $draft = 'Uji kebijakan Gaming.'
        Enter-Text $window $handle 'Pesan' $draft $draft
        Invoke-Node $window 'Kirim'
        $null = Wait-Condition { Find-Node $window 'Profil Gaming menunda chat lokal dan OCR.' } 'Gaming did not reject heavy inference.'
        Invoke-Node $window 'Sesi baru'
        Enter-Text $window $handle 'Pesan' '/jam' '/jam'
        Invoke-Node $window 'Kirim'
        $null = Wait-Condition {
            $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition).Current.Name -match 'WIB \(Asia/Jakarta\)'
        } 'Gaming did not preserve the local clock.'
        if (Get-NetTCPConnection -State Listen -LocalPort 8080 -ErrorAction SilentlyContinue) {
            throw 'Inference listener appeared during Gaming smoke.'
        }
        'Gaming blocked heavy inference and preserved the local clock.'
        return
    }
    if ($HybridLivePreview) {
        $draft = if ($HybridLiveSubmit) { 'Balas hanya dengan kata OK.' } else { 'Draf publik untuk verifikasi preview.' }
        $null = Wait-Condition { Find-Node $window 'Pesan' } 'Chat composer is missing.'
        foreach ($character in $draft.ToCharArray()) {
            Send-OwnedMessage $handle 0x102 ([uint32]$character) 1
        }
        $null = Wait-Condition {
            (Find-Node $window 'Pesan').GetCurrentPropertyValue(
                [Windows.Automation.ValuePattern]::ValueProperty
            ) -eq $draft
        } 'Live preview fixture did not reach composer.'
        Invoke-Node $window 'Agents'
        Invoke-Node $window 'Tinjau draf chat'
        $null = Wait-Condition {
            (Find-Node $window $draft) -and (Find-Node $window 'Kirim data publik ke 9Router')
        } 'Live confirmation did not show the reviewed draft.'
        if ($HybridReconcileFixture) {
            $fixtureMarker = Join-Path $InstallFixture 'cache/9router-in-flight.lock'
            $fixtureCli = Join-Path $InstallFixture 'fairy-cli.exe'
            if ((Get-Content -LiteralPath $fixtureMarker -TotalCount 1) -ne '1-2-3') {
                throw 'Expected the isolated uncertain attempt fixture.'
            }
            Invoke-Node $window 'Kirim data publik ke 9Router'
            $null = Wait-Condition {
                Find-Node $window 'Hasil 9Router belum pasti. Periksa log gateway sebelum rekonsiliasi.'
            } 'Desktop failed to report the uncertain fixture.'
            Invoke-Node $window 'Kembali ke Chat'
            Invoke-Node $window 'Sesi baru'
            foreach ($character in '/jam'.ToCharArray()) {
                Send-OwnedMessage $handle 0x102 ([uint32]$character) 1
            }
            $null = Wait-Condition {
                (Find-Node $window 'Pesan').GetCurrentPropertyValue(
                    [Windows.Automation.ValuePattern]::ValueProperty
                ) -eq '/jam'
            } 'Local clock request did not reach the composer.'
            Invoke-Node $window 'Kirim'
            $null = Wait-Condition {
                $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                    [Windows.Automation.Condition]::TrueCondition).Current.Name -match 'WIB \(Asia/Jakarta\)'
            } 'Local clock did not respond while 9Router was locked.'
            if ((Get-Content -LiteralPath $fixtureMarker -TotalCount 1) -ne '1-2-3') {
                throw 'Local work modified the uncertain gateway marker.'
            }
            Invoke-Node $window 'Agents'
            Invoke-Node $window 'Periksa status rekonsiliasi'
            $status = & $fixtureCli nine-router-reconciliation-status
            if ($LASTEXITCODE -or $status -notmatch '^id=1-2-3 started_unix_seconds=123') {
                throw 'CLI did not report the isolated attempt correctly.'
            }
            & $fixtureCli nine-router-reconcile 1-2-4 --confirmed-terminal
            if ($LASTEXITCODE -eq 0) { throw 'Mismatched confirmation cleared the marker.' }
            & $fixtureCli nine-router-reconcile 1-2-3 --confirmed-terminal
            if ($LASTEXITCODE) { throw 'Matching operator confirmation failed.' }
            Invoke-Node $window 'Periksa status rekonsiliasi'
            $null = Wait-Condition {
                Find-Node $window 'Slot 9Router bersih. Tinjau draf baru untuk mengirim.'
            } 'Desktop failed to refresh after confirmation.'
            if (Find-Node $window 'Kirim data publik ke 9Router') { throw 'Stale approval survived reconciliation.' }
            'Local clock passed while gateway was locked. Reconciliation rejected stale ID, accepted matching ID and did not replay.'
            return
        }
        if ($HybridLiveSubmit) {
            $listeners = @(Get-NetTCPConnection -State Listen -LocalPort 20128 -ErrorAction SilentlyContinue)
            if ($listeners.Count -ne 1 -or $listeners[0].LocalAddress -ne '127.0.0.1') {
                throw 'Expected one loopback-only 9Router listener.'
            }
            $marker = Join-Path (Split-Path -Parent $PSScriptRoot) 'cache/9router-in-flight.lock'
            if ((Test-Path -LiteralPath $marker) -and (Get-Item -LiteralPath $marker).Length -ne 0) {
                throw '9Router needs reconciliation before smoke.'
            }
            $clock = [Diagnostics.Stopwatch]::StartNew()
            Invoke-Node $window 'Kirim data publik ke 9Router'
            $null = Wait-Condition {
                foreach ($failure in @('Resource Governor menunda pekerjaan 9Router.',
                    '9Router gagal. Chat lokal tetap tersedia.',
                    'Hasil 9Router belum pasti. Periksa log gateway sebelum rekonsiliasi.')) {
                    if (Find-Node $window $failure) { throw $failure }
                }
                Find-Node $window 'Jawaban 9Router diterima.'
            } 'Live 9Router result did not appear.' 105000
            if (!(Find-Node $window 'OK') -and !(Find-Node $window 'OK.')) {
                throw '9Router returned text outside the expected fixture result.'
            }
            if ((Get-Item -LiteralPath $marker).Length -ne 0) { throw 'Live completion left an uncertain slot.' }
            "One 9Router live desktop request passed in $($clock.ElapsedMilliseconds) ms. Expected reply and clear slot verified."
            return
        }
        Invoke-Node $window 'Batalkan pengiriman'
        $null = Wait-Condition {
            Find-Node $window 'Pengiriman dibatalkan sebelum submit.'
        } 'Live preview cancellation did not close the request.'
        'Live opt-in preview and cancellation before submission passed.'
        return
    }
    if ($VersionList) {
        Invoke-Node $window 'Pengingat & status'
        Invoke-Node $window 'Lihat versi engine'
        $dot = ' ' + [char]0x00B7 + ' '
        $null = Wait-Condition {
            (Find-Node $window ("b13335" + $dot + "Paket dipin untuk llama.cpp")) -and
                (Find-Node $window ("b13336" + $dot + "Paket ditemukan, perlu verifikasi")) -and
                (Find-Node $window ("b13337" + $dot + "Paket tidak lengkap atau folder tidak valid"))
        } 'Version comparison rows missing.'
        'Pinned, unverified, and incomplete versions are shown separately.'
        return
    }
    if ($RestoreProfile) {
        $profileFile = Join-Path $InstallFixture 'config/engine-profile.json'
        Invoke-Node $window 'Pengingat & status'
        Invoke-Node $window 'Tinjau pemulihan profil'
        if ((Get-Content -LiteralPath $profileFile -Raw | ConvertFrom-Json).context -ne 'pressure') {
            throw 'Rollback preview changed the saved profile.'
        }
        Invoke-Node $window 'Terapkan Balanced'
        $label = 'Profil sesi berikutnya ' + [char]0x00B7 + ' Balanced'
        $null = Wait-Condition { Find-Node $window $label } 'Restored profile was not visible.'
        if ((Get-Content -LiteralPath $profileFile -Raw | ConvertFrom-Json).context -ne 'balanced') {
            throw 'Known-good profile was not restored.'
        }
        'Known-good comparison, preview, and explicit profile restore passed.'
        return
    }
    if ($EngineSwitchFailure) {
        Invoke-Node $window 'Pengingat & status'
        $null = Wait-Condition {
            $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition).Current.Name -match '^VRAM bebas.*MiB$'
        } 'Resources not sampled before version activation.'
        Invoke-Node $window 'Lihat versi engine'
        Invoke-Node $window 'Tinjau b13359'
        Invoke-Node $window 'Aktifkan b13359'
        $null = Wait-Condition {
            $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition).Current.Name -match '^Aktivasi b13359 gagal\. Pilihan tetap b13335\.'
        } 'Missing candidate did not preserve baseline selection.' 20000
        if (Get-NetTCPConnection -State Listen -LocalPort 8080 -ErrorAction SilentlyContinue) {
            throw 'Unexpected engine listener after candidate verification failure.'
        }
        'Missing candidate rejected before activation. Baseline selection preserved.'
        return
    }
    if ($EngineSwitch) {
        $listeners = { Get-NetTCPConnection -State Listen -LocalPort 8080 -ErrorAction SilentlyContinue }
        if (& $listeners) { throw 'Version switch requires an idle engine port.' }
        Invoke-Node $window 'Pengingat & status'
        $null = Wait-Condition {
            $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition).Current.Name -match '^VRAM bebas.*MiB$'
        } 'Resources not sampled before version activation.'
        Invoke-Node $window 'Lihat versi engine'
        foreach ($version in @('b13359', 'b13335')) {
            $readiness = "^Engine $version aktif\."
            if ($EngineCrashRecovery -and $version -eq 'b13335') {
                Invoke-Node $window 'Muat model lokal'
                $readiness = '^Model siap dalam .* detik\.$'
            } else {
                Invoke-Node $window "Tinjau $version"
                if (& $listeners) { throw 'Preview started the engine before confirmation.' }
                Invoke-Node $window "Aktifkan $version"
            }
            $null = Wait-Condition {
                $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                    [Windows.Automation.Condition]::TrueCondition).Current.Name -match $readiness
            } "Engine activation did not report readiness: $version." 175000
            $listener = @(& $listeners)
            if ($listener.Count -ne 1 -or $listener[0].LocalAddress -ne '127.0.0.1') { throw 'Expected one loopback listener.' }
            $engine = Get-Process -Id $listener[0].OwningProcess
            $expected = if ($version -eq 'b13359') { '*\llama-u4-b13359\verified-package\llama-server.exe' } else { '*\llama.cpp\b13335\llama-server.exe' }
            if ($engine.Path -notlike $expected) { throw "Wrong engine executable for $version." }
            if ($EngineCrashRecovery -and $version -eq 'b13359') {
                $null = $engine.Handle
                $owned = Get-CimInstance Win32_Process -Filter "ProcessId = $($engine.Id)"
                if (!$owned -or $owned.ParentProcessId -ne $app.Id -or $engine.HasExited) {
                    throw 'Crash fixture can only stop the verified child of its own desktop.'
                }
                $engine.Kill()
                if (!$engine.WaitForExit(10000)) { throw 'Crash fixture child did not exit.' }
                $null = Wait-Condition {
                    $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                        [Windows.Automation.Condition]::TrueCondition).Current.Name -match '^Engine b13359 gagal\. Pilihan dipulihkan ke b13335\.'
                } 'Unexpected exit did not restore baseline selection.' 45000
                $projectRoot = Split-Path -Parent $PSScriptRoot
                if ((& $listeners) -or (Get-Item -LiteralPath (Join-Path $projectRoot 'cache/lu-worker.lock')).Length -ne 0) {
                    throw 'Crashed candidate did not release the port and slot.'
                }
                "Owned candidate PID $($engine.Id) exited unexpectedly. Baseline selection recovered."
                continue
            }
            Invoke-Node $window 'Lepas model lokal'
            $null = Wait-Condition { Find-Node $window 'Engine lokal dilepas dan slot siap.' } 'Engine did not report verified release.' 45000
            if ((Get-Process -Id $engine.Id -ErrorAction SilentlyContinue) -or (& $listeners)) { throw 'Engine remained active after release.' }
            "Version $version activated via confirmed GUI action on PID $($engine.Id) and released."
        }
        return
    }
    if ($EngineLifecycle) {
        $listeners = { Get-NetTCPConnection -State Listen -LocalPort 8080 -ErrorAction SilentlyContinue }
        if (& $listeners) { throw 'Lifecycle smoke requires an idle engine port.' }
        Invoke-Node $window 'Pengingat & status'
        $nodes = {
            $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition)
        }
        $null = Wait-Condition {
            (& $nodes).Current.Name -match '^VRAM bebas.*MiB$'
        } 'Resources not sampled before lifecycle smoke.'
        $cycles = if ($EngineIdle) { 1 } else { 2 }
        for ($cycle = 1; $cycle -le $cycles; $cycle++) {
            Invoke-Node $window 'Muat model lokal'
            try {
                $ready = Wait-Condition {
                    (& $nodes).Current.Name -match '^Model siap dalam .* detik\.$'
                } 'Engine preload did not report readiness.' 120000
                $listener = @(& $listeners)
                if ($listener.Count -ne 1 -or $listener[0].LocalAddress -ne '127.0.0.1') {
                    throw 'Expected one loopback listener after preload.'
                }
                $engineProcessId = $listener[0].OwningProcess
                "Cycle $cycle preload PID ${engineProcessId}: $ready"
                if ($EngineIdle) {
                    $idleClock = [Diagnostics.Stopwatch]::StartNew()
                    $null = Wait-Condition {
                        !(Get-Process -Id $engineProcessId -ErrorAction SilentlyContinue) -and !(& $listeners)
                    } 'Owned engine did not unload automatically.' 335000
                    if ($idleClock.Elapsed.TotalSeconds -lt 295) {
                        throw "Owned engine exited prematurely after $($idleClock.Elapsed.TotalSeconds) seconds."
                    }
                    $root = Split-Path -Parent $PSScriptRoot
                    $slotPath = Join-Path $root 'cache/lu-worker.lock'
                    $null = Wait-Condition {
                        (Get-Item -LiteralPath $slotPath).Length -eq 0
                    } 'Idle unload did not clear the slot after GPU cleanup.' 25000
                    "Idle unload verified after $([math]::Round($idleClock.Elapsed.TotalSeconds, 1)) seconds. PID exited, port empty, slot clear."
                    return
                }
                Invoke-Node $window 'Lepas model lokal'
                $null = Wait-Condition {
                    Find-Node $window 'Engine lokal dilepas dan slot siap.'
                } 'Engine did not report verified release.' 45000
                $null = Wait-Condition {
                    !(Get-Process -Id $engineProcessId -ErrorAction SilentlyContinue) -and !(& $listeners)
                } 'Released process or listener remains.' 10000
                "Cycle $cycle released PID $engineProcessId and cleared port 8080."
            } catch {
                Show-Tree $window
                throw
            }
        }
        return
    }
    if ($EngineBusy) {
        $listener = Get-NetTCPConnection -State Listen -LocalPort 8080 -ErrorAction Stop |
            Where-Object LocalAddress -eq '127.0.0.1' | Select-Object -First 1
        if (!$listener) { throw 'Busy smoke requires an existing loopback engine.' }
        Invoke-Node $window 'Pengingat & status'
        $null = Wait-Condition {
            $nodes = $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition)
            @($nodes | Where-Object { $_.Current.Name -match '^VRAM bebas.*MiB$' }).Count -gt 0
        } 'Resources not sampled before engine control smoke.'
        Invoke-Node $window 'Muat model lokal'
        try {
            $null = Wait-Condition { Find-Node $window 'Slot kerja lokal masih dipakai.' } 'Engine preload did not report competing work.'
        } catch {
            Show-Tree $window
            throw
        }
        $after = @(Get-NetTCPConnection -State Listen -LocalPort 8080 -ErrorAction Stop)
        if ($after.Count -ne 1 -or $after[0].OwningProcess -ne $listener.OwningProcess) {
            throw 'Preload changed the existing engine.'
        }
        'Desktop preload rejected competing inference and preserved the existing PID.'
        return
    }
    if ($PickModel) {
        $profileFile = Join-Path $InstallFixture 'config/engine-profile.json'
        Invoke-Node $window 'Pengingat & status'
        Invoke-Node $window 'Pilih GGUF'
        $null = Wait-Condition {
            $nodes = $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition)
            $names = @($nodes | ForEach-Object { $_.Current.Name })
            ($names -match 'mmproj.gguf.*Proyektor visual') -and
                (@($names | Where-Object { $_ -eq 'Tinjau model Qwen' }).Count -eq 1)
        } 'The projector was not distinguished from the chat model.'
        Invoke-Node $window 'Tinjau model Qwen'
        if (Test-Path -LiteralPath $profileFile) { throw 'Model preview wrote a preference.' }
        Invoke-Node $window 'Terapkan model Qwen'
        $null = Wait-Condition { Test-Path -LiteralPath $profileFile } 'Verified selection was not saved.' 150000
        $saved = Get-Content -LiteralPath $profileFile -Raw | ConvertFrom-Json
        if ($saved.model -notmatch '^qwen35') { throw 'Unexpected saved model.' }
        'GGUF catalog, projector exclusion, preview, SHA-256, and saved selection passed.'
        return
    }
    if ($PersistProfile) {
        if (!$InstallFixture) { throw 'Profile persistence smoke requires an isolated fixture.' }
        $profileFile = Join-Path $InstallFixture 'config/engine-profile.json'
        $balanced = 'Profil sesi berikutnya ' + [char]0x00B7 + ' Balanced'
        $pressure = 'Profil sesi berikutnya ' + [char]0x00B7 + ' Pressure'
        Invoke-Node $window 'Pengingat & status'
        Invoke-Node $window 'Tinjau Pressure'
        if (!(Find-Node $window $balanced) -or (Test-Path -LiteralPath $profileFile)) { throw 'Preview persisted the profile without applying.' }
        Invoke-Node $window 'Terapkan Pressure'
        $null = Wait-Condition { (Find-Node $window $pressure) -and (Test-Path -LiteralPath $profileFile) } 'Pressure profile was not written.'
        if ((Get-Content -LiteralPath $profileFile -Raw | ConvertFrom-Json).context -ne 'pressure') { throw 'Persisted Pressure value incorrect.' }
        Close-Fairy $app
        $app = Start-Fairy
        $handle = Wait-Window $app
        $window = [Windows.Automation.AutomationElement]::FromHandle($handle)
        Invoke-Node $window 'Pengingat & status'
        $null = Wait-Condition { Find-Node $window $pressure } 'Pressure profile did not survive restart.'
        Invoke-Node $window 'Tinjau Balanced'
        Invoke-Node $window 'Terapkan Balanced'
        $null = Wait-Condition { Find-Node $window $balanced } 'Could not replace the saved profile.'
        if ((Get-Content -LiteralPath $profileFile -Raw | ConvertFrom-Json).context -ne 'balanced') { throw 'Persisted Balanced value incorrect.' }
        'Profile preview, atomic replacement, and reload after restart passed.'
        return
    }
    if ($InstallFixture) {
        $destination = Join-Path $InstallFixture 'engines/llama.cpp/b13335'
        if (Test-Path -LiteralPath $destination) { throw 'Install fixture already has a published package.' }
        Invoke-Node $window 'Pengingat & status'
        Invoke-Node $window 'Preview instalasi'
        Invoke-Node $window 'Siapkan pemasangan b13335'
        if (Test-Path -LiteralPath $destination) { throw 'Preview published the engine before confirmation.' }
        Invoke-Node $window 'Konfirmasi pasang b13335'
        $packageLabel = 'Paket llama.cpp b13335 ' + [char]0x00B7 + ' Ditemukan'
        $null = Wait-Condition {
            (Test-Path -LiteralPath $destination) -and (Find-Node $window $packageLabel)
        } 'Confirmed desktop installation did not publish the package.' 90000
        if ((Get-ChildItem -LiteralPath $destination -File).Count -ne 56) { throw 'Published package incomplete.' }
        if (Find-Node $window 'Siapkan pemasangan b13335') { throw 'Install remained available after publish.' }
        'GPUI preview, explicit confirmation, and installed state passed.'
        return
    }
    if ($Voice) {
        Invoke-Node $window 'Kontrol suara'
        Invoke-Node $window 'Mute mikrofon'
        $null = Wait-Condition { Find-Node $window 'Mikrofon dimute.' } 'Microphone mute status missing.'
        Invoke-Node $window 'Rekam suara'
        Start-Sleep -Milliseconds 250
        if (!(Find-Node $window 'Mikrofon dimute.') -or (Find-Node $window 'Selesai merekam')) {
            throw 'Muted recording was allowed.'
        }
        Invoke-Node $window 'Buka mute mikrofon'
        $null = Wait-Condition { Find-Node $window 'Mikrofon siap.' } 'Unmute status missing.'
        $null = Wait-Condition { Find-Node $window 'Bacakan jawaban' } 'Playback control missing.'
        'Voice controls and mute gating passed. No microphone recording.'
        return
    }
    $dpi = [FairySmokeNative]::GetDpiForWindow($handle)
    "FAIRY window opened. DPI: $dpi."
    if ($dpi -lt $MinimumDpi) { throw "FAIRY DPI $dpi is below the requested minimum $MinimumDpi." }
    $inputLabel = if ($Chat -or $Essential) { 'Pesan' } else { 'Teks uji' }
    $inputNode = Wait-Condition { Find-Node $window $inputLabel } 'Input missing from UI Automation.'
    if ($Keyboard -or $WorkspaceKeyboard) {
        $shell = New-Object -ComObject WScript.Shell
        $null = $shell.AppActivate($app.Id)
        $null = Wait-Condition { [FairySmokeNative]::GetForegroundWindow() -eq $handle } 'The owned FAIRY window did not become foreground.' $ForegroundTimeoutMs
    }
    $rect = $inputNode.Current.BoundingRectangle
    $point = New-Object 'FairySmokeNative+Point'
    $point.X = [int]($rect.Left + $rect.Width / 2)
    $point.Y = [int]($rect.Top + $rect.Height / 2)
    if (![FairySmokeNative]::ScreenToClient($handle, [ref]$point)) { throw 'ScreenToClient failed.' }
    $coordinates = ($point.Y -shl 16) -bor $point.X
    Send-OwnedMessage $handle 0x200 0 $coordinates
    Send-OwnedMessage $handle 0x201 1 $coordinates
    Send-OwnedMessage $handle 0x202 0 $coordinates
    Start-Sleep -Milliseconds 300
    Show-Tree $window
    if ($Essential) {
        if ($WorkspaceKeyboard) {
            $targets = [ordered]@{
                Agents = 'Kembali ke Chat'
                Settings = 'Idle'
                System = 'Kembali ke Chat'
                'AI Engine' = 'Preview instalasi'
                Automation = 'Tambah pengingat'
                Chat = 'Kirim'
            }
            foreach ($page in $targets.Keys) {
                Invoke-Node $window $page
                Start-Sleep -Milliseconds 250
                $seen = @()
                $expected = $targets[$page]
                for ($i = 0; $i -lt 24 -and $expected -notin $seen; $i++) {
                    if ([FairySmokeNative]::GetForegroundWindow() -ne $handle) { throw 'FAIRY lost keyboard foreground.' }
                    $shell.SendKeys('{TAB}')
                    Start-Sleep -Milliseconds 100
                    $seen += [Windows.Automation.AutomationElement]::FocusedElement.Current.Name
                }
                if ($expected -notin $seen) { throw "Tab did not reach $expected in ${page}: $($seen -join ', ')." }
                "Keyboard Tab reached $expected in $page."
                if ($page -eq 'AI Engine') { Invoke-Node $window 'Kembali ke Chat' }
            }
            return
        }
        $heading = 'Siap ' + [char]0x2022 + ' Essential'
        $null = Wait-Condition { Find-Node $window $heading } 'Essential mode status missing.'
        $null = Wait-Condition { Find-Node $window 'Cek kondisi PC' } 'FAIRY Blue shortcut missing.'
        Invoke-Node $window 'Lihat file workspace'
        $null = Wait-Condition {
            (Find-Node $window 'Pesan').GetCurrentPropertyValue(
                [Windows.Automation.ValuePattern]::ValueProperty
            ) -eq '/file'
        } 'Shortcut did not populate the draft.'
        Invoke-Node $window 'Sesi baru'
        $null = Wait-Condition {
            !( (Find-Node $window 'Pesan').GetCurrentPropertyValue(
                [Windows.Automation.ValuePattern]::ValueProperty
            ) )
        } 'Draft did not clear after reset.'
        if ($HybridPreview) {
            $blockedDraft = 'API key: synthetic-fixture'
            foreach ($character in $blockedDraft.ToCharArray()) {
                Send-OwnedMessage $handle 0x102 ([uint32]$character) 1
            }
            $null = Wait-Condition {
                (Find-Node $window 'Pesan').GetCurrentPropertyValue(
                    [Windows.Automation.ValuePattern]::ValueProperty
                ) -eq $blockedDraft
            } 'Sensitive draft fixture did not reach composer.'
            Invoke-Node $window 'Agents'
            Invoke-Node $window 'Tinjau draf chat'
            $null = Wait-Condition {
                Find-Node $window 'Draf diblokir karena memuat pola data sensitif.'
            } 'Sensitive draft was not blocked.'
            if (Find-Node $window 'Setujui sebagai data publik') { throw 'Blocked draft exposed approval.' }
            Invoke-Node $window 'Kembali ke Chat'
            Invoke-Node $window 'Sesi baru'
            $draft = 'Draf publik FAIRY untuk fixture.'
            foreach ($character in $draft.ToCharArray()) {
                Send-OwnedMessage $handle 0x102 ([uint32]$character) 1
            }
            $null = Wait-Condition {
                (Find-Node $window 'Pesan').GetCurrentPropertyValue(
                    [Windows.Automation.ValuePattern]::ValueProperty
                ) -eq $draft
            } 'Draft fixture did not reach composer.'
            Invoke-Node $window 'Agents'
            if (Find-Node $window 'Setujui sebagai data publik') { throw 'Approval visible before review.' }
            Invoke-Node $window 'Tinjau draf chat'
            $null = Wait-Condition { Find-Node $window $draft } 'Reviewed user draft was not visible.'
            Invoke-Node $window 'Tolak simulasi'
            $null = Wait-Condition { Find-Node $window 'Simulasi ditolak.' } 'Mock denial was not recorded.'
            Invoke-Node $window 'Tinjau draf chat'
            Invoke-Node $window 'Setujui sebagai data publik'
            $null = Wait-Condition { Find-Node $window 'Simulasi selesai. Jawaban OK.' } 'Mock dispatch did not complete.'
            if (Find-Node $window 'Setujui sebagai data publik') { throw 'Consumed approval remained available.' }
            Invoke-Node $window 'Kembali ke Chat'
            Invoke-Node $window 'Sesi baru'
            'Mock Hybrid user draft, denial, and one-shot approval passed.'
        }
        foreach ($character in '/jam'.ToCharArray()) {
            Send-OwnedMessage $handle 0x102 ([uint32]$character) 1
        }
        Send-OwnedMessage $handle 0x100 13 0x001C0001
        Send-OwnedMessage $handle 0x101 13 0xC01C0001
        $null = Wait-Condition {
            $nodes = $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition)
            foreach ($node in $nodes) {
                if ($node.Current.Name -match 'WIB \(Asia/Jakarta\)') { return $true }
            }
        } 'Essential mode did not render the deterministic clock.'
        if ($window.Current.BoundingRectangle.Width -lt 900) { throw 'Default chat window is narrower than expected.' }
        Invoke-Node $window 'Fokus baca'
        $null = Wait-Condition {
            (Find-Node $window 'Kembali ke chat') -and !(Find-Node $window 'Pesan')
        } 'Reading mode did not hide the composer.'
        $null = Wait-Condition {
            $nodes = $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition)
            foreach ($node in $nodes) {
                if ($node.Current.Name -match 'WIB \(Asia/Jakarta\)' -and $node.Current.BoundingRectangle.Height -gt 0) {
                    return $true
                }
            }
        } 'Reading mode did not keep the answer visible.'
        Invoke-Node $window 'Kembali ke chat'
        $null = Wait-Condition { Find-Node $window 'Pesan' } 'Composer did not return.'
        'Essential desktop rendered the deterministic clock and passed reading-mode smoke.'
        Invoke-Node $window 'Sidebar'
        $null = Wait-Condition { !(Find-Node $window 'Chat') } 'Sidebar did not collapse.'
        Invoke-Node $window 'Sidebar'
        $null = Wait-Condition { Find-Node $window 'Chat' } 'Sidebar did not reopen.'
        if (!(Find-Node $window 'Status lokal')) { Invoke-Node $window 'Inspector' }
        $null = Wait-Condition { Find-Node $window 'Status lokal' } 'Inspector did not open.'
        Invoke-Node $window 'Inspector'
        Invoke-Node $window 'Compact Assistant'
        $null = Wait-Condition {
            (Find-Node $window 'Kembali ke workspace') -and
                $window.Current.BoundingRectangle.Width -lt 800
        } 'Compact Assistant did not resize the existing window.'
        $null = Wait-Condition {
            $nodes = $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition)
            @($nodes | Where-Object { $_.Current.Name -match 'WIB \(Asia/Jakarta\)' }).Count -gt 0
        } 'Compact Assistant lost the existing conversation.'
        Invoke-Node $window 'Kembali ke workspace'
        $null = Wait-Condition { $window.Current.BoundingRectangle.Width -ge 900 } 'Workspace size did not return.'
        'FAIRY Blue inspector and same-window Compact Assistant passed.'
        Invoke-Node $window 'Agents'
        $null = Wait-Condition {
            $dot = ' ' + [char]0x00B7 + ' '
            (Find-Node $window ("Codex CLI" + $dot + "Belum tersedia pada build ini")) -and
            (Find-Node $window ("AGY" + $dot + "Belum tersedia pada build ini")) -and
            (Find-Node $window ("9Router" + $dot + "Belum tersedia pada build ini"))
        } 'Provider availability rows missing.'
        if (Find-Node $window 'Kirim') { throw 'Chat composer leaked into Agents.' }
        if (!$HybridPreview -and (Find-Node $window 'Tinjau draf chat')) {
            throw 'Hybrid mock controls leaked into normal Essential mode.'
        }
        Invoke-Node $window 'System'
        $null = Wait-Condition { Find-Node $window 'Status lokal' } 'System did not show local status.'
        Invoke-Node $window 'AI Engine'
        $packageLabel = 'Paket llama.cpp b13335 ' + [char]0x00B7 + ' Ditemukan'
        $null = Wait-Condition { Find-Node $window $packageLabel } 'AI Engine did not show the pinned package.'
        Invoke-Node $window 'Settings'
        $null = Wait-Condition { Find-Node $window 'Mute mikrofon' } 'Settings did not show existing voice controls.'
        foreach ($state in @('Listening', 'Thinking', 'Speaking', 'Executing', 'Error', 'Idle')) {
            Invoke-Node $window $state
        }
        Invoke-Node $window 'Matikan animasi avatar'
        $null = Wait-Condition { Find-Node $window 'Aktifkan animasi avatar' } 'Avatar motion toggle did not turn off.'
        Invoke-Node $window 'Aktifkan animasi avatar'
        'Core State Preview controls passed.'
        Invoke-Node $window 'Kembali ke Chat'
        $null = Wait-Condition { Find-Node $window 'Pesan' } 'Failed to return to the chat composer.'
        Invoke-Node $window 'Automation'
        $null = Wait-Condition { Find-Node $window 'Tambah pengingat' } 'Automation did not open reminders.'
        Invoke-Node $window 'Chat'
        $null = Wait-Condition { Find-Node $window 'Pesan' } 'Failed to leave the Automation page.'
        $originalBounds = $window.Current.BoundingRectangle
        foreach ($size in @(@(1280,800), @(960,600))) {
            $width, $height = $size
            if (![FairySmokeNative]::SetWindowPos($handle, [IntPtr]::Zero, 0, 0, $width, $height, 0x16)) {
                throw "Could not resize FAIRY to $width x $height."
            }
            $null = Wait-Condition {
                $bounds = $window.Current.BoundingRectangle
                $inputBounds = (Find-Node $window 'Pesan').Current.BoundingRectangle
                $sendBounds = (Find-Node $window 'Kirim').Current.BoundingRectangle
                [Math]::Abs($bounds.Width - $width) -le 16 -and
                    [Math]::Abs($bounds.Height - $height) -le 16 -and
                    $inputBounds.Width -gt 0 -and $sendBounds.Width -gt 0 -and
                    $bounds.Contains($inputBounds) -and $bounds.Contains($sendBounds)
            } "Composer or send control outside the $width x $height window."
            "Chat composer and send control fit at $width x $height, DPI $dpi."
        }
        if (![FairySmokeNative]::SetWindowPos($handle, [IntPtr]::Zero, 0, 0, [int]$originalBounds.Width, [int]$originalBounds.Height, 0x16)) {
            throw 'Could not restore FAIRY window size after the layout checks.'
        }
        'Workspace navigation, provider availability, System, AI Engine, Settings, and Automation passed.'
        Invoke-Node $window 'Pengingat & status'
        $packageLabel = 'Paket llama.cpp b13335 ' + [char]0x00B7 + ' Ditemukan'
        $null = Wait-Condition { Find-Node $window $packageLabel } 'Installed engine inventory missing.'
        $null = Wait-Condition {
            $nodes = $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition)
            $names = @($nodes | ForEach-Object { $_.Current.Name })
            ($names -match 'GGUF terkonfigurasi.*Q5_K_M.gguf') -and ($names -match '^VRAM bebas')
        } 'GGUF or VRAM inventory row missing.'
        if (Test-Path -LiteralPath (Join-Path (Split-Path -Parent $PSScriptRoot) 'configengine-registry.json')) {
            $registryLabel = 'Registry ' + [char]0x00B7 + ' Tercatat dan diverifikasi saat registrasi'
            $null = Wait-Condition { Find-Node $window $registryLabel } 'Verified registry status missing.'
        }
        'Read-only Engine inventory passed.'
        Invoke-Node $window 'Preview instalasi'
        $null = Wait-Condition {
            $nodes = $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition)
            $names = @($nodes | ForEach-Object { $_.Current.Name })
            ($names -match 'b13335.*56 file') -and ($names -match '844178541 byte')
        } 'Package install preview missing.'
        Invoke-Node $window 'Tutup preview instalasi'
        'Pinned package installation preview passed.'
        Invoke-Node $window 'Kembali ke chat'
        if (![FairySmokeNative]::SetWindowPos($handle, [IntPtr]::Zero, 0, 0, 960, 600, 0x16)) {
            throw 'Could not resize the engine preview fixture.'
        }
        Invoke-Node $window 'AI Engine'
        Invoke-Node $window 'Preview instalasi'
        $null = Wait-Condition {
            $names = $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition).Current.Name
            ($names -match 'b13335.*56 file') -and ($names -match '844178541 byte')
        } 'Package metadata missing in the 960 x 600 AI Engine page.'
        'AI Engine package preview metadata passed at 960 x 600.'
        return
    }
    if ($Chat) {
        $answerPrefix = 'FAIRY ' + [char]0x00B7 + ' '
        $heading = $answerPrefix + 'llama.cpp CUDA'
        $prompt = if ($EngineKnownGood) { 'Berapa 2 + 2? Jawab hanya angka.' } else { 'Jawab singkat: FAIRY siap.' }
        foreach ($character in $prompt.ToCharArray()) {
            Send-OwnedMessage $handle 0x102 ([uint32]$character) 1
        }
        $null = Wait-Condition {
            (Find-Node $window $inputLabel).GetCurrentPropertyValue(
                [Windows.Automation.ValuePattern]::ValueProperty
            ) -eq $prompt
        } 'Synthetic chat prompt did not reach the edit control.'
        $invoke = [Windows.Automation.InvokePattern]::Pattern
        (Find-Node $window 'Kirim').GetCurrentPattern($invoke).Invoke()
        $waitingLabel = 'FAIRY sedang menyiapkan jawaban' + [char]0x2026
        $null = Wait-Condition { Find-Node $window $waitingLabel } 'Chat waiting indicator missing.'
        $null = Wait-Condition {
            $nodes = $window.FindAll(
                [Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition
            )
            foreach ($node in $nodes) {
                $name = [string]$node.Current.Name
                if ($name -match '^Resource Windows belum cukup|^VRAM bebas') { throw $name }
                if ($name.StartsWith($answerPrefix) -and $name -ne $heading) {
                    return $true
                }
            }
        } 'FAIRY did not render a local llama.cpp answer.' 190000
        $null = Wait-Condition {
            $nodes = $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition)
            foreach ($node in $nodes) {
                if ($node.Current.Name -match '^Dijawab dalam [0-9]+,[0-9] detik$') { return $true }
            }
        } 'Answer duration missing.'
        if (Find-Node $window $waitingLabel) { throw 'Chat waiting indicator remained after answer.' }
        'Chat waiting indicator and answer duration passed.'
        'Desktop chat rendered a local llama.cpp answer.'
        if ($EngineKnownGood) {
            $recordPath = Join-Path (Split-Path -Parent $PSScriptRoot) 'config/engine-last-known-good.json'
            $recordFile = Get-Item -LiteralPath $recordPath
            $record = Get-Content -LiteralPath $recordPath -Raw | ConvertFrom-Json
            if ($recordFile.LastWriteTimeUtc -lt $app.StartTime.ToUniversalTime() -or
                !$record.version -or !$record.model -or $record.effective_context -notin @(2048, 4096)) {
                throw 'Chat did not write fresh known-good engine metadata.'
            }
            Invoke-Node $window 'Pengingat & status'
            $null = Wait-Condition { Find-Node $window 'Tinjau pemulihan profil' } 'Engine Manager did not expose the new known-good profile.'
            "Known-good recorded and visible: version=$($record.version) profile=$($record.context) context=$($record.effective_context) model=$($record.model)."
            Invoke-Node $window 'Lepas model lokal'
            $null = Wait-Condition { Find-Node $window 'Engine lokal dilepas dan slot siap.' } 'Engine did not release after known-good smoke.' 45000
            return
        }
        $firstEngine = Get-NetTCPConnection -State Listen -LocalPort 8080 -ErrorAction Stop |
            Where-Object LocalAddress -eq '127.0.0.1' | Select-Object -First 1 -ExpandProperty OwningProcess
        $prompt = 'Berapa 19 + 27? Jawab hanya angka.'
        $rect = (Find-Node $window $inputLabel).Current.BoundingRectangle
        $point.X = [int]($rect.Left + $rect.Width / 2)
        $point.Y = [int]($rect.Top + $rect.Height / 2)
        if (![FairySmokeNative]::ScreenToClient($handle, [ref]$point)) { throw 'Could not locate warm composer.' }
        $coordinates = ($point.Y -shl 16) -bor $point.X
        Send-OwnedMessage $handle 0x201 1 $coordinates
        Send-OwnedMessage $handle 0x202 0 $coordinates
        Start-Sleep -Milliseconds 200
        foreach ($character in $prompt.ToCharArray()) {
            Send-OwnedMessage $handle 0x102 ([uint32]$character) 1
        }
        $null = Wait-Condition {
            (Find-Node $window $inputLabel).GetCurrentPropertyValue(
                [Windows.Automation.ValuePattern]::ValueProperty
            ) -eq $prompt
        } 'Warm chat prompt did not reach the edit control.'
        $warmClock = [Diagnostics.Stopwatch]::StartNew()
        (Find-Node $window 'Kirim').GetCurrentPattern($invoke).Invoke()
        $null = Wait-Condition {
            $nodes = $window.FindAll([Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition)
            @($nodes | Where-Object { $_.Current.Name -match ('^' + [regex]::Escape($answerPrefix) + '\s*46[.!]?\s*$') }).Count -gt 0
        } 'Second message did not render the warm answer.' 20000
        $secondEngine = Get-NetTCPConnection -State Listen -LocalPort 8080 -ErrorAction Stop |
            Where-Object LocalAddress -eq '127.0.0.1' | Select-Object -First 1 -ExpandProperty OwningProcess
        if (!$firstEngine -or $firstEngine -ne $secondEngine) { throw 'Second turn did not reuse the owned engine.' }
        "Warm turn passed on PID $secondEngine in $($warmClock.ElapsedMilliseconds) ms."
        (Find-Node $window 'Sesi baru').GetCurrentPattern($invoke).Invoke()
        $null = Wait-Condition {
            $nodes = $window.FindAll(
                [Windows.Automation.TreeScope]::Descendants,
                [Windows.Automation.Condition]::TrueCondition
            )
            foreach ($node in $nodes) {
                $name = [string]$node.Current.Name
                if ($name.StartsWith($answerPrefix) -and $name -ne $heading) {
                    return $false
                }
            }
            return $true
        } 'New chat did not clear the previous answer.'
        'New chat session is ready.'

        $prompt = 'Buat daftar 30 nama buah.'
        foreach ($character in $prompt.ToCharArray()) {
            Send-OwnedMessage $handle 0x102 ([uint32]$character) 1
        }
        $null = Wait-Condition {
            (Find-Node $window $inputLabel).GetCurrentPropertyValue(
                [Windows.Automation.ValuePattern]::ValueProperty
            ) -eq $prompt
        } 'Cancellation prompt did not reach the edit control.'
        (Find-Node $window 'Kirim').GetCurrentPattern($invoke).Invoke()
        $cancel = Wait-Condition { Find-Node $window 'Batalkan jawaban' } 'Local cancel action did not appear.'
        $cancel.GetCurrentPattern($invoke).Invoke()
        $null = Wait-Condition { (Find-Node $window 'Menunggu engine') -or (Find-Node $window 'Jawaban dibatalkan.') } 'Cancel did not leave the pending local request draining.'
        $null = Wait-Condition { Find-Node $window 'Jawaban dibatalkan.' } 'Cancelled request did not finish draining.' 190000
        'Desktop discarded the cancelled answer after the local request drained.'
        return
    }
    foreach ($code in 65, 233) { Send-OwnedMessage $handle 0x102 $code 1 }
    $null = Wait-Condition {
        $node = Find-Node $window 'Teks uji'
        $value = $node.GetCurrentPropertyValue([Windows.Automation.ValuePattern]::ValueProperty)
        $value -eq ('A' + [char]233)
    } 'Unicode input did not reach the FAIRY edit control.'
    $invoke = [Windows.Automation.InvokePattern]::Pattern
    if ($Keyboard) {
        Send-OwnedMessage $handle 0x100 9 0x000F0001
        Send-OwnedMessage $handle 0x101 9 0xC00F0001
        $null = Wait-Condition {
            (Find-Node $window 'Jalankan uji').Current.HasKeyboardFocus
        } 'Tab did not report focus on the worker button.'
        Send-OwnedMessage $handle 0x100 13 0x001C0001
        Start-Sleep -Milliseconds 150
        Send-OwnedMessage $handle 0x101 13 0xC01C0001
    } else {
        (Find-Node $window 'Jalankan uji').GetCurrentPattern($invoke).Invoke()
    }
    try {
        $null = Wait-Condition { Find-Node $window 'Worker selesai. 2 karakter diterima.' } 'Activation did not produce the expected worker result.'
    } catch {
        Show-Tree $window
        throw
    }
    if ($Keyboard) { 'Tab focus and Enter activation passed.' }
    'Unicode input and worker completion passed.'

    $run = Find-Node $window 'Jalankan uji'
    $run.GetCurrentPattern($invoke).Invoke()
    $cancel = Wait-Condition { Find-Node $window 'Batalkan uji' } 'Cancel action not available.'
    $cancel.GetCurrentPattern($invoke).Invoke()
    $null = Wait-Condition { Find-Node $window 'Uji dibatalkan.' } 'Cancel status not rendered.'
    Start-Sleep -Milliseconds 900
    if (!(Find-Node $window 'Uji dibatalkan.')) { throw 'Cancelled work overwrote the status.' }
    'UI Automation click and cancellation passed.'

    if (![FairySmokeNative]::SetWindowPos($handle, [IntPtr]::Zero, 0, 0, 420, 320, 0x16)) {
        throw 'Could not resize the owned FAIRY window.'
    }
    $null = Wait-Condition {
        $bounds = $window.Current.BoundingRectangle
        $button = (Find-Node $window 'Jalankan uji').Current.BoundingRectangle
        $status = (Find-Node $window 'Uji dibatalkan.').Current.BoundingRectangle
        $bounds.Width -le 430 -and !$button.IsEmpty -and !$status.IsEmpty -and
            $bounds.Contains($button) -and $bounds.Contains($status)
    } 'Worker control or status falls outside the resized window.'
    'Controls stayed within the resized window at 420 x 320.'
} finally {
    Close-Fairy $app
}
$app = Start-Fairy
try {
    $null = Wait-Window $app
    'Window reopened.'
} finally {
    Close-Fairy $app
}
