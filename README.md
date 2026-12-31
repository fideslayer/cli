# fideslayer

The FidesLayer command line. Source available.

- `fideslayer hook install` adds the FidesLayer merge hook to Claude Code and signs you in.
- `fideslayer merge check` is the hook itself. Claude Code runs it. You do not run it by hand.
- Every other command calls one FidesLayer API operation. See [API commands](#api-commands).

## Install

1. Download the binary for your machine from the latest GitHub release:
   `fideslayer-aarch64-apple-darwin` (Apple silicon),
   `fideslayer-x86_64-apple-darwin` (Intel Mac),
   `fideslayer-x86_64-unknown-linux-gnu` (Linux) or
   `fideslayer-x86_64-pc-windows-msvc.exe` (Windows).
2. Make it executable and run the installer:

   ```sh
   chmod +x fideslayer-aarch64-apple-darwin
   ./fideslayer-aarch64-apple-darwin hook install
   ```

`hook install` does three things:

- Copies the binary to `~/.fideslayer/fideslayer`.
- Adds one `PreToolUse` entry to Claude Code's `settings.json` for the matcher
  `Bash|Monitor|mcp__.*(merge_pull_request|enable_pr_auto_merge)`. It runs `~/.fideslayer/fideslayer merge check`.
  Other settings, and the file mode of `settings.json`, are kept. An older
  merge-hook entry is replaced.
- Starts sign-in in the browser. Tokens are stored in `~/.fideslayer/auth.json`
  with mode `0600`.

Running `hook install` again is safe. Use it to sign in again.

### Install with the script

One command downloads the binary for your machine, checks it, and installs it to
`~/.local/bin/fideslayer`:

```sh
curl -fsSL https://raw.githubusercontent.com/fideslayer/cli/main/install.sh | sh
```

Then run `fideslayer hook install`. The script supports macOS (Apple silicon and
Intel) and Linux (x86_64). It is `install.sh` in this repository.

#### Download and verify by hand

Use these steps for each platform. Replace `<target>` with one of these:
`aarch64-apple-darwin` (Apple silicon), `x86_64-apple-darwin` (Intel Mac) or
`x86_64-unknown-linux-gnu` (Linux).

1. Download the binary and its checksum from the latest release:

   ```sh
   curl -fsSLO https://github.com/fideslayer/cli/releases/latest/download/fideslayer-<target>
   curl -fsSLO https://github.com/fideslayer/cli/releases/latest/download/fideslayer-<target>.sha256
   ```

2. Check the checksum. The output must say `OK`.

   ```sh
   shasum -a 256 -c fideslayer-<target>.sha256    # macOS
   sha256sum -c fideslayer-<target>.sha256        # Linux
   ```

3. Verify the build provenance with the GitHub CLI, `gh`:

   ```sh
   gh attestation verify fideslayer-<target> --repo fideslayer/cli
   ```

4. Install the binary, then run the hook install:

   ```sh
   chmod +x fideslayer-<target>
   mkdir -p ~/.local/bin && mv fideslayer-<target> ~/.local/bin/fideslayer
   fideslayer hook install
   ```

### Install with Homebrew

Run `brew install fideslayer/tap/fideslayer`, then `fideslayer hook install`.
Run the hook install again after each `brew upgrade`.

### Cargo

With a Rust toolchain, install from crates.io:

```sh
cargo install fideslayer
```

### Windows

Run this in PowerShell, Windows PowerShell 5.1 or `pwsh`:

```powershell
irm https://raw.githubusercontent.com/fideslayer/cli/main/install.ps1 | iex
```

The script downloads the latest `fideslayer-x86_64-pc-windows-msvc.exe`, checks
its SHA256, and runs `hook install`. If `gh` is installed, the script also runs
`gh attestation verify`. If `gh` is missing, the script says that provenance was
not checked. The hook needs `gh`, installed and signed in, as on other systems.

### Verify a download

Each release binary has a build provenance attestation. GitHub-hosted runners
build the binary from this repository, and GitHub signs the attestation. To
check that a downloaded binary came from this code, run the GitHub CLI, `gh`:

```sh
gh attestation verify fideslayer-aarch64-apple-darwin --repo fideslayer/cli
```

The command fails when the binary does not match a build from this
repository. Pass the file you downloaded.

The hook needs the GitHub CLI, `gh`, installed and signed in. The hook runs `gh`
to find each pull request. If `gh` is missing, the hook says to install it. If
`gh` is not signed in, the hook says to run `gh auth login`.

Build from source with `git submodule update --init` and `cargo build --release`. The binary is
`target/release/fideslayer`.

### Nix

Install the CLI from source with Nix 2.27 or later on macOS or Linux. Nix needs
flakes enabled. Pass the flag on each command, or set it in `nix.conf`. Do not use
the `github:fideslayer/cli` address: Nix does not fetch submodules for it.

```sh
nix --extra-experimental-features 'nix-command flakes' run git+https://github.com/fideslayer/cli -- --help
nix --extra-experimental-features 'nix-command flakes' profile install git+https://github.com/fideslayer/cli
```

## Claude Code plugin, for cloud sessions too

This repository is also a plugin marketplace. The plugin in `plugin/` holds the
merge check, the FidesLayer MCP server and a skill that says how to get a pull
request approved. Use it in Claude Code on the web, where `hook install` cannot
work: each session starts from an empty container and has no browser.

On your machine:

```sh
claude plugin marketplace add fideslayer/cli
claude plugin install fideslayer@fideslayer
```

The check needs a sign-in: set `FIDESLAYER_ACCESS_TOKEN`, or use `hook install`
in place of the plugin. Do not use both, or every merge is checked twice.

Until the v0.2.0 release exists, the plugin blocks every merge command.

For cloud sessions:

1. Turn on the plugin for your claude.ai account or organization at
   https://claude.ai/customize/plugins. A repository's `.claude/settings.json`
   does not install it in a cloud session.
2. Add `https://mcp.fideslayer.com/mcp` as a connector at
   https://claude.ai/customize/connectors and sign in there.
3. Give the merge check a token: set `FIDESLAYER_ACCESS_TOKEN` in the cloud
   environment. The check does not refresh it, so replace it when it expires.
   Environment variables are stored as plain text. You can instead save the
   token as a network secret for `registry.fideslayer.com` and set the variable
   to any placeholder.
4. Start a new session.

Without a token that works, the check cannot ask FidesLayer. That includes an
expired token, a session without `gh`, and a network that does not allow
`registry.fideslayer.com`. A cloud session has no record of tracked
repositories, so it then allows the merge and shows a warning. Make
`FidesLayer / validation` a required check to enforce approval.

At session start, and again on a merge command if that failed, the plugin
downloads this repository's release binary and checks it against the release
checksum. The download needs `github.com` and
`release-assets.githubusercontent.com`.

## What the hook checks

The hook looks at each Bash command and each MCP tool call before Claude Code
runs it. A merge is a `gh pr merge` call, or a merge through `gh api`. The
check asks FidesLayer whether the pull request's head commit is approved. If it
is not, the merge is blocked and the agent gets the reason. The merge check
itself is in the `merge-hook` library.

## Not enforcement

The hook is a local guard. It runs on the developer's machine, inside the
agent's own hook. A command that hides `gh`, or an agent that edits its
settings, is not stopped. Enforce rules that must hold with GitHub branch
protection.

## API commands

Each operation in the FidesLayer API is a command. Sign in first with
`hook install`, or set `FIDESLAYER_ACCESS_TOKEN`.

```sh
fideslayer --help                      # all commands
fideslayer create-system --help        # arguments and the body schema
fideslayer list-workspaces
fideslayer list-runs --system-id <id>
fideslayer create-system --body '{"name": "Shop", "workspace_id": "<id>"}'
fideslayer update-flow <flow_id> --body - < flow.json
```

The answer goes to stdout as the API sends it. On an error, the status, the
message and a trace code go to stderr, and the exit code is 1. Give the trace
code when support asks for it. Delete commands do not ask first.

The commands come from `openapi.json` in the `registry` submodule, when the CLI
runs. To get new API operations, move the submodule:

```sh
git submodule update --remote registry
```

## Development

```sh
git submodule update --init
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

The tests use fake servers on loopback. They never call FidesLayer, and they
never touch your real home folder.

### Add a changeset

A pull request that changes files outside `.changeset/` and `.github/` needs a changeset.

```sh
npm install --no-package-lock
npx changeset
```

Pick `fideslayer-cli` and the bump. For a change with no release note, run
`npx changeset add --empty` instead.

### Make a release

```sh
npm install --no-package-lock
npm run version
```

`npm run version` sets the version in `package.json`, `Cargo.toml`,
`Cargo.lock`, `plugin/.claude-plugin/plugin.json` and
`plugin/scripts/merge-check.sh`, and writes `CHANGELOG.md`. Commit all the
changed files and `CHANGELOG.md`, then open a pull request titled, for example,
`chore: release 0.3.1`. Merge it, then push the tag `v0.3.1`. The tag starts
the release.

## License

Functional Source License, Version 1.1, ALv2 Future License. See `LICENSE`.
