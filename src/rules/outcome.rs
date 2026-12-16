//! Rule outcomes and attribution of applied checks to figures and the page.

use std::collections::BTreeSet;

use crate::catalog::RuleCatalog;
use crate::ir::{FindingId, RuleSource};
use crate::report::{DefectRule, VisualDefect};

#[derive(Debug, Clone)]
pub(super) struct Violation {
    pub(super) location: Option<String>,
    pub(super) measured: String,
    pub(super) fix_override: Option<String>,
}

impl Violation {
    pub(super) fn measured(measured: impl Into<String>) -> Self {
        Self {
            location: None,
            measured: measured.into(),
            fix_override: None,
        }
    }

    #[must_use]
    pub(super) fn at(mut self, location: impl Into<String>) -> Self {
        self.location = Some(location.into());
        self
    }

    #[must_use]
    pub(super) fn with_fix(mut self, fix: impl Into<String>) -> Self {
        self.fix_override = Some(fix.into());
        self
    }
}

/// Both passing and failing checks count toward applied-rule coverage.
#[derive(Debug, Clone)]
pub(super) enum Outcome {
    NotApplicable,
    Pass,
    Fail(Vec<Violation>),
}

impl Outcome {
    pub(super) fn fail(measured: impl Into<String>) -> Self {
        Self::Fail(vec![Violation::measured(measured)])
    }

    const fn is_applicable(&self) -> bool {
        !matches!(self, Self::NotApplicable)
    }

    pub(super) fn from_opt(violation: Option<Violation>) -> Self {
        match violation {
            Some(v) => Self::Fail(vec![v]),
            None => Self::Pass,
        }
    }

    pub(super) fn from_violations(violations: Vec<Violation>) -> Self {
        if violations.is_empty() {
            Self::Pass
        } else {
            Self::Fail(violations)
        }
    }
}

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
    catalog: &'a RuleCatalog,
    pub(super) defects: Vec<VisualDefect>,
    pub(super) applied: AppliedTracker,
}

impl<'a> RuleResults<'a> {
    pub(super) fn new(catalog: &'a RuleCatalog, figures: usize) -> Self {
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
                let location = v.location.unwrap_or_else(|| default_location.to_string());
                self.defects.push(
                    VisualDefect::from_catalog(
                        self.catalog,
                        DefectRule {
                            rule_id: meta.id,
                            source: meta.source,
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

    /// Credit a figure when evidence is reported separately, such as a page-wide finding.
    pub(super) fn mark_applied(&mut self, figure: usize) {
        self.results.applied.record(Some(figure), self.meta.id);
    }
}
