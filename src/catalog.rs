//! Embedded original MIT-clean visualization and tabular ruleset (`catalog/rules.yml`).

use std::collections::HashMap;
use std::fmt;
use std::sync::OnceLock;

use anyhow::{Result, anyhow};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ir::FindingId;

const RAW_CATALOG: &str = include_str!("../catalog/rules.yml");

static CATALOG: OnceLock<Result<RuleCatalog, String>> = OnceLock::new();

/// Rule severity ordered worst-first (`Error < Warning < Style`).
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
    clap::ValueEnum,
)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Severity {
    Error,
    #[default]
    Warning,
    Style,
}

impl Severity {
    /// Whether this defect meets the minimum severity for a failing inspection.
    pub(crate) fn at_least(self, threshold: Self) -> bool {
        self <= threshold
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Style => "style",
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Target surface profile controlling rule applicability.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Deserialize,
    Serialize,
    JsonSchema,
    clap::ValueEnum,
)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Profile {
    Dashboard,
    Publication,
    Table,
}

impl Profile {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Dashboard => "dashboard",
            Self::Publication => "publication",
            Self::Table => "table",
        }
    }
}

impl fmt::Display for Profile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// User-selectable surface profile for `xpv look` (`auto` resolves from rendered DOM metrics).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum ProfileSelection {
    #[default]
    Auto,
    Dashboard,
    Publication,
    Table,
}

impl ProfileSelection {
    /// Resolves an explicit or auto-detected concrete surface [`Profile`].
    pub(crate) fn resolve(self, metrics: Option<&crate::probe_metrics::DomMetrics>) -> Profile {
        match self {
            Self::Dashboard => Profile::Dashboard,
            Self::Publication => Profile::Publication,
            Self::Table => Profile::Table,
            Self::Auto => match metrics {
                Some(m) if m.table_count > 0 && m.svg_count == 0 && m.canvas_count == 0 => {
                    Profile::Table
                }
                Some(m) if m.figures.len().max(m.view_count) >= 2 || m.dashboard_shell => {
                    Profile::Dashboard
                }
                _ => Profile::Publication,
            },
        }
    }
}

/// Visual surface kind inspected by a rule.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Surface {
    Page,
    Chart,
    Table,
}

impl Surface {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Chart => "chart",
            Self::Table => "table",
        }
    }
}

impl fmt::Display for Surface {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether a catalog rule is enforced mechanically or checked by a human reviewer.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema, clap::ValueEnum,
)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum RuleMode {
    Mechanical,
    Hybrid,
    Checklist,
}

impl RuleMode {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Mechanical => "mechanical",
            Self::Hybrid => "hybrid",
            Self::Checklist => "checklist",
        }
    }
}

impl fmt::Display for RuleMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Surface profile metadata declared in `catalog/rules.yml`.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProfileMeta {
    pub(crate) id: Profile,
    pub(crate) summary: String,
}

/// Thematic rule grouping declared in `catalog/rules.yml`.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct GroupMeta {
    pub(crate) id: String,
    pub(crate) heading: String,
}

/// One original visualization or tabular presentation rule.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rule {
    pub(crate) id: String,
    pub(crate) group: String,
    pub(crate) severity: Severity,
    pub(crate) mode: RuleMode,
    pub(crate) profiles: Vec<Profile>,
    pub(crate) surfaces: Vec<Surface>,
    pub(crate) invariant: String,
    pub(crate) why: String,
    pub(crate) measure: String,
    pub(crate) fix: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) standards: Vec<String>,
}

/// Optional criteria for filtering rules in [`RuleCatalog::filter_rules`].
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct RuleFilter<'a> {
    pub(crate) profile: Option<Profile>,
    pub(crate) severity: Option<Severity>,
    pub(crate) group: Option<&'a str>,
    pub(crate) mode: Option<RuleMode>,
    pub(crate) query: Option<&'a str>,
}

/// Full deserialized v2 original ruleset catalog.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct RuleCatalog {
    pub(crate) schema_version: u32,
    pub(crate) profiles: Vec<ProfileMeta>,
    pub(crate) groups: Vec<GroupMeta>,
    pub(crate) rules: Vec<Rule>,
    #[serde(skip)]
    rule_by_id: HashMap<String, usize>,
}

