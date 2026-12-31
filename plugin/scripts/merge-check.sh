#!/bin/sh
# The plugin's hooks: get the released `fideslayer` binary once, then let
# `fideslayer merge check` decide. A cloud session starts from an empty
# container, so `fideslayer hook install` cannot be used there.
# `merge-check.sh install` runs at session start and only gets the binary.
set -u

# x-release-please-start-version
version=v0.3.0
# x-release-please-end
releases=https://github.com/fideslayer/cli/releases
mode=${1:-check}
input=
run=$(date -u +%Y%m%dT%H%M%SZ)-$$
note=

# plugin/errors.txt is the catalog of the FL-PLUGIN-* codes.

# Block the merge: a check that cannot run must not pass. At session start
# there is nothing to block, so only say it. Quotes, backslashes and line
# breaks are removed, so the text needs no JSON escaping.
deny() {
  why=$(printf '%s' "$1 [run $run]" | tr '\n\t' '  ' | tr -d '"\\')
  if [ "$mode" = install ]; then
    printf 'FidesLayer: %s\n' "$why" >&2
    exit 1
  fi
  printf '{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"FidesLayer: %s"}}\n' "$why"
  exit 0
}

if [ "$mode" != install ]; then
  input=$(cat)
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

[ -n "${HOME:-}" ] || deny "HOME is not set (FL-PLUGIN-HOME)"
state="$HOME/.fideslayer"
bin="$state/plugin/$version/fideslayer"

# $1 is the release: download/<tag> or latest/download.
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
    why=$(curl -fsSL --max-time 60 -o "$tmp/$file" "$releases/$1/$file" 2>&1) ||
      case $why in
        *"error: 404"* | *"(22) 404"*)
          [ "$1" != latest/download ] || deny "the fideslayer $version release is not published and the latest release is missing its binary. This is our fault, not your setup: $why (FL-PLUGIN-LATEST-RELEASE)"
          # Fall back only if the API says the release is not published (404
          # for a draft). The release web page answers 200 for a bare tag.
          code=$(curl -sS --max-time 30 -o /dev/null -w '%{http_code}' "https://api.github.com/repos/fideslayer/cli/releases/tags/$version" 2>"$tmp/api.err")
          [ "$code" != 200 ] || deny "the fideslayer $version release is missing its binary. This is our fault, not your setup: $why (FL-PLUGIN-RELEASE)"
          unchecked="cannot check whether the fideslayer $version release is published"
          # A refused lookup says nothing new, so a cached fallback stays in use.
          fallback="$state/plugin/$version-unpublished/fideslayer"
          case $code in
            404) state_of_release="the $version release is not published" cached= note_id=FL-PLUGIN-UNPUBLISHED ;;
            403 | 429)
              state_of_release="the $version release state could not be checked (HTTP $code)"
              cached="cached " note_id=FL-PLUGIN-LOOKUP-CACHED
              [ -x "$fallback" ] || deny "$unchecked: GitHub refused the release lookup (HTTP $code): a rate limit or a blocked host. In a cloud session, allow api.github.com, or try again later (FL-PLUGIN-LOOKUP-REFUSED)"
              ;;
            000) deny "$unchecked: $(cat "$tmp/api.err"). In a cloud session, allow api.github.com (FL-PLUGIN-LOOKUP-NETWORK)" ;;
            *) deny "$unchecked: GitHub answered HTTP $code. Try again later (FL-PLUGIN-LOOKUP-STATUS)" ;;
          esac
          # main names a new version before its release is published. Use the
          # last published binary, and do not keep it as this version. It is
          # reused only while the check above answers 404, 403 or 429.
          note="FidesLayer: $state_of_release, so the check uses the ${cached}latest release binary ($note_id) [run $run]"
          printf '%s\n' "$note" >&2
          rm -rf "$tmp"
          bin=$fallback
          [ ! -x "$bin" ] || return 0
          fetch latest/download
          return
          ;;
        *)
          what="the fideslayer $version binary"
          id=FL-PLUGIN-DOWNLOAD
          [ "$1" != latest/download ] || { what="the latest release binary"; id=FL-PLUGIN-LATEST-DOWNLOAD; }
          deny "cannot get $what: $why. In a cloud session, allow github.com and release-assets.githubusercontent.com ($id)" ;;
      esac
  done
  if command -v sha256sum >/dev/null 2>&1; then
    (cd "$tmp" && sha256sum -c "$asset.sha256" >/dev/null 2>&1) || deny "the downloaded binary does not match its checksum (FL-PLUGIN-CHECKSUM)"
  else
    (cd "$tmp" && shasum -a 256 -c "$asset.sha256" >/dev/null 2>&1) || deny "the downloaded binary does not match its checksum (FL-PLUGIN-CHECKSUM)"
  fi
  why=$({ chmod 755 "$tmp/$asset" && mv "$tmp/$asset" "$bin"; } 2>&1) || deny "cannot install the binary: $why (FL-PLUGIN-INSTALL)"
}

[ -x "$bin" ] || fetch "download/$version"

# Scripts that merge without naming gh in the command (a Rein program's merge
# script) call ~/.fideslayer/fideslayer. Never replace a `hook install` copy.
if [ -L "$state/fideslayer" ] || [ ! -e "$state/fideslayer" ]; then
  why=$(ln -sfn "$bin" "$state/fideslayer" 2>&1) || deny "cannot link ~/.fideslayer/fideslayer: $why (FL-PLUGIN-LINK)"
fi

# Claude Code hides the stderr of a hook that passes, so the note joins
# every hook answer as a systemMessage: at session start, or beside the
# check's own answer.
if [ "$mode" = install ]; then
  [ -z "$note" ] || printf '{"systemMessage":"%s"}\n' "$note"
  exit 0
fi

out=$(printf '%s' "$input" | "$bin" merge check)
status=$?
# The note joins the check's answer as a systemMessage, so a fallback
# notice is never dropped. The answer's own fields stay as the binary
# wrote them. The note has no quotes, backslashes or line breaks, so it
# needs no JSON escaping.
if [ -n "$note" ] && [ -n "$out" ]; then
  case $out in
    *'"systemMessage":"'*)
      # The answer already carries a systemMessage: join the note to it.
      out=$(printf '%s\n' "$out" | sed "s|\"systemMessage\":\"|&$note |")
      ;;
    '{}')
      # An empty answer takes the note as its only field.
      out="{\"systemMessage\":\"$note\"}"
      ;;
    ?*'}')
      # Emit the note beside the answer, as a systemMessage of its own.
      out="${out%?},\"systemMessage\":\"$note\"}"
      ;;
  esac
fi
# A check that gives no answer still carries the note.
[ -z "$note" ] || [ -n "$out" ] || [ "$status" -ne 0 ] || out="{\"systemMessage\":\"$note\"}"
[ -z "$out" ] || printf '%s\n' "$out"
# 2 blocks. Any other failure of the check must block too.
[ "$status" -eq 0 ] || {
  printf 'FidesLayer: the merge check failed with status %s, so the call is blocked (FL-PLUGIN-CHECK) [run %s]\n' "$status" "$run" >&2
  exit 2
}
