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
  printf 'install.sh: %s\n' "$1" >&2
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
    *) die "no release for $os $arch. Build from source: cargo build --release" ;;
  esac
}

# sha256_check <dir> <file.sha256>: checks the file in <dir>.
sha256_check() {
  if command -v sha256sum >/dev/null 2>&1; then
    (cd "$1" && sha256sum -c "$2" >/dev/null) || die "checksum mismatch for $2"
  elif command -v shasum >/dev/null 2>&1; then
    (cd "$1" && shasum -a 256 -c "$2" >/dev/null) || die "checksum mismatch for $2"
  else
    die "need sha256sum or shasum to check the download"
  fi
}

# download <url> <file>
download() {
  curl -fsSL -o "$2" "$1" || die "download failed: $1"
}

# verify_attestation <binary>: runs gh attestation verify when gh is present.
verify_attestation() {
  if command -v gh >/dev/null 2>&1; then
    gh attestation verify "$1" --repo "$REPO" >/dev/null 2>&1 ||
      die "gh attestation verify failed. The binary is not a build of $REPO"
    echo "Build provenance verified with gh."
  else
    echo "gh not found: skipped the build provenance check."
    echo "Install the GitHub CLI (https://cli.github.com) to verify provenance."
  fi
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
  trap 'rm -rf "$tmp"' EXIT INT TERM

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
