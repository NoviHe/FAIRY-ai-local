$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$source = Join-Path $root 'cache\piper1-gpl-1.9.1\libpiper\src\main\main.cpp'
$body = [IO.File]::ReadAllText($source)
$anchor = '    SetConsoleOutputCP(CP_UTF8);'
$binary = '    if (_setmode(_fileno(stdout), _O_BINARY) == -1) {'
if (!$body.Contains($binary)) {
    if ([regex]::Matches($body, [regex]::Escape($anchor)).Count -ne 1) {
        throw 'Piper 1.9.1 Windows stdout anchor missing.'
    }
    $patch = @'
    SetConsoleOutputCP(CP_UTF8);
    // Preserve raw WAV bytes when stdout is a Windows pipe.
    if (_setmode(_fileno(stdout), _O_BINARY) == -1) {
      throw std::runtime_error("Could not switch stdout to binary mode.");
    }
'@
    [IO.File]::WriteAllText($source, $body.Replace($anchor, $patch))
}
