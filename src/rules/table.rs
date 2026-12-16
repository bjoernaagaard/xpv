//! Tabular presentation rules (13 findings): borders, striping, alignment, formatting, headers.

use std::collections::BTreeSet;

use super::measurements::{TableContext, is_alphabetical, is_ordinal_label, is_value_sorted};
use super::outcome::{Outcome, Violation};
use crate::facts::has_source_note;
use crate::ir::Px;
use crate::probe_metrics::MeasuredTable;

pub(super) fn table_vertical_rules(tbl: &MeasuredTable) -> Outcome {
    if tbl.total_cells == 0 {
        Outcome::NotApplicable
    } else if tbl.vertical_border_cells > 0 {
        Outcome::fail(format!(
            "{}/{} cells draw vertical borders",
            tbl.vertical_border_cells, tbl.total_cells
        ))
    } else {
        Outcome::Pass
    }
}

pub(super) fn table_zebra_striping(tbl: &MeasuredTable) -> Outcome {
    if tbl.zebra_striping {
        Outcome::fail(format!("alternating row shading across {} rows", tbl.rows))
    } else if tbl.rows < 4 {
        Outcome::NotApplicable
    } else {
        Outcome::Pass
    }
}

pub(super) fn table_number_alignment(tbl: &MeasuredTable) -> Outcome {
    if tbl.total_numbers == 0 {
        Outcome::NotApplicable
    } else if tbl.left_aligned_numbers > 0 {
        Outcome::fail(format!(
            "{}/{} numeric cells are left-aligned",
            tbl.left_aligned_numbers, tbl.total_numbers
        ))
    } else {
        Outcome::Pass
    }
}

pub(super) fn table_cramped_cells(tbl: &MeasuredTable) -> Outcome {
    if tbl.total_cells == 0 {
        Outcome::NotApplicable
    } else if tbl.min_row_padding_px < Px(4.0) || tbl.min_column_gap_px < Px(8.0) {
        Outcome::fail(format!(
            "row padding {:.1}px (< 4px) or column gap {:.1}px (< 8px)",
            tbl.min_row_padding_px.value(),
            tbl.min_column_gap_px.value()
        ))
    } else {
        Outcome::Pass
    }
}

