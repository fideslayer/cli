# fideslayer

The FidesLayer command line. Source available.

It has two commands for now:

- `fideslayer hook install` adds the FidesLayer merge hook to Claude Code and signs you in.
- `fideslayer merge check` is the hook itself. Claude Code runs it. You do not run it by hand.

## Install

1. Download the binary for your machine from the latest GitHub release:
   `fideslayer-aarch64-apple-darwin` (Apple silicon),
   `fideslayer-x86_64-apple-darwin` (Intel Mac) or
   `fideslayer-x86_64-unknown-linux-gnu` (Linux).
2. Make it executable and run the installer:

   ```sh
   chmod +x fideslayer-aarch64-apple-darwin
   ./fideslayer-aarch64-apple-darwin hook install
   ```

`hook install` does three things:

- Copies the binary to `~/.fideslayer/fideslayer`.
- Adds one `PreToolUse` entry to Claude Code's `settings.json` for the matcher
  `Bash|mcp__.*merge_pull_request`. It runs `~/.fideslayer/fideslayer merge check`.
  Other settings, and the file mode of `settings.json`, are kept. An older
  merge-hook entry is replaced.
- Starts sign-in in the browser. Tokens are stored in `~/.fideslayer/auth.json`
  with mode `0600`.

Running `hook install` again is safe. Use it to sign in again.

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

Build from source with `cargo build --release`. The binary is
`target/release/fideslayer`.

### Nix

Install the CLI from source with Nix on macOS or Linux. Nix needs flakes
enabled. Pass the flag on each command, or set it in `nix.conf`.

```sh
nix --extra-experimental-features 'nix-command flakes' run github:fideslayer/cli -- --help
nix --extra-experimental-features 'nix-command flakes' profile install github:fideslayer/cli
```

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

## Layout for generated commands

The commands above are written by hand, in `src/commands/`. Later, the commands
for the FidesLayer registry will be generated from the registry `openapi.json`.
Generated command modules go beside `src/commands/`, one module per API area.
The hand-written commands stay as they are. The generator is not built yet.

## Development

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

The tests use fake servers on loopback. They never call FidesLayer, and they
never touch your real home folder.

## License

Functional Source License, Version 1.1, ALv2 Future License. See `LICENSE`.
