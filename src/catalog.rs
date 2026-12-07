//! Embedded 19-book visualization and tabular presentation catalog (`catalog/present.yml`).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use anyhow::{Context as _, Result};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};

const RAW_CATALOG: &str = include_str!("../catalog/present.yml");

static CATALOG: OnceLock<Catalog> = OnceLock::new();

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
    Hash,
    Deserialize,
    Serialize,
    ValueEnum,
)]
#[serde(rename_all = "kebab-case")]
pub enum Tier {
    Wrong,
    #[default]
    Bad,
    Ugly,
}

impl Tier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wrong => "wrong",
            Self::Bad => "bad",
            Self::Ugly => "ugly",
        }
    }
}

/// Reference book metadata from `catalog/present.yml`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BookMeta {
    pub short: String,
    pub title: String,
    #[serde(default, skip_serializing)]
    pub path: String,
    #[serde(default)]
    pub sha256: String,
}

/// Citation pointing to a specific book, page, chapter, and verbatim quote.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SourceRef {
    pub book: String,
    pub page: u32,
    pub chapter: String,
    pub quote: String,
}

/// Thematic defect grouping.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GroupMeta {
    pub id: String,
    pub heading: String,
}

/// Runtime measurement fact category.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct FactMeta {
    pub id: String,
    pub text: String,
}

/// One 19-book presentation principle/rule.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Rule {
    pub id: String,
    #[serde(default)]
    pub tier: Tier,
    #[serde(default)]
    pub task: String,
    #[serde(default)]
    pub primary_workflow: String,
    #[serde(default)]
    pub workflows: Vec<String>,
    #[serde(default)]
    pub sources: Vec<SourceRef>,
    pub principle: String,
    pub text: String,
    #[serde(default)]
    pub look: String,
    #[serde(default)]
    pub kinds: Vec<String>,
    #[serde(default)]
    pub facts: Vec<String>,
    #[serde(default)]
    pub plotly: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub scope: String,
}

/// One mechanical finding kind mapped to primary/secondary rules.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct FindingMeta {
    pub id: String,
    #[serde(default)]
    pub questions: Vec<String>,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub rules: Vec<String>,
    #[serde(default)]
    pub cite: Option<SourceRef>,
}

/// Documented book disagreement and chosen default.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Conflict {
    pub question: String,
    #[serde(default)]
    pub positions: BTreeMap<String, String>,
    pub chosen: String,
}

/// Full deserialized 19-book catalog.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Catalog {
    pub books: BTreeMap<String, BookMeta>,
    #[serde(default)]
    pub groups: Vec<GroupMeta>,
    #[serde(default)]
    pub facts: Vec<FactMeta>,
    #[serde(rename = "questions")]
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub findings: Vec<FindingMeta>,
    #[serde(default)]
    pub conflicts: Vec<Conflict>,
}

impl Catalog {
    /// Parses and caches the embedded 19-book catalog.
    pub fn load() -> Result<&'static Self> {
        if let Some(cached) = CATALOG.get() {
            return Ok(cached);
        }
        let parsed: Self = serde_saphyr::from_str(RAW_CATALOG)
            .context("failed to parse embedded catalog/present.yml")?;
        let _ = CATALOG.set(parsed);
        Ok(CATALOG.get().expect("catalog initialized"))
    }

    /// Resolves a rule by question id or mechanical finding id.
    pub fn find_rule(&self, id: &str) -> Option<&Rule> {
        if let Some(rule) = self.rules.iter().find(|r| r.id == id) {
            return Some(rule);
        }
        let finding = self.findings.iter().find(|f| f.id == id)?;
        let primary = finding.questions.first()?;
        self.rules.iter().find(|r| r.id == *primary)
    }

    /// Resolves a short citation string (e.g., `Tufte 2001 p.56`) for any rule or finding id.
    pub fn short_citation(&self, id: &str) -> String {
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
    pub fn format_source(&self, src: &SourceRef) -> String {
        let short = self
            .books
            .get(&src.book)
            .map_or(src.book.as_str(), |b| b.short.as_str());
        format!("{short} p.{}", src.page)
    }

    /// Filters rules by optional workflow, tier, and case-insensitive search substring.
    pub fn filter_rules(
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
