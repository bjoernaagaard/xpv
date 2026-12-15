//! Embedded 19-book visualization and tabular presentation catalog (`catalog/present.yml`).

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use anyhow::{Result, anyhow};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ir::FindingId;

const RAW_CATALOG: &str = include_str!("../catalog/present.yml");

static CATALOG: OnceLock<Result<BookCatalog, String>> = OnceLock::new();

/// Wilke severity, most severe first (`Wrong < Bad < Ugly`, Fundamentals of Data Visualization, Ch. 1).
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Deserialize,
    Serialize,
    JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Tier {
    Wrong,
    #[default]
    Bad,
    Ugly,
}

impl Tier {
    /// Whether this defect meets the minimum severity for a failing inspection.
    pub(crate) fn at_least(self, threshold: Self) -> bool {
        self <= threshold
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Wrong => "wrong",
            Self::Bad => "bad",
            Self::Ugly => "ugly",
        }
    }
}

/// Reference book metadata from `catalog/present.yml`.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub(crate) struct BookMeta {
    pub(crate) short: String,
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) sha256: String,
}

/// Citation pointing to a specific book, page, chapter, and verbatim quote.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub(crate) struct SourceRef {
    pub(crate) book: String,
    pub(crate) page: u32,
    pub(crate) chapter: String,
    pub(crate) quote: String,
}

/// Thematic defect grouping.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub(crate) struct GroupMeta {
    pub(crate) id: String,
    pub(crate) heading: String,
}

/// Runtime measurement fact category.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub(crate) struct FactMeta {
    pub(crate) id: String,
    pub(crate) text: String,
}

/// Presentation workflows used by the catalog and inspection checklist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Workflow {
    Charts,
    Tables,
    Views,
}

impl Workflow {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Charts => "charts",
            Self::Tables => "tables",
            Self::Views => "views",
        }
    }
}

/// Whether answering a catalog question requires human judgment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum RuleMode {
    Mechanical,
    Hybrid,
    Judgment,
}

/// One 19-book presentation principle/rule.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub(crate) struct Rule {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) tier: Tier,
    #[serde(default)]
    pub(crate) task: String,
    pub(crate) primary_workflow: Workflow,
    #[serde(default)]
    pub(crate) workflows: Vec<Workflow>,
    #[serde(default)]
    pub(crate) sources: Vec<SourceRef>,
    pub(crate) principle: String,
    pub(crate) text: String,
    #[serde(default)]
    pub(crate) look: String,
    #[serde(default)]
    pub(crate) kinds: Vec<String>,
    #[serde(default)]
    pub(crate) facts: Vec<String>,
    #[serde(default)]
    pub(crate) plotly: String,
    pub(crate) mode: RuleMode,
    #[serde(default)]
    pub(crate) scope: String,
}

/// One mechanical finding kind mapped to primary/secondary rules.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub(crate) struct FindingMeta {
    pub(crate) id: FindingId,
    #[serde(default)]
    pub(crate) questions: Vec<String>,
    #[serde(default)]
    pub(crate) group: String,
    #[serde(default)]
    pub(crate) rules: Vec<String>,
    #[serde(default)]
    pub(crate) cite: Option<SourceRef>,
}

/// Documented book disagreement and chosen default.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub(crate) struct Conflict {
    pub(crate) question: String,
    #[serde(default)]
    pub(crate) positions: BTreeMap<String, String>,
    pub(crate) chosen: String,
}

#[derive(Debug, Clone)]
struct FindingLookup {
    index: usize,
    primary_rule: usize,
    tier: Tier,
}

/// Full deserialized 19-book presentation catalog.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub(crate) struct BookCatalog {
    pub(crate) books: BTreeMap<String, BookMeta>,
    #[serde(default)]
    pub(crate) groups: Vec<GroupMeta>,
    #[serde(default)]
    pub(crate) facts: Vec<FactMeta>,
    #[serde(rename = "questions")]
    pub(crate) rules: Vec<Rule>,
    #[serde(default)]
    pub(crate) findings: Vec<FindingMeta>,
    #[serde(default)]
    pub(crate) conflicts: Vec<Conflict>,
    #[serde(skip)]
    rule_by_id: HashMap<String, usize>,
    #[serde(skip)]
    finding_by_id: HashMap<&'static str, FindingLookup>,
}