impl RuleCatalog {
    /// Parses and caches the embedded v2 ruleset catalog (`catalog/rules.yml`).
    pub(crate) fn load_embedded() -> Result<&'static Self> {
        let cached = CATALOG.get_or_init(|| {
            let mut catalog = serde_saphyr::from_str::<Self>(RAW_CATALOG)
                .map_err(|err| format!("xpv failed to parse embedded catalog/rules.yml: {err}"))?;
            catalog.rule_by_id = catalog
                .rules
                .iter()
                .enumerate()
                .map(|(i, rule)| (rule.id.clone(), i))
                .collect();
            Ok(catalog)
        });
        cached.as_ref().map_err(|msg| anyhow!("{msg}"))
    }

    /// Returns the catalog rule entry for a compiled mechanical [`FindingId`].
    pub(crate) fn rule_for_finding(&self, id: FindingId) -> &Rule {
        let index = self.rule_by_id[id.as_str()];
        &self.rules[index]
    }

    /// Severity of a mechanical finding.
    pub(crate) fn severity_for(&self, id: FindingId) -> Severity {
        self.rule_for_finding(id).severity
    }

    /// Open standards or mathematical foundations cited by a finding, if any.
    pub(crate) fn standards_for(&self, id: FindingId) -> &[String] {
        &self.rule_for_finding(id).standards
    }

    /// Whether a mechanical finding applies under the active surface [`Profile`].
    pub(crate) fn applies_to_profile(&self, id: FindingId, profile: Profile) -> bool {
        self.rule_for_finding(id).profiles.contains(&profile)
    }

    /// Resolves any rule (mechanical or checklist) by exact id.
    pub(crate) fn find_rule(&self, id: &str) -> Option<&Rule> {
        let index = self.rule_by_id.get(id).copied()?;
        self.rules.get(index)
    }

    /// Filters rules by optional profile, severity, group, mode, and case-insensitive substring.
    pub(crate) fn filter_rules(&self, filter: RuleFilter<'_>) -> Vec<&Rule> {
        let query = filter.query.filter(|q| !q.is_empty());
        self.rules
            .iter()
            .filter(|r| filter.profile.is_none_or(|p| r.profiles.contains(&p)))
            .filter(|r| filter.severity.is_none_or(|s| r.severity == s))
            .filter(|r| filter.group.is_none_or(|g| r.group == g))
            .filter(|r| filter.mode.is_none_or(|m| r.mode == m))
            .filter(|r| {
                query.is_none_or(|needle| {
                    [&r.id, &r.group, &r.invariant, &r.why, &r.measure, &r.fix]
                        .iter()
                        .any(|field| contains_ascii_ci(field, needle))
                        || r.standards
                            .iter()
                            .any(|std_ref| contains_ascii_ci(std_ref, needle))
                })
            })
            .collect()
    }
}

fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::{Profile, RuleCatalog, RuleFilter, RuleMode, Severity};
    use crate::ir::FindingId;

    #[test]
    fn severity_threshold_boundaries() {
        use Severity::{Error, Style, Warning};
        for (severity, expected) in [
            (Error, [true, true, true]),
            (Warning, [false, true, true]),
            (Style, [false, false, true]),
        ] {
            assert_eq!(
                [Error, Warning, Style].map(|threshold| severity.at_least(threshold)),
                expected,
                "{severity:?}"
            );
        }
    }

    #[test]
    fn embedded_catalog_contract() {
        let catalog = RuleCatalog::load_embedded().expect("embedded catalog");
        assert_eq!(catalog.schema_version, 2, "v2 schema version");
        assert_eq!(catalog.profiles.len(), 3, "three surface profiles");
        assert_eq!(catalog.groups.len(), 6, "six rule groups");
        assert_eq!(
            catalog.rules.len(),
            89,
            "71 mechanical + 18 checklist rules"
        );
        let mechanical = catalog
            .rules
            .iter()
            .filter(|r| matches!(r.mode, RuleMode::Mechanical | RuleMode::Hybrid))
            .count();
        let checklist = catalog
            .rules
            .iter()
            .filter(|r| r.mode == RuleMode::Checklist)
            .count();
        assert_eq!(mechanical, 71, "mechanical rule count");
        assert_eq!(checklist, 18, "checklist rule count");
        assert_eq!(
            FindingId::ALL.len(),
            mechanical,
            "FindingId enum must match mechanical rules"
        );
    }

    #[test]
    fn catalog_rejects_legacy_book_fields() {
        let legacy = "schema_version: 2\nbooks: {}\nprofiles: []\ngroups: []\nrules: []\n";
        assert!(
            serde_saphyr::from_str::<RuleCatalog>(legacy).is_err(),
            "deny_unknown_fields must reject legacy books key"
        );
    }

    #[test]
    fn filter_rules_boundaries() {
        let catalog = RuleCatalog::load_embedded().expect("embedded catalog");
        for (profile, severity, group, mode, query, id, found) in [
            (None, None, None, None, "", "non-zero-baseline", true),
            (
                Some(Profile::Dashboard),
                Some(Severity::Error),
                Some("scale-integrity"),
                Some(RuleMode::Mechanical),
                "NON-ZERO-baseline",
                "non-zero-baseline",
                true,
            ),
            (
                Some(Profile::Table),
                None,
                None,
                None,
                "non-zero-baseline",
                "non-zero-baseline",
                false,
            ),
            (
                Some(Profile::Dashboard),
                None,
                None,
                None,
                "wasted-whitespace",
                "wasted-whitespace",
                false,
            ),
            (
                Some(Profile::Publication),
                None,
                None,
                None,
                "wasted-whitespace",
                "wasted-whitespace",
                true,
            ),
            (
                None,
                None,
                None,
                Some(RuleMode::Checklist),
                "dark",
                "check-dark-theme-harmony",
                true,
            ),
            (None, None, None, None, "WCAG 2.1", "low-contrast", true),
            (
                None,
                None,
                None,
                None,
                "no such rule",
                "low-contrast",
                false,
            ),
        ] {
            let rules = catalog.filter_rules(RuleFilter {
                profile,
                severity,
                group,
                mode,
                query: Some(query),
            });
            assert_eq!(
                rules.iter().any(|r| r.id == id),
                found,
                "{profile:?} {severity:?} {group:?} {mode:?} {query:?}"
            );
        }
    }
}
