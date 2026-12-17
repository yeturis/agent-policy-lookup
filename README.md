# Business Policy Lookup

**Find the rule that applied, not just the newest thing someone said.** Business Policy Lookup is a read-only Rust MCP server that checks company rules by team, region, effective date, and what was known at the time. It cites the controlling source or reports that it cannot resolve the question.

[Quickstart](#quickstart) | [Evaluation cases](#evaluation-cases) | [How it decides](#how-it-decides)

> **"What was the domestic meal cap for US Sales on August 15, 2025?"**
>
> **$65**, per the [Finance policy update](fixtures/expense-sources.md#us-sales-update). The Sales SOP says $85 and a newer chat says $100, but neither overrides Finance.

```mermaid
flowchart LR
    Ask["Rule question, business date, and scope"] --> Filter["Find records applicable and known at the requested dates"]
    Filter --> Authority["Compare source authority and explicit replacements"]
    Authority -->|Agreement| Cite["Return the controlling rule and citation"]
    Authority -->|Conflict or no controlling source| Unknown["Explain why no answer can be given"]
```

## Quickstart

**Run the evaluation without an MCP client or model.** Build and run the test suite against the synthetic expense corpus:

```powershell
cargo test --locked --test policy_lookup
```

Requires Rust with Cargo.

<details>
<summary>Try it with your own MCP client</summary>

```powershell
cargo build --locked
```

The build produces the compatibility name `business-policy-lookup` and the
repository-matching `agent-policy-lookup` name. They expose the same MCP server.
Register either binary using stdio and give it the absolute path to the bundled
JSON snapshot:

```json
{
  "mcpServers": {
    "agent-policy-lookup": {
      "type": "stdio",
      "command": "C:\\path\\to\\target\\debug\\agent-policy-lookup.exe",
      "args": ["C:\\path\\to\\fixtures\\expense-policy.json"]
    }
  }
}
```

Ask the question at the top of this page. The MCP tool `resolve_applicable_policy` should return `resolved`, with the Finance policy update as the controlling source. To call it directly:

```json
{
  "topic": "domestic-meal-expense",
  "team": "sales",
  "region": "us",
  "effective_on": "2025-08-15"
}
```

Currency amounts are integer minor units: `6500` with `currency: "USD"` means USD 65.00. Returned source locators refer to [expense-sources.md](fixtures/expense-sources.md) beside the [JSON snapshot](fixtures/expense-policy.json).

</details>

## Evaluation cases

The checked-in [corpus](fixtures/expense-policy.json) and [tests](tests/policy_lookup.rs) show exactly where the resolver should give an answer and where it should abstain. No source describes an actual company policy.

| What you look up | Expected result |
|---|---|
| July 1 US Sales meal, as known July 9 | **$50.** The $65 update had an effective date of July 1 but was not recorded yet. |
| Same expense, as known July 10 | **$65.** The newly recorded update applies to that earlier expense date. |
| October 10 US Sales meal, as known October 10 | **Conflict.** Two Finance sources say $65 and $75; neither supersedes the other. |
| Same October expense, as known October 20 | **$65.** The conflicting bulletin has now been withdrawn. |
| Canadian Sales meal on August 15 | **Unknown.** There is only a chat message, not a controlling policy. |

## How it decides

1. **Business time:** When did the rule apply? `effective_from` is inclusive; `effective_until` is exclusive. Match the requested team and region, with absent scope fields meaning all configured teams or regions.
2. **Recorded time:** What information was known then? Include only records known by `known_on`, and exclude any entry withdrawn by that day. Both are UTC calendar dates, not timestamps. `known_on` defaults to today in UTC. A withdrawal corrects the recorded history; set an effective end date when a rule was valid until a specific day.
3. **Authority:** Higher source priority wins among applicable rules. Advisory entries never control. At equal priority, an explicit supersession link between applicable rules can displace an older rule; neither recency nor narrower scope alone breaks a tie. If the remaining authoritative sources disagree, return `conflict`, not a guessed cap.

This borrows [Zep/Graphiti's distinction between fact validity and recorded history](https://arxiv.org/abs/2501.13956), then adds explicit source authority for the expense example. There is no model call or general memory graph inside the resolver.

## Deployment boundary

The server reads a curated snapshot at startup and rejects invalid metadata. It does not extract rules from raw documents, grant approval, or enforce writes. Scope determines which rule applies, **not who can read it**. Serve only snapshots the caller is allowed to see.

**Related kit:** [Agent Audit](https://github.com/yeturis/agent-audit) rechecks evidence at a simulated write boundary. It does not depend on this lookup server.

## License

This repository is [MIT-licensed](LICENSE). Dependencies retain their own licenses. The repository ships source and synthetic examples, not dependency source or binaries.
