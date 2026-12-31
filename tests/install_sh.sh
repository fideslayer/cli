#!/bin/sh
# Tests for install.sh. Each case runs install.sh against a fake release server
# on 127.0.0.1, with a PATH that holds only the tools the installer uses.
# Run from the repository root: sh tests/install_sh.sh

set -eu

here=$(cd "$(dirname "$0")" && pwd)
install_sh="$here/../install.sh"
SH=$(command -v sh)
work=$(mktemp -d "${TMPDIR:-/tmp}/install-sh-test.XXXXXX")
server_pid=
failed=0

cleanup() {
  if [ -n "$server_pid" ]; then
    kill "$server_pid" 2>/dev/null || true
  fi
  rm -rf "$work"
}
trap cleanup EXIT INT TERM

pass() {
  printf 'PASS %s\n' "$1"
}

fail() {
  printf 'FAIL %s: %s\n' "$1" "$2"
  failed=$((failed + 1))
}

skip() {
  printf 'SKIP %s: %s\n' "$1" "$2"
}

# start_server: serves $work/release on a free loopback port. Sets base.
start_server() {
  mkdir -p "$work/release"
  python3 -u -m http.server 0 --bind 127.0.0.1 --directory "$work/release" \
    >"$work/server.log" 2>&1 &
  server_pid=$!
  base=
  tries=0
  while [ -z "$base" ] && [ "$tries" -lt 100 ]; do
    port=$(sed -n 's/.*port \([0-9][0-9]*\).*/\1/p' "$work/server.log" | head -n 1)
    if [ -n "$port" ]; then
      base="http://127.0.0.1:$port"
    else
      sleep 0.1
      tries=$((tries + 1))
    fi
  done
  if [ -z "$base" ]; then
    printf 'fake release server did not start\n' >&2
    exit 1
  fi
}

# sha256_file <name>: prints the checksum line for a file in the release folder.
sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1"
  else
    shasum -a 256 "$1"
  fi
}

# publish <target>: puts a fake binary and its checksum in the release folder.
publish() {
  cp "$case_dir/fake-bin" "$work/release/fideslayer-$1"
  (cd "$work/release" && sha256_file "fideslayer-$1" >"fideslayer-$1.sha256")
}

# make_bin <dir>: links only the tools install.sh uses, plus a uname stand-in.
make_bin() {
  for tool in chmod cp curl date mkdir mktemp rm sha256sum shasum; do
    if path=$(command -v "$tool" 2>/dev/null); then
      ln -s "$path" "$1/$tool"
    fi
  done
  cat >"$1/uname" <<'EOF'
#!/bin/sh
case "$1" in
  -s) echo "$FAKE_OS" ;;
  -m) echo "$FAKE_ARCH" ;;
esac
EOF
  chmod +x "$1/uname"
}

# make_gh <dir>: a gh stand-in. It logs its arguments. FAKE_GH_AUTH sets the
# exit of auth status, FAKE_GH_HELP the exit of attestation verify --help,
# FAKE_GH_EXIT the exit of a verify run (which also prints a message).
make_gh() {
  cat >"$1/gh" <<'EOF'
#!/bin/sh
printf '%s\n' "$*" >>"$GH_LOG"
case "$*" in
  "auth status") exit "${FAKE_GH_AUTH:-0}" ;;
  "attestation verify --help") exit "${FAKE_GH_HELP:-0}" ;;
  "attestation verify "*)
    echo "gh: attestation does not match the repository" >&2
    exit "${FAKE_GH_EXIT:-0}" ;;
esac
exit 0
EOF
  chmod +x "$1/gh"
}

