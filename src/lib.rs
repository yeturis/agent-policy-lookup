use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Query {
    /// What rule to look up. The demo supports domestic-meal-expense.
    pub topic: String,
    /// Concrete team identifier, such as sales or engineering. Do not guess missing scope.
    pub team: String,
    /// Concrete region identifier, such as us or ca. Do not guess missing scope.
    pub region: String,
    /// Business date being evaluated (YYYY-MM-DD), such as the date the expense was incurred.
    #[schemars(with = "String")]
    pub effective_on: NaiveDate,
    /// Optional historical cutoff (YYYY-MM-DD). Omit to use what is known today.
    #[schemars(with = "Option<String>")]
    pub known_on: Option<NaiveDate>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCorpus {
    teams: BTreeSet<String>,
    regions: BTreeSet<String>,
    sources: Vec<Source>,
    rules: Vec<Rule>,
    #[serde(default)]
    withdrawals: Vec<Withdrawal>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    id: String,
    title: String,
    priority: Option<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    id: String,
    topic: String,
    source: String,
    locator: String,
    team: Option<String>,
    region: Option<String>,
    effective_from: NaiveDate,
    effective_until: Option<NaiveDate>,
    recorded_on: NaiveDate,
    limit: ExpenseLimit,
    #[serde(default)]
    supersedes: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExpenseLimit {
    pub minor_units: u64,
    pub currency: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Withdrawal {
    rule: String,
    recorded_on: NaiveDate,
}

#[derive(Debug, Serialize)]
pub struct Resolution<'a> {
    pub effective_on: NaiveDate,
    pub known_on: NaiveDate,
    #[serde(flatten)]
    pub outcome: Outcome<'a>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome<'a> {
    Resolved {
        limit: &'a ExpenseLimit,
        controlling: Vec<Citation<'a>>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        excluded: Vec<Exclusion<'a>>,
    },
    Conflict {
        competing: Vec<Citation<'a>>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        excluded: Vec<Exclusion<'a>>,
    },
    Unknown {
        reason: &'static str,
    },
}

#[derive(Debug, Serialize)]
pub struct Exclusion<'a> {
    rule_id: &'a str,
    reason: &'static str,
}

#[derive(Debug, Serialize)]
pub struct Citation<'a> {
    rule_id: &'a str,
    source_id: &'a str,
    title: &'a str,
    locator: &'a str,
    priority: u16,
    team: Option<&'a str>,
    region: Option<&'a str>,
    effective_from: NaiveDate,
    effective_until: Option<NaiveDate>,
    recorded_on: NaiveDate,
    limit: &'a ExpenseLimit,
}

pub struct Corpus {
    teams: BTreeSet<String>,
    regions: BTreeSet<String>,
    sources: BTreeMap<String, Source>,
    by_topic: BTreeMap<String, Vec<Rule>>,
    withdrawn_on: BTreeMap<String, NaiveDate>,
}

impl Corpus {
    pub fn from_json(json: &str) -> Result<Self, String> {
        let raw: RawCorpus = serde_json::from_str(json).map_err(|error| error.to_string())?;
        if raw.teams.is_empty()
            || raw.regions.is_empty()
            || raw
                .teams
                .iter()
                .chain(&raw.regions)
                .any(|id| !identifier(id))
        {
            return Err("teams and regions must contain valid scope identifiers".into());
        }

        let mut sources = BTreeMap::new();
        for source in raw.sources {
            if !identifier(&source.id) || source.title.trim().is_empty() {
                return Err("source requires a valid identifier and title".into());
            }
            if sources.insert(source.id.clone(), source).is_some() {
                return Err("duplicate source ID".into());
            }
        }

        let mut ids = BTreeMap::new();
        for rule in &raw.rules {
            if !identifier(&rule.id)
                || !identifier(&rule.topic)
                || !sources.contains_key(&rule.source)
                || rule.locator.trim().is_empty()
                || rule
                    .team
                    .as_ref()
                    .is_some_and(|team| !raw.teams.contains(team))
                || rule
                    .region
                    .as_ref()
                    .is_some_and(|region| !raw.regions.contains(region))
                || rule
                    .effective_until
                    .is_some_and(|end| end <= rule.effective_from)
                || rule.limit.currency.len() != 3
                || !rule.limit.currency.bytes().all(|c| c.is_ascii_uppercase())
            {
                return Err(format!("invalid metadata for rule '{}'", rule.id));
            }
            if ids.insert(rule.id.as_str(), rule).is_some() {
                return Err(format!("duplicate rule ID '{}'", rule.id));
            }
        }

        for rule in &raw.rules {
            let priority = sources[&rule.source].priority;
            for predecessor in &rule.supersedes {
                let previous = ids.get(predecessor.as_str()).ok_or_else(|| {
                    format!("rule '{}' supersedes unknown rule '{predecessor}'", rule.id)
                })?;
                if priority.is_none()
                    || priority != sources[&previous.source].priority
                    || rule.topic != previous.topic
                    || rule.recorded_on <= previous.recorded_on
                    || !overlaps(rule, previous)
                {
                    return Err(format!(
                        "invalid supersession '{}' -> '{predecessor}'",
                        rule.id
                    ));
                }
            }
        }

        let mut withdrawn_on = BTreeMap::new();
        for withdrawal in raw.withdrawals {
            let rule = ids.get(withdrawal.rule.as_str()).ok_or_else(|| {
                format!("withdrawal refers to unknown rule '{}'", withdrawal.rule)
            })?;
            if withdrawal.recorded_on <= rule.recorded_on
                || withdrawn_on
                    .insert(withdrawal.rule.clone(), withdrawal.recorded_on)
                    .is_some()
            {
                return Err(format!("invalid withdrawal for '{}'", withdrawal.rule));
            }
        }

        let mut by_topic: BTreeMap<String, Vec<Rule>> = BTreeMap::new();
        for rule in raw.rules {
            by_topic.entry(rule.topic.clone()).or_default().push(rule);
        }
        for rules in by_topic.values_mut() {
            rules.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        }
        Ok(Self {
            teams: raw.teams,
            regions: raw.regions,
            sources,
            by_topic,
            withdrawn_on,
        })
    }

    pub fn resolve(&self, query: Query, today: NaiveDate) -> Resolution<'_> {
        let known_on = query.known_on.unwrap_or(today);
        let outcome = if known_on > today {
            Outcome::Unknown {
                reason: "knowledge_cutoff_in_future",
            }
        } else if !self.teams.contains(&query.team) || !self.regions.contains(&query.region) {
            Outcome::Unknown {
                reason: "unknown_team_or_region",
            }
        } else {
            self.select(&query, known_on)
        };
        Resolution {
            effective_on: query.effective_on,
            known_on,
            outcome,
        }
    }

    fn select(&self, query: &Query, known_on: NaiveDate) -> Outcome<'_> {
        let mut applicable = Vec::new();
        let mut excluded = Vec::new();
        if let Some(rules) = self.by_topic.get(&query.topic) {
            for rule in rules.iter().filter(|rule| {
                rule.recorded_on <= known_on
                    && self
                        .withdrawn_on
                        .get(&rule.id)
                        .is_none_or(|date| known_on < *date)
                    && rule.effective_from <= query.effective_on
                    && rule
                        .effective_until
                        .is_none_or(|end| query.effective_on < end)
                    && rule.team.as_ref().is_none_or(|team| team == &query.team)
                    && rule
                        .region
                        .as_ref()
                        .is_none_or(|region| region == &query.region)
            }) {
                let source = &self.sources[&rule.source];
                if let Some(priority) = source.priority {
                    applicable.push((rule, source, priority));
                } else {
                    excluded.push(Exclusion {
                        rule_id: &rule.id,
                        reason: "advisory_only",
                    });
                }
            }
        }
        let Some(highest) = applicable.iter().map(|(_, _, priority)| *priority).max() else {
            return Outcome::Unknown {
                reason: if excluded.is_empty() {
                    "no_applicable_rule"
                } else {
                    "advisory_sources_only"
                },
            };
        };
        let superseded: BTreeSet<_> = applicable
            .iter()
            .filter(|(_, _, priority)| *priority == highest)
            .flat_map(|(rule, _, _)| rule.supersedes.iter())
            .collect();
        let controlling: Vec<_> = applicable
            .into_iter()
            .filter_map(|(rule, source, priority)| {
                let reason = if priority < highest {
                    "lower_authority"
                } else if superseded.contains(&rule.id) {
                    "superseded"
                } else {
                    return Some(Citation {
                        rule_id: &rule.id,
                        source_id: &source.id,
                        title: &source.title,
                        locator: &rule.locator,
                        priority,
                        team: rule.team.as_deref(),
                        region: rule.region.as_deref(),
                        effective_from: rule.effective_from,
                        effective_until: rule.effective_until,
                        recorded_on: rule.recorded_on,
                        limit: &rule.limit,
                    });
                };
                excluded.push(Exclusion {
                    rule_id: &rule.id,
                    reason,
                });
                None
            })
            .collect();
        excluded.sort_unstable_by_key(|item| item.rule_id);
        match controlling.first() {
            Some(first) if controlling.iter().all(|item| item.limit == first.limit) => {
                Outcome::Resolved {
                    limit: first.limit,
                    controlling,
                    excluded,
                }
            }
            Some(_) => Outcome::Conflict {
                competing: controlling,
                excluded,
            },
            None => Outcome::Unknown {
                reason: "no_applicable_rule",
            },
        }
    }
}

fn identifier(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

fn overlaps(a: &Rule, b: &Rule) -> bool {
    let compatible = |x: &Option<String>, y: &Option<String>| x.is_none() || y.is_none() || x == y;
    compatible(&a.team, &b.team)
        && compatible(&a.region, &b.region)
        && a.effective_until.is_none_or(|end| b.effective_from < end)
        && b.effective_until.is_none_or(|end| a.effective_from < end)
}