impl BookCatalog {
    /// Parses and caches the embedded 19-book presentation catalog.
    pub(crate) fn load_embedded() -> Result<&'static Self> {
        let cached = CATALOG.get_or_init(|| {
            let mut catalog = serde_saphyr::from_str::<Self>(RAW_CATALOG).map_err(|err| {
                format!("xpv failed to parse embedded catalog/present.yml: {err}")
            })?;
            catalog.rule_by_id = catalog
                .rules
                .iter()
                .enumerate()
                .map(|(i, rule)| (rule.id.clone(), i))
                .collect();
            for (index, finding) in catalog.findings.iter().enumerate() {
                let mut linked = finding
                    .questions
                    .iter()
                    .filter_map(|q| catalog.rule_by_id.get(q).copied());
                let primary_rule = linked
                    .next()
                    .expect("build.rs validates each finding's question links");
                let tier = linked.fold(catalog.rules[primary_rule].tier, |tier, i| {
                    tier.min(catalog.rules[i].tier)
                });
                catalog.finding_by_id.insert(
                    finding.id.as_str(),
                    FindingLookup {
                        index,
                        primary_rule,
                        tier,
                    },
                );
            }
            Ok(catalog)
        });
        cached.as_ref().map_err(|msg| anyhow!("{msg}"))
    }

    /// Severity of a finding: the most severe tier among the questions it answers.
    pub(crate) fn tier_for(&self, id: FindingId) -> Tier {
        self.finding_by_id[id.as_str()].tier
    }

    /// Resolves the canonical 19-book citation for a typed [`FindingId`].
    pub(crate) fn citation_for(&self, id: FindingId) -> String {
        self.short_citation(id.as_str())
    }

    /// Resolves a rule by question id or mechanical finding id.
    pub(crate) fn find_rule(&self, id: &str) -> Option<&Rule> {
        let index = self.rule_by_id.get(id).copied().or_else(|| {
            self.finding_by_id
                .get(id)
                .map(|finding| finding.primary_rule)
        })?;
        self.rules.get(index)
    }

    /// Resolves a short citation string (e.g. `Tufte 2001 p.56`) for any rule or finding id.
    pub(crate) fn short_citation(&self, id: &str) -> String {
        if let Some(finding) = self.finding_by_id.get(id)
            && let Some(cite) = &self.findings[finding.index].cite
        {
            return self.format_source(cite);
        }
        if let Some(rule) = self.find_rule(id)
            && let Some(src) = rule.sources.first()
        {
            return self.format_source(src);
        }
        "Wilke 2019".to_string()
    }

    /// Formats one `SourceRef` using the book's short author-year label.
    pub(crate) fn format_source(&self, src: &SourceRef) -> String {
        let short = self
            .books
            .get(&src.book)
            .map_or(src.book.as_str(), |b| b.short.as_str());
        format!("{short} p.{}", src.page)
    }

    /// Filters rules by optional workflow, tier, and case-insensitive search substring.
    pub(crate) fn filter_rules(
        &self,
        workflow: Option<&str>,
        tier: Option<Tier>,
        query: Option<&str>,
    ) -> Vec<&Rule> {
        let query = query.filter(|q| !q.is_empty());
        self.rules
            .iter()
            .filter(|r| {
                workflow.is_none_or(|wf| {
                    r.primary_workflow.as_str() == wf
                        || r.workflows.iter().any(|w| w.as_str() == wf)
                })
            })
            .filter(|r| tier.is_none_or(|t| r.tier == t))
            .filter(|r| {
                query.is_none_or(|needle| {
                    [&r.id, &r.principle, &r.text].iter().any(|field| {
                        field
                            .as_bytes()
                            .windows(needle.len())
                            .any(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
                    })
                })
            })
            .collect()
    }
}
