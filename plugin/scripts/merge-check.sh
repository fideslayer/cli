#!/bin/sh
# The plugin's hooks: get the released `fideslayer` binary once, then let
# `fideslayer merge check` judge every tool call. A cloud session starts from
# an empty container, so `fideslayer hook install` cannot be used there.
# `merge-check.sh install` runs at session start and only gets the binary.
# The script judges a call itself only where the CLI cannot: no binary, or a
# binary that cannot start.
set -u

version=v0.3.0
releases=https://github.com/fideslayer/cli/releases/download
mode=${1:-check}
input=
run=$(date -u +%Y%m%dT%H%M%SZ)-$$

# Used only where the CLI cannot judge.
merge_like() {
  case $input in
    *'"tool_name":"mcp__'* | *'"tool_name": "mcp__'*) return 0 ;;
  esac
  # Only the tool call is searched: the working folder's name is no command.
  call=${input#*'"tool_input"'}
  case $call in
    *gh*[Mm]erge* | *[Mm]erge*gh* | *[Mm]erge*.sh* | *auto_merge*) return 0 ;;
  esac
  return 1
}

# Block the merge: a check that cannot run must not pass. At session start
# there is nothing to block, so only say it. Quotes, backslashes and line
# breaks are removed, so the text needs no JSON escaping.
deny() {
  why=$(printf '%s' "$1 [run $run]" | tr '\n\t' '  ' | tr -d '"\\')
  if [ "$mode" = install ]; then
    printf 'FidesLayer: %s\n' "$why" >&2
    exit 1
  fi
  merge_like || exit 0
  printf '{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"FidesLayer: %s"}}\n' "$why"
  exit 0
}

if [ "$mode" != install ]; then
  input=$(cat)
fi

[ -n "${HOME:-}" ] || deny "HOME is not set (FL-PLUGIN-HOME)"
state="$HOME/.fideslayer"
bin="$state/plugin/$version/fideslayer"

fetch() {
  case $(uname -s)-$(uname -m) in
    Linux-x86_64) target=x86_64-unknown-linux-gnu ;;
    Darwin-arm64) target=aarch64-apple-darwin ;;
    Darwin-x86_64) target=x86_64-apple-darwin ;;
    *) deny "there is no fideslayer binary for this machine (FL-PLUGIN-MACHINE)" ;;
  esac
  asset="fideslayer-$target"
  dir=${bin%/*}
  why=$(umask 077 && mkdir -p "$dir" 2>&1) || deny "cannot create the folder for the binary: $why (FL-PLUGIN-FOLDER)"
  tmp=$(mktemp -d "$dir/get.XXXXXX" 2>&1) || deny "cannot create a temporary folder: $tmp (FL-PLUGIN-FOLDER)"
  trap 'rm -rf "$tmp"' EXIT
  for file in "$asset" "$asset.sha256"; do
    why=$(curl -fsSL --max-time 60 -o "$tmp/$file" "$releases/$version/$file" 2>&1) ||
      case $why in
        *"error: 404"* | *"(22) 404"*) deny "the fideslayer $version release is missing its binary. This is our fault, not your setup: $why (FL-PLUGIN-RELEASE)" ;;
        *) deny "cannot get the fideslayer $version binary: $why. In a cloud session, allow github.com and release-assets.githubusercontent.com (FL-PLUGIN-DOWNLOAD)" ;;
      esac
  done
  if command -v sha256sum >/dev/null 2>&1; then
    (cd "$tmp" && sha256sum -c "$asset.sha256" >/dev/null 2>&1) || deny "the downloaded binary does not match its checksum (FL-PLUGIN-CHECKSUM)"
  else
    (cd "$tmp" && shasum -a 256 -c "$asset.sha256" >/dev/null 2>&1) || deny "the downloaded binary does not match its checksum (FL-PLUGIN-CHECKSUM)"
  fi
  why=$({ chmod 755 "$tmp/$asset" && mv "$tmp/$asset" "$bin"; } 2>&1) || deny "cannot install the binary: $why (FL-PLUGIN-INSTALL)"
}

[ -x "$bin" ] || fetch

# Scripts that merge without naming gh in the command (a Rein program's merge
# script) call ~/.fideslayer/fideslayer. Never replace a `hook install` copy.
if [ -L "$state/fideslayer" ] || [ ! -e "$state/fideslayer" ]; then
  why=$(ln -sfn "$bin" "$state/fideslayer" 2>&1) || {
    # The binary runs, so the CLI judges any call that is not a merge.
    if [ "$mode" = install ] || merge_like; then deny "cannot link ~/.fideslayer/fideslayer: $why (FL-PLUGIN-LINK)"; fi
  }
fi

[ "$mode" = install ] && exit 0

printf '%s' "$input" | "$bin" merge check
status=$?
[ "$status" -eq 0 ] && exit 0
# A binary that cannot start cannot judge, so a call that is not a merge passes.
"$bin" --version >/dev/null 2>&1 || { merge_like || exit 0; }
# 2 blocks. Any other failure of the check must block too.
printf 'FidesLayer: the merge check failed with status %s, so the call is blocked (FL-PLUGIN-CHECK) [run %s]\n' "$status" "$run" >&2
exit 2
