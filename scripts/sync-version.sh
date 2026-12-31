#!/bin/sh
# shellcheck disable=SC2016 # awk programs use $0, not shell variables.
# Copies the version of package.json to the four files that hold it.
# With --bump, it first runs "changeset version". "npm run version-packages" does this.
set -eu

run=$(date -u +%Y%m%dT%H%M%SZ)-$$
sync='then run "sh scripts/sync-version.sh" again'
again=$sync
# A failed bump can leave a new version and changelog section, and a second bump would add to them.
undo='remove the new section of CHANGELOG.md if there is one, and run "git checkout -- package.json .changeset"'
[ "${1:-}" != --bump ] || again="then $undo and \"npm run version-packages\""

fail() {
  printf 'sync-version: %s [run %s]\n' "$1" "$run" >&2
  exit 1
}

cd "$(dirname "$0")/.." || fail "cannot open the repository folder. Check its permissions, $again"

if [ "${1:-}" = --bump ]; then
  before=$(cat package.json) || fail "package.json: cannot read it. Restore it, $again"
  # Undo first: the checkout would also undo a correction to a changeset.
  changeset version || fail "changeset version failed. Read the error above. First $undo. Then correct the cause. If the command is not found, run \"npm install --no-package-lock\". If there is no unreleased changeset, add one with \"npx changeset\". Then run \"npm run version-packages\" again"
  # Empty changesets exit 0 and change no version.
  [ "$before" != "$(cat package.json)" ] || fail "no changeset asks for a bump, so the version did not change. Add a changeset with a bump with \"npx changeset\", $again"
  again=$sync
fi

# Only a value that starts with a digit counts.
[ -r package.json ] || fail "package.json: file is missing or not readable. Restore it, $again"
found=$(awk '/^ *"version": *"[0-9]/ { n++ } END { print n + 0 }' package.json) || fail "package.json: awk could not read it. Fix the error above, $again"
[ "$found" -eq 1 ] || fail "package.json: need one version that starts with a digit, found $found. Correct the file, $again"
version=$(awk -F'"' '/^ *"version": *"[0-9]/ { print $4 }' package.json) || fail "package.json: awk could not read it. Fix the error above, $again"
case $version in
  *[!0-9A-Za-z.+-]*) fail "package.json: version $version has a character that is not allowed. Correct it, $again" ;;
esac

tmp=$(mktemp -d "${TMPDIR:-/tmp}/sync-version.XXXXXX") || fail "cannot make a temporary folder. Free disk space or set TMPDIR, $again"
trap 'rm -rf -- "$tmp" || printf "sync-version: the temporary folder %s could not be removed. The result of the sync does not change. Delete the folder by hand. [run %s]\n" "$tmp" "$run" >&2' EXIT

# Writes the new content of one file to $tmp. The awk program exits 3 unless it changed one line.
prepare() {
  [ -f "$1" ] && [ -r "$1" ] || fail "$1: file is missing or not readable. Restore it, $again"
  code=0
  awk -v v="$version" "$2" "$1" > "$tmp/$3" || code=$?
  case $code in
    0) ;;
    3) fail "$1: no single version line to change. Restore that line, $again" ;;
    *) fail "$1: awk could not make the new content (exit $code). Fix the error above, $again" ;;
  esac
}

prepare Cargo.toml '/^\[/ { insec = ($0 == "[package]") }
insec && /^version = "/ { $0 = "version = \"" v "\""; n++ }
{ print }
END { exit (n == 1 ? 0 : 3) }' 1

prepare Cargo.lock 'want && /^version = "/ { $0 = "version = \"" v "\""; n++ }
{ want = ($0 == "name = \"fideslayer\""); print }
END { exit (n == 1 ? 0 : 3) }' 2

prepare plugin/.claude-plugin/plugin.json '/^ *"version": "[0-9]/ { sub(/: *"[^"]*"/, ": \"" v "\""); n++ }
{ print }
END { exit (n == 1 ? 0 : 3) }' 3

prepare plugin/scripts/merge-check.sh '/^version=v[0-9]/ { $0 = "version=v" v; n++ }
{ print }
END { exit (n == 1 ? 0 : 3) }' 4

# Check every file before the first write, so that a failure changes nothing.
for file in Cargo.toml Cargo.lock plugin/.claude-plugin/plugin.json plugin/scripts/merge-check.sh; do
  [ -w "$file" ] || fail "$file: file is not writable. Correct its permissions, $again"
done

# Writing with cat keeps the file mode.
put() {
  cat "$tmp/$1" > "$2" || fail "$2: write failed. Some files can have version $version and some the old one, and $2 can be cut short. Restore it with \"git checkout -- $2\", $again"
}
put 1 Cargo.toml
put 2 Cargo.lock
put 3 plugin/.claude-plugin/plugin.json
put 4 plugin/scripts/merge-check.sh
