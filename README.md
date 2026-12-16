# Business Policy Lookup

A standalone Rust MCP server for questions like **"What's the meal reimbursement cap for US Sales on the date I traveled?"** It returns the policy that governs, cites the original source, or says it cannot resolve the question. It does not grant approval or take action.

The design borrows [Zep/Graphiti's distinction between fact validity and recorded history](https://arxiv.org/abs/2501.13956). Rather than build a general memory graph, this kit uses a curated rule snapshot and explicit supersession links. A newer statement does not become more authoritative just because it was recorded later.

## Run it

```powershell
cargo test --locked
cargo build --locked
```

In an MCP client's stdio configuration, register the executable with one argument: the absolute path to the corpus JSON. For example:

```json
{
  "mcpServers": {
    "business-policy-lookup": {
      "command": "C:\\path\\to\\target\\debug\\business-policy-lookup.exe",
      "args": ["C:\\path\\to\\fixtures\\expense-policy.json"]
    }
  }
}
```

Load that configuration and ask: **"On August 15, 2025, what was the domestic meal reimbursement cap for US Sales?"** The only tool, `resolve_applicable_policy`, should return USD 65 and cite the Finance policy update. If calling it directly, the arguments are:

```json
{
  "topic": "domestic-meal-expense",
  "team": "sales",
  "region": "us",
  "effective_on": "2025-08-15"
}
```

The bundled source documents and typed [snapshot](fixtures/expense-policy.json) are synthetic. Returned source locators refer to [expense-sources.md](fixtures/expense-sources.md) next to the snapshot. Currency amounts use integer minor units, so `6500 USD` means USD 65.00.

## How it decides

1. **Business time:** When did the rule apply? `effective_from` is inclusive; `effective_until` is exclusive. Match the requested team and region, with absent scope fields meaning all configured teams or regions.
2. **Recorded time:** What information was known then? Include only records known by `known_on`, and exclude any entry withdrawn by that day. Both are UTC calendar dates, not timestamps. `known_on` defaults to today in UTC. A withdrawal corrects the recorded history; set an effective end date when a rule was valid until a specific day.
3. **Authority:** Higher source priority wins among applicable rules. Advisory entries never control. At equal priority, an explicit supersession link between applicable rules can displace an older rule; neither recency nor narrower scope alone breaks a tie. If the remaining authoritative sources disagree, return `conflict`, not a guessed cap.

The fixtures test late-recorded changes, a newer SOP and chat that cannot override Finance, and a conflicting bulletin. Looking up October 10 as known on October 10 returns both competing policies. Asking about the same expense as known on October 20 returns the surviving Finance rule after the withdrawal.

The snapshot is read at startup and rejected if invalid. Keep ingestion and source priorities under operator control; the agent cannot change them through MCP. Scope matching determines applicability, **not access permission**. Serve only snapshots the caller is allowed to see. This version does not extract rules from raw documents, manage a shared knowledge graph, or enforce policy on writes.

## License

This repository is [MIT-licensed](LICENSE). Dependencies retain their own licenses. The repository ships source and synthetic examples, not dependency source or binaries.
