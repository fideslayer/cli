#!/bin/sh
# Installs the fideslayer CLI from the latest GitHub release.
#   curl -fsSL https://raw.githubusercontent.com/fideslayer/cli/main/install.sh | sh
#
# Every step lives in a function. The last line calls main, so a partial
# download runs nothing.
#
# Test overrides:
#   FIDESLAYER_RELEASE_BASE  release folder URL (default: GitHub latest release)
#   FIDESLAYER_INSTALL_DIR   install folder (default: $HOME/.local/bin)

set -eu

REPO="fideslayer/cli"
RELEASE_BASE="${FIDESLAYER_RELEASE_BASE:-https://github.com/fideslayer/cli/releases/latest/download}"
INSTALL_DIR="${FIDESLAYER_INSTALL_DIR:-$HOME/.local/bin}"

die() {
  printf 'install.sh: %s [run %s-%s]\n' "$1" "$(date -u +%Y%m%dT%H%M%SZ)" "$$" >&2
  exit 1
}

# platform_target: prints the release target for this machine, or dies.
platform_target() {
  os=$(uname -s)
  arch=$(uname -m)
  case "$os:$arch" in
    Darwin:arm64 | Darwin:aarch64) echo "aarch64-apple-darwin" ;;
    Darwin:x86_64) echo "x86_64-apple-darwin" ;;
    Linux:x86_64) echo "x86_64-unknown-linux-gnu" ;;
    *) die "no release for $os $arch. Build from source: git submodule update --init && cargo build --release" ;;
  esac
}

# sha256_check <dir> <file.sha256>: checks the file in <dir>.
sha256_check() {
  if command -v sha256sum >/dev/null 2>&1; then
    (cd "$1" && sha256sum -c "$2" >/dev/null) || die "checksum mismatch for $2. Nothing was installed. Run the installer again."
  elif command -v shasum >/dev/null 2>&1; then
    (cd "$1" && shasum -a 256 -c "$2" >/dev/null) || die "checksum mismatch for $2. Nothing was installed. Run the installer again."
  else
    die "need sha256sum or shasum to check the download. Nothing was installed. Install one of them, then run the installer again."
  fi
}

# download <url> <file>
download() {
  curl -fsSL -o "$2" "$1" || die "download failed: $1. Nothing was installed. Check the connection to github.com, then run the installer again."
}

# warn <message>: prints a warning to stderr.
warn() {
  printf 'install.sh: warning: %s\n' "$1" >&2
}

# verify_attestation <binary>: runs gh attestation verify when gh can run it.
# A gh that cannot run the check skips it with a warning. A failed check stops
# the install, and gh's own message is shown.
verify_attestation() {
  if ! command -v gh >/dev/null 2>&1; then
    warn "gh not found: skipped the build provenance check. Install the GitHub CLI (https://cli.github.com) to verify it."
    return 0
  fi
  if ! gh auth status >/dev/null 2>&1; then
    warn "gh is not signed in: skipped the build provenance check. Run gh auth login, then gh attestation verify $1 --repo $REPO."
    return 0
  fi
  if ! gh attestation verify --help >/dev/null 2>&1; then
    warn "this gh has no attestation command: skipped the build provenance check. Upgrade gh to verify it."
    return 0
  fi
  gh attestation verify "$1" --repo "$REPO" ||
    die "build provenance check failed for the downloaded binary: it is not a verified build of $REPO. Nothing was installed. If gh is not signed in, run gh auth login, then run the installer again."
  echo "Build provenance verified with gh."
}

# install_binary <source> <dir>
install_binary() {
  mkdir -p "$2" || die "cannot create $2"
  cp "$1" "$2/fideslayer" || die "cannot copy to $2"
  chmod 0755 "$2/fideslayer" || die "cannot set the mode of $2/fideslayer"
}

main() {
  target=$(platform_target)
  asset="fideslayer-$target"
  tmp=$(mktemp -d "${TMPDIR:-/tmp}/fideslayer-install.XXXXXX") || die "cannot create a temp folder"
  trap 'rm -rf "$tmp"' EXIT
  trap 'exit 1' INT TERM

  echo "Downloading $asset from the latest release."
  download "$RELEASE_BASE/$asset" "$tmp/$asset"
  download "$RELEASE_BASE/$asset.sha256" "$tmp/$asset.sha256"

  sha256_check "$tmp" "$asset.sha256"
  verify_attestation "$tmp/$asset"
  install_binary "$tmp/$asset" "$INSTALL_DIR"

  echo "Installed fideslayer to $INSTALL_DIR/fideslayer."
  case ":$PATH:" in
    *":$INSTALL_DIR:"*) ;;
    *) echo "Add $INSTALL_DIR to your PATH to run it by name." ;;
  esac
  echo "Next, run: fideslayer hook install"
}

main "$@"
