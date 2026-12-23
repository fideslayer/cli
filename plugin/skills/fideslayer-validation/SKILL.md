---
name: fideslayer-validation
description: Use when a pull request merge was blocked by FidesLayer, when the FidesLayer / validation check is red or missing, or before merging a pull request of a repository that FidesLayer tracks.
---

# Get a pull request approved by FidesLayer

FidesLayer approves a merge only when every System of the repository approved
the exact head commit. A new push needs a new approval. A hook that cannot
check (no token, say) only warns when it has not seen the repository before:
that warning is not an approval.

1. Get the head commit: `gh api repos/<owner>/<repo>/pulls/<number> --jq .head.sha`.
2. With the FidesLayer MCP tools, read the validation of that commit for each
   System the block message names (`get_pr_validation`).
3. Create the missing runs (`start_missing_runs` or `create_run_for_flow` with
   `execution_target: local_agent`), run the tests they describe, and submit each
   report with `submit_run_result`. Report what you saw. Never report a test you
   did not run.
4. Merge again with `--match-head-commit <sha>`.

If the run needs a person to approve or review it, say so and stop.

## When the tools are missing

- No FidesLayer tools: the MCP server is not signed in. In a cloud session, the
  user adds `https://mcp.fideslayer.com/mcp` as a connector at
  https://claude.ai/customize/connectors, then starts a new session.
- "signed out" from the merge check: in a cloud session, the environment needs
  `FIDESLAYER_ACCESS_TOKEN`. Ask the user. Never ask them to paste it into the chat.
- On the user's own machine: ask them to sign in to the MCP server with `/mcp`.
  For the merge check, do what its message says.

Never work around a blocked merge: no `curl` to GitHub, no merge from a script,
no edit of hooks or settings.
