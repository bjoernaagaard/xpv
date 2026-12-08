//! Tabular presentation rules (13 findings): borders, striping, alignment, formatting, headers.

use std::collections::BTreeSet;

use crate::ir::Px;
use crate::primitives::{EvalChain, Outcome, SOURCE_RE, TableContext, Violation, is_ordinal_label};
use crate::report::MeasuredTable;

// --- DOM CSS table rules (5 findings) ---

pub(crate) fn table_vertical_rules(tbl: &MeasuredTable) -> Outcome {
    EvalChain::on(tbl)
        .require(&|t: &&MeasuredTable| t.total_cells > 0)
        .deny(&|t: &&MeasuredTable| t.vertical_border_cells > 0, |t| {
            format!(
                "{}/{} cells draw vertical borders",
                t.vertical_border_cells, t.total_cells
            )
        })
}

pub(crate) fn table_zebra_striping(tbl: &MeasuredTable) -> Outcome {
    EvalChain::on(tbl)
        .require(&|t: &&MeasuredTable| t.rows >= 4 || t.zebra_striping)
        .deny(&|t: &&MeasuredTable| t.zebra_striping, |t| {
            format!("alternating row shading across {} rows", t.rows)
        })
}

pub(crate) fn table_number_alignment(tbl: &MeasuredTable) -> Outcome {
    EvalChain::on(tbl)
        .require(&|t: &&MeasuredTable| t.total_numbers > 0)
        .deny(&|t: &&MeasuredTable| t.left_aligned_numbers > 0, |t| {
            format!(
                "{}/{} numeric cells are left-aligned",
                t.left_aligned_numbers, t.total_numbers
            )
        })
}

pub(crate) fn table_cramped_cells(tbl: &MeasuredTable) -> Outcome {
    EvalChain::on(tbl)
        .require(&|t: &&MeasuredTable| t.total_cells > 0)
        .deny(
            &|t: &&MeasuredTable| t.min_row_padding_px < Px(4.0) || t.min_column_gap_px < Px(8.0),
            |t| {
                format!(
                    "row padding {:.1}px (< 4px) or column gap {:.1}px (< 8px)",
                    t.min_row_padding_px.value(),
                    t.min_column_gap_px.value()
                )
            },
        )
}

pub(crate) fn table_raw_header(tbl: &MeasuredTable) -> Outcome {
    if tbl.headers.is_empty() {
        return Outcome::NotApplicable;
    }
    let violations: Vec<Violation> = tbl
        .headers
        .iter()
        .filter(|h| h.contains('_') && !h.contains(' '))
        .map(|h| Violation::measured(format!("raw identifier header \"{h}\"")))
        .collect();
    Outcome::from_violations(violations)
}

// --- Figure-table semantic rules (8 findings) ---

pub(crate) fn table_missing_title(ctx: &TableContext<'_>) -> Outcome {
    if ctx.table.caption.is_none() && ctx.table.heading_before.is_none() {
        Outcome::Fail(vec![Violation::measured("table has no caption or heading")])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn table_missing_source(ctx: &TableContext<'_>) -> Outcome {
    EvalChain::on(ctx)
        .require(&|c: &&TableContext<'_>| c.numeric_table)
        .deny(
            &|c: &&TableContext<'_>| !c.table.notes.iter().any(|n| SOURCE_RE.is_match(n)),
            |_| "numeric table without a source note".to_string(),
        )
}

pub(crate) fn table_alphabetical_order(ctx: &TableContext<'_>) -> Outcome {
    if !ctx.numeric_table || ctx.table.data_rows < 5 {
        return Outcome::NotApplicable;
    }
    let Some(stub) = ctx.table.columns.first() else {
        return Outcome::NotApplicable;
    };
    let names: Vec<String> = stub.texts.iter().map(|t| t.to_lowercase()).collect();
    if names.len() < 5 || names.iter().any(|n| is_ordinal_label(n)) {
        return Outcome::NotApplicable;
    }
    let alphabetical = names.windows(2).all(|w| w[0] < w[1]);
    let sorted_by_value = ctx.numeric_cols.iter().any(|c| {
        c.values.windows(2).all(|w| w[0] >= w[1]) || c.values.windows(2).all(|w| w[0] <= w[1])
    });
    if alphabetical && !sorted_by_value {
        Outcome::Fail(vec![Violation::measured(format!(
            "{} rows in alphabetical order",
            names.len()
        ))])
    } else {
        Outcome::Pass
    }
}

pub(crate) fn table_ungrouped_rows(ctx: &TableContext<'_>) -> Outcome {
    EvalChain::on(ctx)
        .require(&|c: &&TableContext<'_>| c.numeric_table && c.table.data_rows >= 20)
        .deny(&|c: &&TableContext<'_>| c.table.group_rows == 0, |c| {
            format!("{} rows without group headings", c.table.data_rows)
        })
}

pub(crate) fn table_unformatted_numbers(ctx: &TableContext<'_>) -> Outcome {
    EvalChain::on(ctx)
        .require(&|c: &&TableContext<'_>| c.numeric_table)
        .check(|c| {
            for col in &c.numeric_cols {
                let decimals: BTreeSet<usize> = col.decimals.iter().copied().collect();
                if decimals.len() > 1 || decimals.iter().any(|&d| d > 3) {
                    return Some(Violation::measured(format!(
                        "column \"{}\" mixes {decimals:?} decimals",
                        col.header
                    )));
                }
            }
            None
        })
}

pub(crate) fn table_missing_zero_ambiguity(ctx: &TableContext<'_>) -> Outcome {
    EvalChain::on(ctx)
        .require(&|c: &&TableContext<'_>| c.numeric_table)
        .check(|c| {
            c.numeric_cols.iter().find(|col| col.blanks > 0).map(|col| {
                Violation::measured(format!(
                    "column \"{}\" has {} blank cells",
                    col.header, col.blanks
                ))
            })
        })
}

pub(crate) fn table_flattened_heading_hierarchy(ctx: &TableContext<'_>) -> Outcome {
    EvalChain::on(ctx)
        .require(&|c: &&TableContext<'_>| {
            c.numeric_table && (c.table.spanners > 0 || c.table.header_prefix_repeats >= 2)
        })
        .deny(
            &|c: &&TableContext<'_>| c.table.header_prefix_repeats >= 2 && c.table.spanners == 0,
            |c| {
                format!(
                    "{} headers repeat one prefix",
                    c.table.header_prefix_repeats
                )
            },
        )
}

pub(crate) fn table_total_not_set_apart(ctx: &TableContext<'_>) -> Outcome {
    EvalChain::on(ctx)
        .require(&|c: &&TableContext<'_>| c.numeric_table)
        .project(|c| c.table.total_row.as_ref())
        .deny(
            &|total: &&crate::report::TotalRow| !total.set_apart,
            |total| format!("row \"{}\" styled like data rows", total.label),
        )
}
