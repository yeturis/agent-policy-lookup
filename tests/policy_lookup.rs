use business_policy_lookup::{Corpus, Query};
use chrono::NaiveDate;
use rmcp::{ServiceExt, model::CallToolRequestParams, object, transport::TokioChildProcess};
use serde_json::{Value, json};

const FIXTURE: &str = include_str!("../fixtures/expense-policy.json");
const TOOL: &str = "resolve_applicable_policy";

fn date(value: &str) -> NaiveDate {
    value.parse().unwrap()
}

fn resolve(corpus: &Corpus, team: &str, region: &str, effective: &str, known: &str) -> Value {
    serde_json::to_value(corpus.resolve(
        Query {
            topic: "domestic-meal-expense".into(),
            team: team.into(),
            region: region.into(),
            effective_on: date(effective),
            known_on: Some(date(known)),
        },
        date("2025-12-01"),
    ))
    .unwrap()
}

#[test]
fn effective_date_and_knowledge_cutoff_are_independent() {
    let corpus = Corpus::from_json(FIXTURE).unwrap();
    for (team, effective, known, cents, rule) in [
        ("sales", "2025-06-30", "2025-08-15", 5000, "base-us-meal"),
        ("sales", "2025-07-01", "2025-07-09", 5000, "base-us-meal"),
        ("sales", "2025-07-01", "2025-07-10", 6500, "sales-us-update"),
        ("sales", "2025-08-15", "2025-08-15", 6500, "sales-us-update"),
        (
            "engineering",
            "2025-08-15",
            "2025-08-15",
            5000,
            "base-us-meal",
        ),
    ] {
        let result = resolve(&corpus, team, "us", effective, known);
        assert_eq!(result["status"], "resolved", "{result}");
        assert_eq!(
            result["limit"],
            json!({ "minor_units": cents, "currency": "USD" })
        );
        assert_eq!(result["controlling"][0]["rule_id"], rule);
        assert_eq!(result["known_on"], known);
    }

    let result = resolve(&corpus, "sales", "us", "2025-08-15", "2025-08-15");
    assert_eq!(
        result["excluded"],
        json!([
            { "rule_id": "base-us-meal", "reason": "superseded" },
            { "rule_id": "chat-us-meal", "reason": "advisory_only" },
            { "rule_id": "sales-sop-meal", "reason": "lower_authority" }
        ])
    );
}

#[test]
fn equal_authority_conflict_is_not_decided_by_recency() {
    let corpus = Corpus::from_json(FIXTURE).unwrap();
    let conflict = resolve(&corpus, "sales", "us", "2025-10-10", "2025-10-10");
    assert_eq!(conflict["status"], "conflict");
    assert!(conflict.get("limit").is_none());
    assert_eq!(conflict["competing"][0]["rule_id"], "bulletin-us-meal");
    assert_eq!(conflict["competing"][1]["rule_id"], "sales-us-update");

    // Historical replay keeps the conflict; reviewing the date with current knowledge can differ.
    for (effective, known) in [("2025-10-10", "2025-10-20"), ("2025-11-01", "2025-10-19")] {
        let result = resolve(&corpus, "sales", "us", effective, known);
        assert_eq!(result["status"], "resolved");
        assert_eq!(result["limit"]["minor_units"], 6500);
    }
}

#[test]
fn insufficient_authority_and_unknown_scope_do_not_produce_an_answer() {
    let corpus = Corpus::from_json(FIXTURE).unwrap();
    for (team, region, known, reason) in [
        ("sales", "ca", "2025-08-15", "advisory_sources_only"),
        ("sales", "gb", "2025-08-15", "no_applicable_rule"),
        ("sale", "us", "2025-08-15", "unknown_team_or_region"),
        ("sales", "us", "2025-12-02", "knowledge_cutoff_in_future"),
    ] {
        let result = resolve(&corpus, team, region, "2025-08-15", known);
        assert_eq!(result["status"], "unknown");
        assert_eq!(result["reason"], reason);
        assert!(result.get("limit").is_none());
    }
}

#[test]
fn validates_metadata_and_rejects_unauthorized_supersession() {
    for (index, predecessor) in [
        (0, "sales-us-update"),
        (1, "missing"),
        (2, "base-us-meal"),
        (3, "base-us-meal"),
    ] {
        let mut fixture: Value = serde_json::from_str(FIXTURE).unwrap();
        fixture["rules"][index]["supersedes"] = json!([predecessor]);
        assert!(Corpus::from_json(&fixture.to_string()).is_err());
    }
    let mut reordered: Value = serde_json::from_str(FIXTURE).unwrap();
    reordered["rules"].as_array_mut().unwrap().reverse();
    let after = Corpus::from_json(&reordered.to_string()).unwrap();
    let before = Corpus::from_json(FIXTURE).unwrap();
    assert_eq!(
        resolve(&before, "sales", "us", "2025-10-01", "2025-10-01"),
        resolve(&after, "sales", "us", "2025-10-01", "2025-10-01")
    );
}

#[tokio::test]
async fn mcp_exposes_one_discoverable_read_only_tool() {
    for binary in [
        env!("CARGO_BIN_EXE_business-policy-lookup"),
        env!("CARGO_BIN_EXE_agent-policy-lookup"),
    ] {
        let mut command = tokio::process::Command::new(binary);
        command.arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/fixtures/expense-policy.json"
        ));
        let client = ().serve(TokioChildProcess::new(command).unwrap()).await.unwrap();
        let tools = client.list_all_tools().await.unwrap();
        let [tool] = tools.as_slice() else {
            panic!("expected one MCP tool")
        };
        assert_eq!(tool.name, TOOL);
        assert_eq!(
            tool.annotations.as_ref().and_then(|a| a.read_only_hint),
            Some(true)
        );
        assert!(
            tool.description
                .as_deref()
                .unwrap()
                .contains("reimbursement cap")
        );

        let result = client
            .call_tool(CallToolRequestParams::new(TOOL).with_arguments(object!({
                "topic": "domestic-meal-expense", "team": "sales", "region": "us",
                "effective_on": "2025-08-15", "known_on": "2025-08-16"
            })))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        assert_eq!(result["limit"]["minor_units"], 6500);
        assert_eq!(
            result["controlling"][0]["locator"],
            "expense-sources.md#us-sales-update"
        );

        let unsupported = client
            .call_tool(CallToolRequestParams::new(TOOL).with_arguments(object!({
                "topic": "domestic-meal-expense", "team": "sales", "region": "us",
                "effective_on": "2025-08-15", "priority": 50
            })))
            .await;
        assert!(unsupported.is_err() || unsupported.unwrap().is_error == Some(true));
        client.cancel().await.unwrap();
    }
}
