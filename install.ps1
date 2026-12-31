# Install the fideslayer CLI on Windows and run `hook install`.
# Works in Windows PowerShell 5.1 and pwsh. Run it with:
#   irm https://raw.githubusercontent.com/fideslayer/cli/main/install.ps1 | iex
# This script is run through `iex`, so it uses `throw` for errors, not `exit`.

[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$name = 'fideslayer-x86_64-pc-windows-msvc.exe'
$base = 'https://github.com/fideslayer/cli/releases/latest/download'

# shortcut: copies the run code rule of merge-check.sh, because this script runs alone from a raw URL.
$run = (Get-Date).ToUniversalTime().ToString("yyyyMMdd'T'HHmmss'Z'") + "-$PID"

function Stop-Install($id, $cause, $next) {
    # A typed error keeps the id. `throw` still stops `iex` and PowerShell 5.1.
    $record = [System.Management.Automation.ErrorRecord]::new([System.InvalidOperationException]::new("install.ps1: $cause $next ($id) [run $run]"), $id, 'OperationStopped', $null)
    throw $record
}

# A new, empty folder for the download.
$dir = Join-Path ([IO.Path]::GetTempPath()) ('fideslayer-' + [guid]::NewGuid().ToString('N'))
try {
    New-Item -ItemType Directory -Path $dir -ErrorAction Stop | Out-Null
} catch {
    Stop-Install 'FL-INSTALL-FOLDER' "Cannot create the folder $dir. $($_.Exception.Message.TrimEnd('.'))." 'Nothing was installed. Check that the temporary folder is writable, then run the installer again.'
}
$exe = Join-Path $dir $name
$sum = "$exe.sha256"

try {
    Invoke-WebRequest -UseBasicParsing -Uri "$base/$name" -OutFile $exe -ErrorAction Stop
    Invoke-WebRequest -UseBasicParsing -Uri "$base/$name.sha256" -OutFile $sum -ErrorAction Stop
} catch {
    Stop-Install 'FL-INSTALL-DOWNLOAD' "Cannot download $name from ${base}: $($_.Exception.Message.TrimEnd('.'))." 'Nothing was installed. Check the connection to github.com, then run the installer again.'
}

# Check the SHA256. The .sha256 file reads: "<hash>  <file name>".
try {
    $expected = ((Get-Content -Path $sum -TotalCount 1 -ErrorAction Stop) -split '\s+')[0].ToLower()
    $actual = (Get-FileHash -Algorithm SHA256 -Path $exe -ErrorAction Stop).Hash.ToLower()
} catch {
    Stop-Install 'FL-INSTALL-CHECKSUM' "Cannot read the checksum of $name. $($_.Exception.Message.TrimEnd('.'))." 'Nothing was installed. Run the installer again.'
}
if ($actual -ne $expected) {
    Stop-Install 'FL-INSTALL-MISMATCH' "SHA256 mismatch for $name. Expected $expected, got $actual." 'Nothing was installed. Run the installer again.'
}

# Check the build provenance when gh is installed.
if (Get-Command gh -ErrorAction SilentlyContinue) {
    & gh attestation verify $exe --repo fideslayer/cli
    if ($LASTEXITCODE -ne 0) {
        Stop-Install 'FL-INSTALL-PROVENANCE' "gh attestation verify failed for $name." 'Nothing was installed. Read the gh message above. If gh is not signed in, run gh auth login, then run the installer again.'
    }
} else {
    Write-Host 'gh is not installed, so build provenance was not checked.'
}

try {
    & $exe hook install
} catch {
    Stop-Install 'FL-INSTALL-HOOK' "Cannot start $name. $($_.Exception.Message.TrimEnd('.'))." 'Nothing was installed. Check that antivirus or AppLocker does not block the file, then run the installer again.'
}
if ($LASTEXITCODE -ne 0) {
    Stop-Install 'FL-INSTALL-HOOK' "hook install failed with exit code $LASTEXITCODE." 'Read the message above, then run the installer again.'
}

try {
    Remove-Item -Path $dir -Recurse -Force -ErrorAction Stop
} catch {
    Write-Warning "FL-INSTALL-CLEANUP: the installed program is in place, but $dir could not be removed ($($_.Exception.Message)). Delete it by hand. [run $run]"
}
