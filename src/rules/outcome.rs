//! Rule outcomes and attribution of applied checks to figures and the page.

use std::collections::BTreeSet;

use crate::catalog::BookCatalog;
use crate::ir::{FindingId, RuleSource};
use crate::report::{DefectRule, VisualDefect};

/// One concrete rule violation produced when a rule's guard held and its check failed.
#[derive(Debug, Clone)]
pub(super) struct Violation {
    pub(super) location: Option<String>,
    pub(super) measured: String,
    pub(super) fix_override: Option<String>,
    pub(super) source_override: Option<RuleSource>,
}

impl Violation {
    /// Creates a violation using the enclosing rule's default location, source, and fix.
    pub(super) fn measured(measured: impl Into<String>) -> Self {
        Self {
            location: None,
            measured: measured.into(),
            fix_override: None,
            source_override: None,
        }
    }

    /// Overrides the reported location string.
    #[must_use]
    pub(super) fn at(mut self, location: impl Into<String>) -> Self {
        self.location = Some(location.into());
        self
    }

    /// Overrides the rule's default fix guidance for context-specific advice.
    #[must_use]
    pub(super) fn with_fix(mut self, fix: impl Into<String>) -> Self {
        self.fix_override = Some(fix.into());
        self
    }

    /// Overrides the rule's default provenance source.
    #[must_use]
    pub(super) const fn with_source(mut self, source: RuleSource) -> Self {
        self.source_override = Some(source);
        self
    }
}

/// Atomic three-state rule evaluation result.
///
/// Applicability (`applied_rules`) is derived directly from [`Outcome::is_applicable`],
/// preventing guard/check drift by construction.
#[derive(Debug, Clone)]
pub(super) enum Outcome {
    /// Required facts were absent; rule does not apply and is not recorded as applied.
    NotApplicable,
    /// Rule applied and found no violations.
    Pass,
    /// Rule applied and emitted one or more violations.
    Fail(Vec<Violation>),
}

impl Outcome {
    /// A single violation using this rule's location and suggested fix.
    pub(super) fn fail(measured: impl Into<String>) -> Self {
        Self::Fail(vec![Violation::measured(measured)])
    }

    /// Whether the rule's preconditions held (`Pass` or `Fail`).
    const fn is_applicable(&self) -> bool {
        !matches!(self, Self::NotApplicable)
    }

    /// Converts an optional single violation into `Pass` or `Fail`.
    pub(super) fn from_opt(violation: Option<Violation>) -> Self {
        match violation {
            Some(v) => Self::Fail(vec![v]),
            None => Self::Pass,
        }
    }

    /// Converts a list of violations into `Pass` (empty) or `Fail` (non-empty).
    pub(super) fn from_violations(violations: Vec<Violation>) -> Self {
        if violations.is_empty() {
            Self::Pass
        } else {
            Self::Fail(violations)
        }
    }
}

/// Static metadata shared by every typed rule.
#[derive(Debug, Clone, Copy)]
pub(super) struct RuleMeta {
    pub(super) id: FindingId,
    pub(super) source: RuleSource,
    pub(super) fix: &'static str,
}

/// Tracks which catalog finding IDs were applied per figure and at the page level.
#[derive(Debug)]
pub(super) struct AppliedTracker {
    pub(super) by_figure: Vec<BTreeSet<FindingId>>,
    pub(super) page: BTreeSet<FindingId>,
}

impl AppliedTracker {
    pub(super) fn new(figure_count: usize) -> Self {
        Self {
            by_figure: vec![BTreeSet::new(); figure_count],
            page: BTreeSet::new(),
        }
    }

    pub(super) fn record(&mut self, figure: Option<usize>, rule_id: FindingId) {
        self.page.insert(rule_id);
        if let Some(idx) = figure
            && let Some(slot) = self.by_figure.get_mut(idx)
        {
            slot.insert(rule_id);
        }
    }
}

/// A rule records applicability and any resulting defects together.
#[derive(Debug)]
pub(super) struct RuleResults<'a> {
    catalog: &'a BookCatalog,
    pub(super) defects: Vec<VisualDefect>,
    pub(super) applied: AppliedTracker,
}

impl<'a> RuleResults<'a> {
    pub(super) fn new(catalog: &'a BookCatalog, figures: usize) -> Self {
        Self {
            catalog,
            defects: Vec::new(),
            applied: AppliedTracker::new(figures),
        }
    }

    pub(super) fn record(
        &mut self,
        meta: RuleMeta,
        default_location: &str,
        figure: Option<usize>,
        outcome: Outcome,
    ) {
        if !outcome.is_applicable() {
            return;
        }
        self.applied.record(figure, meta.id);
        if let Outcome::Fail(violations) = outcome {
            for v in violations {
                let fix = v.fix_override.as_deref().unwrap_or(meta.fix);
                let source = v.source_override.unwrap_or(meta.source);
                let location = v.location.unwrap_or_else(|| default_location.to_string());
                self.defects.push(
                    VisualDefect::from_catalog(
                        self.catalog,
                        DefectRule {
                            rule_id: meta.id,
                            source,
                            fix,
                        },
                        location,
                        v.measured,
                    )
                    .in_figure(figure),
                );
            }
        }
    }
}

/// Page rules can evaluate several figures in a single traversal.
pub(super) struct PageCollector<'a, 'catalog> {
    pub(super) meta: RuleMeta,
    pub(super) results: &'a mut RuleResults<'catalog>,
}

impl PageCollector<'_, '_> {
    pub(super) fn record(&mut self, figure: Option<usize>, location: &str, outcome: Outcome) {
        self.results.record(self.meta, location, figure, outcome);
    }

    /// The single figure gets credit for the check but whitespace belongs to the document.
    pub(super) fn record_document_whitespace(&mut self, outcome: Outcome) {
        if outcome.is_applicable() {
            self.results.applied.record(Some(0), self.meta.id);
        }
        self.record(None, "document", outcome);
    }
}