pub(super) fn table_raw_header(tbl: &MeasuredTable) -> Outcome {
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

pub(super) fn table_missing_title(ctx: &TableContext<'_>) -> Outcome {
    if ctx.table.caption.is_none() && ctx.table.heading_before.is_none() {
        Outcome::fail("table has no caption or heading")
    } else {
        Outcome::Pass
    }
}

pub(super) fn table_missing_source(ctx: &TableContext<'_>) -> Outcome {
    if !ctx.numeric_table {
        Outcome::NotApplicable
    } else if ctx.table.notes.iter().any(|note| has_source_note(note)) {
        Outcome::Pass
    } else {
        Outcome::fail("numeric table without a source note")
    }
}

pub(super) fn table_alphabetical_order(ctx: &TableContext<'_>) -> Outcome {
    if !ctx.numeric_table || ctx.table.data_rows < 5 {
        return Outcome::NotApplicable;
    }
    let Some(stub) = ctx.table.columns.first() else {
        return Outcome::NotApplicable;
    };
    let names = &stub.texts;
    if names.len() < 5 || names.iter().any(|n| is_ordinal_label(n)) {
        return Outcome::NotApplicable;
    }
    let alphabetical = is_alphabetical(names.iter().map(String::as_str));
    let sorted_by_value = ctx.numeric_cols.iter().any(|c| is_value_sorted(&c.values));
    if alphabetical && !sorted_by_value {
        Outcome::fail(format!("{} rows in alphabetical order", names.len()))
    } else {
        Outcome::Pass
    }
}

pub(super) fn table_ungrouped_rows(ctx: &TableContext<'_>) -> Outcome {
    if !ctx.numeric_table || ctx.table.data_rows < 20 {
        Outcome::NotApplicable
    } else if ctx.table.group_rows == 0 {
        Outcome::fail(format!(
            "{} rows without group headings",
            ctx.table.data_rows
        ))
    } else {
        Outcome::Pass
    }
}

pub(super) fn table_unformatted_numbers(ctx: &TableContext<'_>) -> Outcome {
    if !ctx.numeric_table {
        return Outcome::NotApplicable;
    }
    let mut violations = Vec::new();
    for col in &ctx.numeric_cols {
        let decimals: BTreeSet<usize> = col.decimals.iter().copied().collect();
        if decimals.len() > 1 || decimals.iter().any(|&d| d > 3) {
            violations.push(Violation::measured(format!(
                "column \"{}\" mixes {decimals:?} decimals",
                col.header
            )));
        }
    }
    Outcome::from_violations(violations)
}

pub(super) fn table_missing_zero_ambiguity(ctx: &TableContext<'_>) -> Outcome {
    if !ctx.numeric_table {
        return Outcome::NotApplicable;
    }
    Outcome::from_opt(
        ctx.numeric_cols
            .iter()
            .find(|col| col.blanks > 0)
            .map(|col| {
                Violation::measured(format!(
                    "column \"{}\" has {} blank cells",
                    col.header, col.blanks
                ))
            }),
    )
}

pub(super) fn table_flattened_heading_hierarchy(ctx: &TableContext<'_>) -> Outcome {
    let table = ctx.table;
    if !ctx.numeric_table {
        Outcome::NotApplicable
    } else if table.spanners == 0 && table.header_prefix_repeats >= 2 {
        Outcome::fail(format!(
            "{} headers repeat one prefix",
            table.header_prefix_repeats
        ))
    } else {
        Outcome::Pass
    }
}

pub(super) fn table_total_not_set_apart(ctx: &TableContext<'_>) -> Outcome {
    if !ctx.numeric_table {
        return Outcome::NotApplicable;
    }
    match &ctx.table.total_row {
        None => Outcome::NotApplicable,
        Some(total) if total.set_apart => Outcome::Pass,
        Some(total) => Outcome::fail(format!("row \"{}\" styled like data rows", total.label)),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        TableContext, table_alphabetical_order, table_flattened_heading_hierarchy,
        table_missing_title,
    };
    use crate::rules::tests::Verdict;
    use serde_json::json;

    #[test]
    fn table_temporal_stub_and_caption_boundaries() {
        let temporal = serde_json::from_value(json!({
            "selector": "table", "rows": 6, "total_cells": 18, "vertical_border_cells": 0,
            "zebra_striping": false, "left_aligned_numbers": 0, "total_numbers": 10,
            "min_padding_px": 5, "headers": ["Timestamp (UTC)", "Actual", "Forecast"],
            "caption": "Day-Ahead Price Germany (EUR/MWh)",
            "data_rows": 5,
            "columns": [
                {"texts": ["2026-12-15 13:00", "2026-12-15 14:00", "2026-12-15 15:00", "2026-12-15 16:00", "2026-12-15 17:00"]},
                {"numeric": 5, "texts": ["42.10","48.50","41.20","55.00","49.80"], "values": [42.1,48.5,41.2,55.0,49.8]},
                {"numeric": 5, "texts": ["43.00","47.00","40.50","54.20","50.10"], "values": [43.0,47.0,40.5,54.2,50.1]}
            ]
        }))
        .expect("temporal table");
        assert_eq!(
            Verdict::from(table_alphabetical_order(&TableContext::new(&temporal))),
            Verdict::NotApplicable,
            "UTC timestamp rows are chronological, not alphabetical"
        );
        assert_eq!(
            Verdict::from(table_missing_title(&TableContext::new(&temporal))),
            Verdict::Pass,
            "figcaption/caption title satisfies table-missing-title"
        );
    }

    #[test]
    fn heading_hierarchy_boundaries() {
        for (numeric, repeats, spanners, expected) in [
            (7, 2, 0, Verdict::NotApplicable),
            (8, 0, 0, Verdict::Pass),
            (8, 2, 0, Verdict::Fail),
            (8, 2, 1, Verdict::Pass),
        ] {
            let table=serde_json::from_value(json!({
                "selector":"table","rows":4,"total_cells":12,"vertical_border_cells":0,
                "zebra_striping":false,"left_aligned_numbers":0,"total_numbers":numeric,
                "min_padding_px":5,"headers":[],"header_prefix_repeats":repeats,"spanners":spanners,
                "columns":[{},{"numeric":4,"texts":["1","2","3","4"]},{"numeric":numeric-4,"texts":["5","6","7","8"]}]
            })).expect("table fixture");
            let outcome = table_flattened_heading_hierarchy(&TableContext::new(&table));
            assert_eq!(
                Verdict::from(outcome),
                expected,
                "{numeric} cells, {repeats} repeated headers, {spanners} spanners"
            );
        }
    }
}
