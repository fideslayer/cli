#!/bin/sh
# The plugin's hooks: get the released `fideslayer` binary once, then let
# `fideslayer merge check` decide. A cloud session starts from an empty
# container, so `fideslayer hook install` cannot be used there.
# `merge-check.sh install` runs at session start and only gets the binary.
#
set -u

# The error codes, each defined only here. The printed message gives the cause and
# next step. Report it at https://github.com/fideslayer/cli/issues with that message.
code_home=FL-PLUGIN-HOME
code_machine=FL-PLUGIN-MACHINE
code_folder=FL-PLUGIN-FOLDER
code_release=FL-PLUGIN-RELEASE
code_download=FL-PLUGIN-DOWNLOAD
code_checksum=FL-PLUGIN-CHECKSUM
code_install=FL-PLUGIN-INSTALL
code_link=FL-PLUGIN-LINK
code_check=FL-PLUGIN-CHECK
code_input=FL-PLUGIN-INPUT
code_cleanup=FL-PLUGIN-CLEANUP
code_sha_tool=FL-PLUGIN-SHA-TOOL

version=v0.3.3
releases=https://github.com/fideslayer/cli/releases/download
mode=${1:-check}
input=
run=$(date -u +%Y%m%dT%H%M%SZ)-$$

# Keep valid UTF-8 (Hebrew and other text stays readable). iconv drops invalid
# bytes and perl replaces them with U+FFFD. Without either, keep ASCII only.
sanitize() {
  if command -v iconv >/dev/null 2>&1; then
    iconv -c -f UTF-8 -t UTF-8
  elif command -v perl >/dev/null 2>&1; then
    perl -MEncode -pe '$_ = encode("UTF-8", decode("UTF-8", $_, Encode::FB_DEFAULT))'
  else
    LC_ALL=C tr -c '[:print:]' ' '
  fi
}

# Block the merge: a check that cannot run must not pass. At session start
# there is nothing to block, so only say it. Control bytes become spaces, and
# quotes and backslashes are removed, so the text needs no JSON escaping.
deny() {
  why=$(printf '%s' "$1 [run $run]" | sanitize | LC_ALL=C tr '\000-\037\177' ' ' | LC_ALL=C tr -d '"\\')
  if [ "$mode" = install ]; then
    printf 'FidesLayer: %s\n' "$why" >&2
    exit 1
  fi
  printf '{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"FidesLayer: %s"}}\n' "$why"
  exit 0
}

# Run a probe with a 5 second limit. perl's alarm survives exec. macOS and
# Linux both have perl, and without it the probe has no limit.
# shortcut: no time limit without perl, add one if a machine without perl hangs
bounded() {
  if command -v perl >/dev/null 2>&1; then perl -e 'alarm 5; exec @ARGV' "$@"; else "$@"; fi
}

if [ "$mode" != install ]; then
  input=$(cat) || deny "cannot read the tool call from the hook input ($code_input). Try the call again."
  # Most tool calls merge nothing. They need no binary and no download. Only
  # the tool call is searched: the working folder's name is no command.
  call=${input#*'"tool_input"'}
  case $input in
    *'"tool_name":"mcp__'* | *'"tool_name": "mcp__'*) ;;
    *)
      case $call in
        *gh*[Mm]erge* | *[Mm]erge*gh* | *[Mm]erge*.sh* | *auto_merge*) ;;
        *) exit 0 ;;
      esac
      ;;
  esac
fi

[ -n "${HOME:-}" ] || deny "HOME is not set. Set HOME, then try again ($code_home)"
state="$HOME/.fideslayer"
bin="$state/plugin/$version/fideslayer"

fetch() {
  case $(uname -s)-$(uname -m) in
    Linux-x86_64) target=x86_64-unknown-linux-gnu ;;
    Darwin-arm64) target=aarch64-apple-darwin ;;
    Darwin-x86_64) target=x86_64-apple-darwin ;;
    *) deny "there is no fideslayer binary for this machine. Use Linux x86_64 or macOS ($code_machine)" ;;
  esac
  asset="fideslayer-$target"
  dir=${bin%/*}
  why=$(umask 077 && mkdir -p "$dir" 2>&1) || deny "cannot create the folder for the binary: $why. Check that ~/.fideslayer is writable, then try again ($code_folder)"
  tmp=$(mktemp -d "$dir/get.XXXXXX" 2>&1) || deny "cannot create a temporary folder: $tmp. Check that ~/.fideslayer is writable, then try again ($code_folder)"
  trap 'rm -rf "$tmp" || printf "FidesLayer: $code_cleanup: %s could not be removed. Delete it by hand. [run %s]\n" "$tmp" "$run" >&2' EXIT
  for file in "$asset" "$asset.sha256"; do
    why=$(curl -fsSL --max-time 60 -o "$tmp/$file" "$releases/$version/$file" 2>&1) ||
      case $why in
        *"error: 404"* | *"(22) 404"*) deny "the fideslayer $version release is missing its binary. This is our fault, not your setup: $why. Report it with the error code ($code_release)" ;;
        *) deny "cannot get the fideslayer $version binary: $why. In a cloud session, allow github.com and release-assets.githubusercontent.com ($code_download)" ;;
      esac
  done
  if command -v sha256sum >/dev/null 2>&1; then
    why=$(cd "$tmp" && sha256sum -c "$asset.sha256" 2>&1) || { printf '%s\n' "$why" >&2; deny "the checksum did not match. Try again. If it fails again, report it with the error code ($code_checksum)"; }
  elif command -v shasum >/dev/null 2>&1; then
    why=$(cd "$tmp" && shasum -a 256 -c "$asset.sha256" 2>&1) || { printf '%s\n' "$why" >&2; deny "the checksum did not match. Try again. If it fails again, report it with the error code ($code_checksum)"; }
  else
    deny "need sha256sum or shasum to check the download. Install one of them, then try again ($code_sha_tool)"
  fi
  why=$({ chmod 755 "$tmp/$asset" && mv "$tmp/$asset" "$bin"; } 2>&1) || deny "cannot install the binary: $why. Check that ~/.fideslayer is writable, then try again ($code_install)"
}

[ -x "$bin" ] && [ -s "$bin" ] || fetch

# Scripts that merge without naming gh in the command (a Rein program's merge
# script) call ~/.fideslayer/fideslayer. Never replace a `hook install` copy.
if [ -L "$state/fideslayer" ] || [ ! -e "$state/fideslayer" ]; then
  why=$(ln -sfn "$bin" "$state/fideslayer" 2>&1) || deny "cannot link ~/.fideslayer/fideslayer: $why. Check that ~/.fideslayer is writable, then try again ($code_link)"
fi

[ "$mode" = install ] && exit 0

printf '%s' "$input" | "$bin" merge check
status=$?
# 2 blocks. Any other failure of the check must block too.
[ "$status" -eq 0 ] || {
  # A working check that blocks has already said why.
  [ "$status" -eq 2 ] && bounded "$bin" --version >/dev/null 2>&1 && {
    printf 'FidesLayer: the merge check blocked this call (%s) [run %s]\n' "$code_check" "$run" >&2
    exit 2
  }
  # The cause is unknown: a signal or a noexec home can also end the binary.
  printf 'FidesLayer: the merge check failed with status %s, so the call is blocked. The cause is unknown. Delete the cached binary %s and try again. If it fails again, report it at https://github.com/fideslayer/cli/issues with the error code (%s) [run %s]\n' "$status" "$bin" "$code_check" "$run" >&2
  exit 2
}
