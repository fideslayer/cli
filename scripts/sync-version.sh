#!/bin/sh
# shellcheck disable=SC2016 # awk programs use $0, not shell variables.
# Copies the version of package.json to the four files that hold it.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

fail() {
  printf 'sync-version: %s\n' "$1" >&2
  exit 1
}

# Only a value that starts with a digit counts: the script key also says "version".
found=$(awk '/^ *"version": *"[0-9]/ { n++ } END { print n + 0 }' package.json)
[ "$found" -eq 1 ] || fail "package.json: need one version that starts with a digit, found $found"
version=$(awk -F'"' '/^ *"version": *"[0-9]/ { print $4 }' package.json)
case $version in
  *[!0-9A-Za-z.+-]*) fail "package.json: version $version has a character that is not allowed" ;;
esac

tmp=$(mktemp -d "${TMPDIR:-/tmp}/sync-version.XXXXXX")
trap 'rm -rf -- "$tmp"' EXIT

# Writes the new content of one file to $tmp. The awk program fails unless it changed one line.
prepare() {
  [ -f "$1" ] || fail "$1: file is missing"
  awk -v v="$version" "$2" "$1" > "$tmp/$3" || fail "$1: no single version line to change"
}

prepare Cargo.toml '/^\[/ { insec = ($0 == "[package]") }
insec && /^version = "/ { $0 = "version = \"" v "\""; n++ }
{ print }
END { exit (n != 1) }' 1

prepare Cargo.lock 'want && /^version = "/ { $0 = "version = \"" v "\""; n++ }
{ want = ($0 == "name = \"fideslayer\""); print }
END { exit (n != 1) }' 2

prepare plugin/.claude-plugin/plugin.json '/^ *"version": "[0-9]/ { sub(/: *"[^"]*"/, ": \"" v "\""); n++ }
{ print }
END { exit (n != 1) }' 3

prepare plugin/scripts/merge-check.sh '/^version=v[0-9]/ { $0 = "version=v" v; n++ }
{ print }
END { exit (n != 1) }' 4

# Check every file before the first write, so that a failure changes nothing.
for file in Cargo.toml Cargo.lock plugin/.claude-plugin/plugin.json plugin/scripts/merge-check.sh; do
  [ -w "$file" ] || fail "$file: file is not writable"
done

# Writing with cat keeps the file mode.
cat "$tmp/1" > Cargo.toml
cat "$tmp/2" > Cargo.lock
cat "$tmp/3" > plugin/.claude-plugin/plugin.json
cat "$tmp/4" > plugin/scripts/merge-check.sh
