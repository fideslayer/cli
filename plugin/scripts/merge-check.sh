#!/bin/sh
# The plugin's PreToolUse hook: get the released `fideslayer` binary once, then
# let `fideslayer merge check` decide. A cloud session starts from an empty
# container, so `fideslayer hook install` cannot be used there.
set -u

version=v0.2.0
releases=${FIDESLAYER_RELEASES:-https://github.com/fideslayer/cli/releases/download}
state="$HOME/.fideslayer"
bin="$state/plugin/$version/fideslayer"

input=$(cat)
# Most tool calls merge nothing. They need no binary and no download.
case $input in
  *gh*[Mm]erge* | *[Mm]erge*gh* | *auto_merge* | *merge_pull_request*) ;;
  *) exit 0 ;;
esac

# Block the merge: a check that cannot run must not pass. The text has no quotes
# or backslashes, so it needs no JSON escaping.
deny() {
  printf '{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"FidesLayer: %s"}}\n' "$1"
  exit 0
}

fetch() {
  case $(uname -s)-$(uname -m) in
    Linux-x86_64) target=x86_64-unknown-linux-gnu ;;
    Darwin-arm64) target=aarch64-apple-darwin ;;
    Darwin-x86_64) target=x86_64-apple-darwin ;;
    *) deny "no fideslayer binary for this machine" ;;
  esac
  asset="fideslayer-$target"
  dir=${bin%/*}
  mkdir -p "$dir" || deny "cannot create the folder for the binary"
  tmp=$(mktemp -d "$dir/get.XXXXXX") || deny "cannot create a temporary folder"
  trap 'rm -rf "$tmp"' EXIT
  for file in "$asset" "$asset.sha256"; do
    curl -fsSL --max-time 60 -o "$tmp/$file" "$releases/$version/$file" ||
      deny "cannot download the fideslayer $version binary. Allow github.com in the environment, then retry"
  done
  if command -v sha256sum >/dev/null 2>&1; then
    (cd "$tmp" && sha256sum -c "$asset.sha256" >/dev/null 2>&1) || deny "the downloaded binary does not match its checksum"
  else
    (cd "$tmp" && shasum -a 256 -c "$asset.sha256" >/dev/null 2>&1) || deny "the downloaded binary does not match its checksum"
  fi
  chmod 755 "$tmp/$asset" && mv "$tmp/$asset" "$bin" || deny "cannot install the binary"
}

[ -x "$bin" ] || fetch

# Scripts that merge without naming gh in the command (a Rein program's merge
# script) call ~/.fideslayer/fideslayer. Never replace a `hook install` copy.
if [ -L "$state/fideslayer" ] || [ ! -e "$state/fideslayer" ]; then
  ln -sfn "$bin" "$state/fideslayer" 2>/dev/null
fi

printf '%s' "$input" | "$bin" merge check
status=$?
# 2 blocks. Any other failure of the check must block too.
[ "$status" -eq 0 ] || exit 2
