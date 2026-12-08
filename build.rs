//! Build script that generates the closed `FindingId` enum from `catalog/present.yml`
//! so Rust enforces compile-time parity between catalog findings and rule implementations.

use std::collections::BTreeSet;
use std::env;
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=catalog/present.yml");

    let catalog = fs::read_to_string("catalog/present.yml")?;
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
    let mut in_findings = false;
    let mut ids = Vec::new();
    let mut seen = BTreeSet::new();

    for raw in catalog.lines() {
        if !raw.starts_with(' ') && !raw.starts_with('\t') && raw.ends_with(':') {
            in_findings = raw == "findings:";
            continue;
        }
        if !in_findings {
            continue;
        }
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix("- id:") {
            let id = rest.trim().trim_matches('"').trim_matches('\'');
            if id.is_empty() {
                return Err("empty finding id in catalog/present.yml".into());
            }
            if !seen.insert(id.to_string()) {
                return Err(format!("duplicate finding id '{id}' in catalog/present.yml").into());
            }
            ids.push(id.to_string());
        }
    }

    Ok(ids)
}

fn to_pascal_case(kebab: &str) -> String {
    let mut out = String::with_capacity(kebab.len());
    for part in kebab.split('-') {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.extend(chars);
        }
    }
    out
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
    writeln!(buf, "#[serde(rename_all = \"kebab-case\")]")?;
    writeln!(buf, "pub(crate) enum FindingId {{")?;
    for id in ids {
        writeln!(buf, "    {},", to_pascal_case(id))?;
    }
    writeln!(buf, "}}\n")?;

    writeln!(buf, "impl FindingId {{")?;
    writeln!(buf, "    /// Every canonical finding ID in catalog order.")?;
    writeln!(buf, "    pub(crate) const ALL: [Self; {}] = [", ids.len())?;
    for id in ids {
        writeln!(buf, "        Self::{},", to_pascal_case(id))?;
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
        writeln!(buf, "            Self::{} => \"{id}\",", to_pascal_case(id))?;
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
