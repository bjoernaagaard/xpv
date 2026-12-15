//! Embedded 19-book visualization and tabular presentation catalog (`catalog/present.yml`).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use anyhow::{Result, anyhow};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ir::FindingId;

const RAW_CATALOG: &str = include_str!("../catalog/present.yml");

static CATALOG: OnceLock<Result<BookCatalog, String>> = OnceLock::new();

/// Wilke's three-tier defect severity (Fundamentals of Data Visualization, Ch. 1).
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    clap::ValueEnum,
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
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    #[expect(
        dead_code,
        reason = "deserialized from embedded catalog/present.yml book entries"
    )]
    pub(crate) path: String,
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

/// One 19-book presentation principle/rule.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub(crate) struct Rule {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) tier: Tier,
    #[serde(default)]
    pub(crate) task: String,
    #[serde(default)]
    pub(crate) primary_workflow: String,
    #[serde(default)]
    pub(crate) workflows: Vec<String>,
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
    #[serde(default)]
    pub(crate) mode: String,
    #[serde(default)]
    pub(crate) scope: String,
}

/// One mechanical finding kind mapped to primary/secondary rules.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub(crate) struct FindingMeta {
    pub(crate) id: String,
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
}

impl BookCatalog {
    /// Parses and caches the embedded 19-book presentation catalog.
    pub(crate) fn load_embedded() -> Result<&'static Self> {
        let cached = CATALOG.get_or_init(|| {
            let catalog = serde_saphyr::from_str::<Self>(RAW_CATALOG).map_err(|err| {
                format!("xpv failed to parse embedded catalog/present.yml: {err}")
            })?;
            for id in FindingId::ALL {
                if !catalog.findings.iter().any(|f| f.id == id.as_str()) {
                    return Err(format!(
                        "xpv catalog/present.yml missing compiled FindingId '{}'",
                        id.as_str()
                    ));
                }
                if catalog.question_tier(id).is_none() {
                    return Err(format!(
                        "xpv catalog/present.yml finding '{}' links no known question",
                        id.as_str()
                    ));
                }
            }
            Ok(catalog)
        });
        cached.as_ref().map_err(|msg| anyhow!("{msg}"))
    }

    /// Severity of a finding: the most severe tier among the questions it answers.
    pub(crate) fn tier_for(&self, id: FindingId) -> Tier {
        // load_embedded rejects a catalog where any compiled finding lacks a known question.
        self.question_tier(id).unwrap_or(Tier::Wrong)
    }

    fn question_tier(&self, id: FindingId) -> Option<Tier> {
        let finding = self.findings.iter().find(|f| f.id == id.as_str())?;
        finding
            .questions
            .iter()
            .filter_map(|q| self.rules.iter().find(|r| r.id == *q))
            .map(|r| r.tier)
            .min()
    }

    /// Resolves the canonical 19-book citation for a typed [`FindingId`].
    pub(crate) fn citation_for(&self, id: FindingId) -> String {
        self.short_citation(id.as_str())
    }

    /// Resolves a rule by question id or mechanical finding id.
    pub(crate) fn find_rule(&self, id: &str) -> Option<&Rule> {
        if let Some(rule) = self.rules.iter().find(|r| r.id == id) {
            return Some(rule);
        }
        let finding = self.findings.iter().find(|f| f.id == id)?;
        let primary = finding.questions.first()?;
        self.rules.iter().find(|r| r.id == *primary)
    }

    /// Resolves a short citation string (e.g. `Tufte 2001 p.56`) for any rule or finding id.
    pub(crate) fn short_citation(&self, id: &str) -> String {
        if let Some(finding) = self.findings.iter().find(|f| f.id == id)
            && let Some(cite) = &finding.cite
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
        let q = query.map(str::to_ascii_lowercase);
        self.rules
            .iter()
            .filter(|r| {
                workflow.is_none_or(|wf| {
                    r.primary_workflow == wf || r.workflows.iter().any(|w| w == wf)
                })
            })
            .filter(|r| tier.is_none_or(|t| r.tier == t))
            .filter(|r| {
                q.as_deref().is_none_or(|needle| {
                    r.id.to_ascii_lowercase().contains(needle)
                        || r.principle.to_ascii_lowercase().contains(needle)
                        || r.text.to_ascii_lowercase().contains(needle)
                })
            })
            .collect()
    }
}
