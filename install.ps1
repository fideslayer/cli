# Install the fideslayer CLI on Windows and run `hook install`.
# Works in Windows PowerShell 5.1 and pwsh. Run it with:
#   irm https://raw.githubusercontent.com/fideslayer/cli/main/install.ps1 | iex
# This script is run through `iex`, so it uses `throw` for errors, not `exit`.

[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$name = 'fideslayer-x86_64-pc-windows-msvc.exe'
$base = 'https://github.com/fideslayer/cli/releases/latest/download'

# A new, empty folder for the download.
$dir = Join-Path ([IO.Path]::GetTempPath()) ('fideslayer-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $dir -ErrorAction Stop | Out-Null
$exe = Join-Path $dir $name
$sum = "$exe.sha256"

Invoke-WebRequest -UseBasicParsing -Uri "$base/$name" -OutFile $exe -ErrorAction Stop
Invoke-WebRequest -UseBasicParsing -Uri "$base/$name.sha256" -OutFile $sum -ErrorAction Stop

# Check the SHA256. The .sha256 file reads: "<hash>  <file name>".
$expected = ((Get-Content -Path $sum -TotalCount 1) -split '\s+')[0].ToLower()
$actual = (Get-FileHash -Algorithm SHA256 -Path $exe).Hash.ToLower()
if ($actual -ne $expected) {
    throw "SHA256 mismatch for $name. Expected $expected, got $actual. Nothing was installed."
}

# Check the build provenance when gh is installed.
if (Get-Command gh -ErrorAction SilentlyContinue) {
    & gh attestation verify $exe --repo fideslayer/cli
    if ($LASTEXITCODE -ne 0) {
        throw "gh attestation verify failed for $name. Nothing was installed."
    }
} else {
    Write-Host 'gh is not installed, so build provenance was not checked.'
}

& $exe hook install
if ($LASTEXITCODE -ne 0) {
    throw "hook install failed with exit code $LASTEXITCODE."
}

Remove-Item -Path $dir -Recurse -Force -ErrorAction SilentlyContinue