# case_start <name>: a clean bin folder, install folder and fake binary.
case_start() {
  case_dir="$work/case-$1"
  bin="$case_dir/bin"
  inst="$case_dir/install"
  log="$case_dir/log"
  mkdir -p "$bin" "$case_dir/tmp"
  make_bin "$bin"
  printf '#!/bin/sh\necho fideslayer fake\n' >"$case_dir/fake-bin"
  rm -f "$work/release"/*
  os=Linux
  arch=x86_64
  gh_exit=0
  gh_auth=0
  gh_help=0
}

# run_case <script>: runs the script with the case settings. Sets status.
run_case() {
  status=0
  env -i PATH="$bin" TMPDIR="$case_dir/tmp" FIDESLAYER_RELEASE_BASE="$base" \
    FIDESLAYER_INSTALL_DIR="$inst" FAKE_OS="$os" FAKE_ARCH="$arch" \
    GH_LOG="$case_dir/gh.log" FAKE_GH_EXIT="$gh_exit" \
    FAKE_GH_AUTH="$gh_auth" FAKE_GH_HELP="$gh_help" \
    "$SH" "$1" >"$log" 2>&1 || status=$?
}

installed() {
  [ -x "$inst/fideslayer" ] && cmp -s "$case_dir/fake-bin" "$inst/fideslayer"
}

not_installed() {
  [ ! -e "$inst/fideslayer" ]
}

start_server

name="linux x86_64 installs and prints the next step"
case_start linux
publish x86_64-unknown-linux-gnu
run_case "$install_sh"
if [ "$status" -eq 0 ] && installed && grep -q 'fideslayer hook install' "$log"; then
  pass "$name"
else
  fail "$name" "status $status: $(cat "$log")"
fi

name="darwin arm64 verifies with gh and passes the repository"
case_start darwin-arm64
os=Darwin
arch=arm64
make_gh "$bin"
publish aarch64-apple-darwin
run_case "$install_sh"
if [ "$status" -eq 0 ] && installed &&
  grep -q 'attestation verify .*fideslayer-aarch64-apple-darwin --repo fideslayer/cli' "$case_dir/gh.log"; then
  pass "$name"
else
  fail "$name" "status $status: $(cat "$log")"
fi

name="darwin x86_64 installs the x86_64 asset"
case_start darwin-x86
os=Darwin
arch=x86_64
publish x86_64-apple-darwin
run_case "$install_sh"
if [ "$status" -eq 0 ] && installed; then
  pass "$name"
else
  fail "$name" "status $status: $(cat "$log")"
fi

name="gh absent: install continues with a skipped-check note"
case_start gh-absent
publish x86_64-unknown-linux-gnu
run_case "$install_sh"
if [ "$status" -eq 0 ] && installed && grep -q 'skipped the build provenance check' "$log"; then
  pass "$name"
else
  fail "$name" "status $status: $(cat "$log")"
fi

name="gh attestation fails: nothing installed, gh's message shown"
case_start gh-fails
make_gh "$bin"
gh_exit=1
publish x86_64-unknown-linux-gnu
run_case "$install_sh"
if [ "$status" -ne 0 ] && not_installed && grep -q 'does not match the repository' "$log" &&
  grep -q 'build provenance check failed' "$log"; then
  pass "$name"
else
  fail "$name" "status $status: $(cat "$log")"
fi

name="gh not signed in: skips the check with a warning, installs"
case_start gh-signed-out
make_gh "$bin"
gh_auth=1
publish x86_64-unknown-linux-gnu
run_case "$install_sh"
if [ "$status" -eq 0 ] && installed && grep -q 'gh is not signed in' "$log" &&
  ! grep -q 'attestation verify' "$case_dir/gh.log"; then
  pass "$name"
else
  fail "$name" "status $status: $(cat "$log")"
fi

name="gh without attestation command: skips the check with a warning, installs"
case_start gh-old
make_gh "$bin"
gh_help=1
publish x86_64-unknown-linux-gnu
run_case "$install_sh"
if [ "$status" -eq 0 ] && installed && grep -q 'has no attestation command' "$log" &&
  ! grep -q -- '--repo' "$case_dir/gh.log"; then
  pass "$name"
else
  fail "$name" "status $status: $(cat "$log")"
fi

name="checksum mismatch: nothing installed"
case_start checksum
publish x86_64-unknown-linux-gnu
printf 'other content\n' >"$work/release/fideslayer-x86_64-unknown-linux-gnu"
run_case "$install_sh"
if [ "$status" -ne 0 ] && not_installed && grep -q 'checksum mismatch' "$log" &&
  grep -q 'Nothing was installed. Run the installer again.' "$log" &&
  grep -q '(FL-INSTALL-CHECKSUM) \[run ' "$log"; then
  pass "$name"
else
  fail "$name" "status $status: $(cat "$log")"
fi

name="truncated binary: nothing installed"
case_start truncated
publish x86_64-unknown-linux-gnu
head -c 5 "$case_dir/fake-bin" >"$work/release/fideslayer-x86_64-unknown-linux-gnu"
run_case "$install_sh"
if [ "$status" -ne 0 ] && not_installed; then
  pass "$name"
else
  fail "$name" "status $status: $(cat "$log")"
fi

name="missing release asset (404): nothing installed"
case_start missing-asset
run_case "$install_sh"
if [ "$status" -ne 0 ] && not_installed && grep -q 'download failed' "$log"; then
  pass "$name"
else
  fail "$name" "status $status: $(cat "$log")"
fi

name="unsupported platform: exits with an error before any download"
case_start unsupported
os=FreeBSD
arch=amd64
before=$(grep -c GET "$work/server.log" || true)
run_case "$install_sh"
after=$(grep -c GET "$work/server.log" || true)
if [ "$status" -ne 0 ] && not_installed && grep -q 'no release for' "$log" && [ "$before" = "$after" ]; then
  pass "$name"
else
  fail "$name" "status $status: $(cat "$log")"
fi

name="partial script (last line cut off) runs nothing"
case_start partial
publish x86_64-unknown-linux-gnu
sed '$d' "$install_sh" >"$case_dir/partial.sh"
before=$(grep -c GET "$work/server.log" || true)
run_case "$case_dir/partial.sh"
after=$(grep -c GET "$work/server.log" || true)
if [ "$status" -eq 0 ] && not_installed && [ "$before" = "$after" ]; then
  pass "$name"
else
  fail "$name" "status $status: $(cat "$log")"
fi

name="shasum fallback when sha256sum is absent"
case_start shasum-fallback
if command -v shasum >/dev/null 2>&1; then
  rm -f "$bin/sha256sum"
  publish x86_64-unknown-linux-gnu
  run_case "$install_sh"
  if [ "$status" -eq 0 ] && installed; then
    pass "$name"
  else
    fail "$name" "status $status: $(cat "$log")"
  fi
else
  skip "$name" "shasum not installed"
fi

# This test runs only when pwsh is
# installed. Without pwsh, the PowerShell path is untested.
name="pwsh: download failure names the step and the next step"
if command -v pwsh >/dev/null 2>&1; then
  case_start pwsh-download
  status=0
  # shellcheck disable=SC2016 # the $env: names are PowerShell, not sh
  env -i PATH="$PATH" HOME="$case_dir" TMPDIR="$case_dir/tmp" INSTALL_PS1="$here/../install.ps1" \
    pwsh -NoProfile -Command 'function Invoke-WebRequest { throw [System.Exception]::new("no network") }
try { Invoke-Expression (Get-Content -Raw $env:INSTALL_PS1) } catch { "$_"; exit 1 }' \
    >"$log" 2>&1 || status=$?
  if [ "$status" -ne 0 ] && grep -q 'no network' "$log" &&
    grep -q 'Nothing was installed. Check the connection to github.com' "$log" &&
    grep -q '(FL-INSTALL-DOWNLOAD) \[run ' "$log"; then
    pass "$name"
  else
    fail "$name" "status $status: $(cat "$log")"
  fi
else
  skip "$name" "pwsh not installed"
fi

# $1: PowerShell stubs. Runs install.ps1 and expects it to stop.
ps_case() {
  status=0
  # shellcheck disable=SC2016 # PowerShell variables, not sh
  env -i PATH="$PATH" HOME="$case_dir" TMPDIR="$case_dir/tmp" INSTALL_PS1="$here/../install.ps1" \
    pwsh -NoProfile -Command "$1"'
try { Invoke-Expression (Get-Content -Raw $env:INSTALL_PS1) } catch { "$_"; exit 1 }' \
    >"$log" 2>&1 || status=$?
}

name="pwsh: an unreadable checksum names the true cause"
if command -v pwsh >/dev/null 2>&1; then
  case_start pwsh-checksum
  # shellcheck disable=SC2016 # PowerShell variables, not sh
  ps_case 'function Invoke-WebRequest { param($Uri, $OutFile, [switch]$UseBasicParsing) if ($Uri -notlike "*.sha256") { Set-Content -Path $OutFile -Value x } }'
  if [ "$status" -ne 0 ] && grep -q '(FL-INSTALL-CHECKSUM) \[run ' "$log" &&
    grep -q 'does not exist' "$log" && ! grep -q 'null-valued' "$log"; then
    pass "$name"
  else
    fail "$name" "status $status: $(cat "$log")"
  fi
else
  skip "$name" "pwsh not installed"
fi

name="pwsh: a program that cannot start gives a code and a next step"
if command -v pwsh >/dev/null 2>&1; then
  case_start pwsh-start
  # shellcheck disable=SC2016 # PowerShell variables, not sh
  ps_case 'function gh { $global:LASTEXITCODE = 0 }
function Invoke-WebRequest { param($Uri, $OutFile, [switch]$UseBasicParsing) if ($Uri -like "*.sha256") { Set-Content -Path $OutFile -Value (Get-FileHash -Algorithm SHA256 -Path ($OutFile -replace "\.sha256$")).Hash; [IO.File]::SetUnixFileMode(($OutFile -replace "\.sha256$"), "UserRead,UserExecute") } else { Set-Content -Path $OutFile -Value x } }'
  if [ "$status" -ne 0 ] && grep -q 'Cannot start' "$log" &&
    grep -q '(FL-INSTALL-HOOK) \[run ' "$log"; then
    pass "$name"
  else
    fail "$name" "status $status: $(cat "$log")"
  fi
else
  skip "$name" "pwsh not installed"
fi

# A failed cleanup must say so: no silent Remove-Item in install.ps1.
if grep -q "Remove-Item.*SilentlyContinue" "$here/../install.ps1"; then
  fail install.ps1-cleanup "Remove-Item still hides its error"
else
  pass install.ps1-cleanup
fi

if [ "$failed" -ne 0 ]; then
  printf '%s install.sh test(s) failed\n' "$failed"
  exit 1
fi
printf 'all install.sh tests passed\n'
