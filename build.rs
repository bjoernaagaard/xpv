//! Build script that generates the closed `FindingId` enum from `catalog/present.yml`
//! so Rust enforces compile-time parity between catalog findings and rule implementations.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use heck::ToUpperCamelCase as _;
use serde::Deserialize;

#[derive(Deserialize)]
struct Catalog {
    books: BTreeMap<String, Book>,
    questions: Vec<Question>,
    findings: Vec<Finding>,
}

#[derive(Deserialize)]
struct Book {
    short: String,
}

#[derive(Deserialize)]
struct Question {
    id: String,
    #[serde(default)]
    sources: Vec<Source>,
}

#[derive(Deserialize)]
struct Source {
    book: String,
    page: std::num::NonZeroU32,
}

#[derive(Deserialize)]
struct Finding {
    id: String,
    #[serde(default)]
    questions: Vec<String>,
    cite: Option<Source>,
}

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=catalog/present.yml");

    let path = Path::new(&env::var("CARGO_MANIFEST_DIR")?).join("catalog/present.yml");
    let catalog = fs::read_to_string(path)?;
    let ids = parse_finding_ids(&catalog)?;
    if ids.is_empty() {
        return Err("catalog/present.yml contains no findings under `findings:`".into());
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let generated = render_finding_id_enum(&ids)?;
    fs::write(out_dir.join("finding_ids.rs"), generated)?;
    Ok(())
}

fn parse_finding_ids(catalog: &str) -> Result<Vec<String>, Box<dyn Error>> {
    let Catalog {
        books,
        questions,
        findings,
    } = serde_saphyr::from_str(catalog)?;
    let check_source = |id: &str, source: &Source| {
        if books
            .get(&source.book)
            .is_some_and(|book| !book.short.trim().is_empty())
        {
            Ok(())
        } else {
            Err(format!(
                "catalog/present.yml '{id}' cites unknown or unlabeled book '{}' p.{}",
                source.book, source.page
            ))
        }
    };
    let mut sourced = BTreeMap::new();
    for question in questions {
        for source in &question.sources {
            check_source(&question.id, source)?;
        }
        if sourced
            .insert(question.id.clone(), !question.sources.is_empty())
            .is_some()
        {
            return Err(format!(
                "duplicate question id '{}' in catalog/present.yml",
                question.id
            )
            .into());
        }
    }
    let mut variants = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for finding in &findings {
        let id = &finding.id;
        if id.trim().is_empty() {
            return Err("empty finding id in catalog/present.yml".into());
        }
        if !seen.insert(id) {
            return Err(format!("duplicate finding id '{id}' in catalog/present.yml").into());
        }
        let variant = id.to_upper_camel_case();
        if !variants.insert(variant.clone()) {
            return Err(format!(
                "duplicate FindingId variant '{variant}' for '{id}' in catalog/present.yml"
            )
            .into());
        }
        let Some(primary) = finding.questions.first() else {
            return Err(
                format!("catalog/present.yml finding '{id}' has no primary question").into(),
            );
        };
        for question in &finding.questions {
            if !sourced.contains_key(question) {
                return Err(format!(
                    "catalog/present.yml finding '{id}' links unknown question '{question}'"
                )
                .into());
            }
        }
        if let Some(cite) = &finding.cite {
            check_source(id, cite)?;
        } else if !sourced[primary] {
            return Err(format!(
                "catalog/present.yml finding '{id}' has no citation or source on '{primary}'"
            )
            .into());
        }
    }
    Ok(findings.into_iter().map(|finding| finding.id).collect())
}

fn render_finding_id_enum(ids: &[String]) -> Result<String, Box<dyn Error>> {
    let mut buf = String::new();
    writeln!(
        buf,
        "/// Closed enumeration of every mechanical finding declared in `catalog/present.yml`."
    )?;
    writeln!(
        buf,
        "#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]"
    )?;
    writeln!(buf, "pub(crate) enum FindingId {{")?;
    for id in ids {
        writeln!(buf, "    #[serde(rename = {id:?})]")?;
        writeln!(buf, "    {},", id.to_upper_camel_case())?;
    }
    writeln!(buf, "}}\n")?;

    writeln!(buf, "impl FindingId {{")?;
    writeln!(buf, "    /// Every canonical finding ID in catalog order.")?;
    writeln!(buf, "    pub(crate) const ALL: [Self; {}] = [", ids.len())?;
    for id in ids {
        writeln!(buf, "        Self::{},", id.to_upper_camel_case())?;
    }
    writeln!(buf, "    ];\n")?;

    writeln!(
        buf,
        "    /// Canonical kebab-case finding identifier matching `catalog/present.yml`."
    )?;
    writeln!(
        buf,
        "    pub(crate) const fn as_str(self) -> &'static str {{"
    )?;
    writeln!(buf, "        match self {{")?;
    for id in ids {
        writeln!(
            buf,
            "            Self::{} => {id:?},",
            id.to_upper_camel_case()
        )?;
    }
    writeln!(buf, "        }}")?;
    writeln!(buf, "    }}")?;
    writeln!(buf, "}}\n")?;

    writeln!(buf, "impl std::fmt::Display for FindingId {{")?;
    writeln!(
        buf,
        "    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {{"
    )?;
    writeln!(buf, "        f.write_str(self.as_str())")?;
    writeln!(buf, "    }}")?;
    writeln!(buf, "}}\n")?;

    writeln!(
        buf,
        "/// Orders lexicographically by `as_str()`, independent of the catalog order in `FindingId::ALL`."
    )?;
    writeln!(buf, "impl Ord for FindingId {{")?;
    writeln!(
        buf,
        "    fn cmp(&self, other: &Self) -> std::cmp::Ordering {{"
    )?;
    writeln!(buf, "        self.as_str().cmp(other.as_str())")?;
    writeln!(buf, "    }}")?;
    writeln!(buf, "}}\n")?;

    writeln!(buf, "impl PartialOrd for FindingId {{")?;
    writeln!(
        buf,
        "    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {{"
    )?;
    writeln!(buf, "        Some(self.cmp(other))")?;
    writeln!(buf, "    }}")?;
    writeln!(buf, "}}")?;

    Ok(buf)
}
