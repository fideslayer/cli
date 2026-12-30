#!/bin/sh
# Tests for the crates.io token exchange in the "Publish to crates.io" step of
# .github/workflows/publish.yml. The step is copied out of the workflow file
# (lines from "set -eu" up to the "::add-mask::" line), so the test runs the
# real logic. A stub curl on PATH answers each call. No network is used.
# Run from the repository root: sh tests/publish_token_exchange.sh

set -eu

here=$(cd "$(dirname "$0")" && pwd)
publish_yml="$here/../.github/workflows/publish.yml"
work=$(mktemp -d "${TMPDIR:-/tmp}/publish-token-test.XXXXXX")
bin="$work/bin"
failed=0
run_id=test-run-1

cleanup() {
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

mkdir -p "$bin"

# The stub curl. CASE picks the crates.io answer. The GitHub OIDC call is the
# one whose arguments do not name trusted_publishing.
cat >"$bin/curl" <<'EOF'
#!/bin/sh
case "$*" in
  *trusted_publishing*)
    case "$CASE" in
      # Like crates.io, refuse the request unless it names the workflow's User-Agent.
      ok)
        case "$*" in
          *"-A fideslayer-cli-publish"*) printf '{"token":"stub-token"}\n200\n' ;;
          *) printf '{"errors":[{"detail":"forbidden"}]}\n403\n' ;;
        esac
        ;;
      bad) printf '{"errors":[{"detail":"forbidden"}]}\n403\n' ;;
      down) exit 6 ;;
      not-json) printf '<html>not json</html>\n200\n' ;;
    esac
    ;;
  *)
    if [ "$CASE" = oidc-fails ]; then
      exit 22
    fi
    printf '{"value":"stub-oidc"}\n'
    ;;
esac
EOF
chmod +x "$bin/curl"

# Copy the step body from publish.yml, remove 10 spaces of YAML indent, and
# add a line that prints the token. The copy must run in bash with pipefail,
# the same shell GitHub uses for run steps.
{
  sed -n '/^          set -eu$/,/^          echo "::add-mask::/{/::add-mask::/!p;}' "$publish_yml" |
    sed 's/^          //'
  # shellcheck disable=SC2016
  printf '%s\n' 'printf "TOKEN=%s\n" "$token"'
} >"$work/step.sh"

# run_case <stub case>: runs the step with the stub. Sets status and out.
run_case() {
  status=0
  out=$(env -i PATH="$bin:$PATH" GITHUB_RUN_ID="$run_id" CASE="$1" \
    ACTIONS_ID_TOKEN_REQUEST_TOKEN=stub-request-token \
    ACTIONS_ID_TOKEN_REQUEST_URL="https://stub.invalid/oidc?run=1" \
    FIRST_PUBLISH_TOKEN= \
    bash -eo pipefail "$work/step.sh" 2>&1) || status=$?
}

name="ok: token is exchanged and printed"
run_case ok
if [ "$status" -eq 0 ] && printf '%s\n' "$out" | grep -q '^TOKEN=stub-token$'; then
  pass "$name"
else
  fail "$name" "status $status: $out"
fi

name="bad: crates.io answers 403, step exits 1 with run id"
run_case bad
if [ "$status" -eq 1 ] &&
  printf '%s\n' "$out" | grep -q 'crates.io refused the token exchange with HTTP 403' &&
  printf '%s\n' "$out" | grep -q "Run id: $run_id"; then
  pass "$name"
else
  fail "$name" "status $status: $out"
fi

name="down: crates.io unreachable, step exits 1 with run id"
run_case down
if [ "$status" -eq 1 ] &&
  printf '%s\n' "$out" | grep -q 'could not reach crates.io' &&
  printf '%s\n' "$out" | grep -q "Run id: $run_id"; then
  pass "$name"
else
  fail "$name" "status $status: $out"
fi

name="oidc-fails: GitHub OIDC request fails, step exits 1 with run id"
run_case oidc-fails
if [ "$status" -eq 1 ] &&
  printf '%s\n' "$out" | grep -q 'could not get a GitHub OIDC token' &&
  printf '%s\n' "$out" | grep -q "Run id: $run_id"; then
  pass "$name"
else
  fail "$name" "status $status: $out"
fi

name="not-json: crates.io sends a 200 body that is not JSON, step exits 1 with run id"
run_case not-json
if [ "$status" -eq 1 ] &&
  printf '%s\n' "$out" | grep -q 'crates.io sent a reply that is not JSON' &&
  printf '%s\n' "$out" | grep -q "Run id: $run_id"; then
  pass "$name"
else
  fail "$name" "status $status: $out"
fi

if [ "$failed" -ne 0 ]; then
  printf '%s publish token exchange test(s) failed\n' "$failed"
  exit 1
fi
printf 'all publish token exchange tests passed\n'
