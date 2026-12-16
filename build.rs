//! Build script that validates `catalog/rules.yml` against the v2 clean-room contract
//! and generates the closed `FindingId` enum from all mechanical/hybrid rules so Rust
//! enforces compile-time parity between catalog rules and evaluators.

use std::collections::BTreeSet;
use std::env;
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use heck::ToUpperCamelCase as _;
use serde::Deserialize;

const REQUIRED_PROFILES: [&str; 3] = ["dashboard", "publication", "table"];
const VALID_SURFACES: [&str; 3] = ["page", "chart", "table"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    schema_version: u32,
    profiles: Vec<ProfileMeta>,
    groups: Vec<GroupMeta>,
    rules: Vec<RuleEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileMeta {
    id: String,
    summary: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupMeta {
    id: String,
    heading: String,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Severity {
    Error,
    Warning,
    Style,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum RuleMode {
    Mechanical,
    Hybrid,
    Checklist,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleEntry {
    id: String,
    group: String,
    #[expect(
        dead_code,
        reason = "deserialized to enforce allowed severity variants"
    )]
    severity: Severity,
    mode: RuleMode,
    profiles: Vec<String>,
    surfaces: Vec<String>,
    invariant: String,
    why: String,
    measure: String,
    fix: String,
    #[serde(default)]
    standards: Vec<String>,
}

#[allow(
    clippy::print_stdout,
    reason = "Cargo reads build directives from stdout"
)]
fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=catalog/rules.yml");

    let path = Path::new(&env::var("CARGO_MANIFEST_DIR")?).join("catalog/rules.yml");
    let raw = fs::read_to_string(path)?;
    check_clean_room_guards(&raw)?;
    let ids = parse_finding_ids(&raw)?;
    if ids.is_empty() {
        return Err("catalog/rules.yml contains no mechanical/hybrid rules".into());
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let generated = render_finding_id_enum(&ids)?;
    fs::write(out_dir.join("finding_ids.rs"), generated)?;
    Ok(())
}

/// Rejects SHA-256 hex digests and `p.<digits>` book page citations anywhere in `catalog/rules.yml`.
fn check_clean_room_guards(raw: &str) -> Result<(), Box<dyn Error>> {
    for (line_idx, line) in raw.lines().enumerate() {
        let line_no = line_idx + 1;
        if contains_hex64(line) {
            return Err(format!(
                "catalog/rules.yml:{line_no} contains a 64-character hex digest (forbidden by clean-room contract)"
            )
            .into());
        }
        if contains_page_citation(line) {
            return Err(format!(
                "catalog/rules.yml:{line_no} contains a 'p.<digits>' page citation (forbidden by clean-room contract)"
            )
            .into());
        }
    }
    Ok(())
}

fn contains_hex64(line: &str) -> bool {
    let mut run = 0usize;
    for byte in line.bytes() {
        if byte.is_ascii_hexdigit() {
            run += 1;
            if run >= 64 {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

fn contains_page_citation(line: &str) -> bool {
    let bytes = line.as_bytes();
    for i in 0..bytes.len().saturating_sub(2) {
        if bytes[i].eq_ignore_ascii_case(&b'p')
            && bytes[i + 1] == b'.'
            && bytes[i + 2].is_ascii_digit()
        {
            let boundary = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            if boundary {
                return true;
            }
        }
    }
    false
}

fn parse_finding_ids(raw: &str) -> Result<Vec<String>, Box<dyn Error>> {
    let Catalog {
        schema_version,
        profiles,
        groups,
        rules,
    } = serde_saphyr::from_str(raw)?;

    if schema_version != 2 {
        return Err(format!(
            "catalog/rules.yml must declare schema_version: 2 (got {schema_version})"
        )
        .into());
    }

    let mut profile_ids = BTreeSet::new();
    for profile in &profiles {
        if profile.id.trim().is_empty() || profile.summary.trim().is_empty() {
            return Err("catalog/rules.yml profile requires non-empty id and summary".into());
        }
        if !profile_ids.insert(profile.id.as_str()) {
            return Err(format!("duplicate profile '{}' in catalog/rules.yml", profile.id).into());
        }
    }
    let expected_profiles: BTreeSet<&str> = REQUIRED_PROFILES.into_iter().collect();
    if profile_ids != expected_profiles {
        return Err(format!(
            "catalog/rules.yml profiles must be {expected_profiles:?}, got {profile_ids:?}"
        )
        .into());
    }

    let mut group_ids = BTreeSet::new();
    for group in &groups {
        if group.id.trim().is_empty() || group.heading.trim().is_empty() {
            return Err("catalog/rules.yml group requires non-empty id and heading".into());
        }
        if !group_ids.insert(group.id.as_str()) {
            return Err(format!("duplicate group '{}' in catalog/rules.yml", group.id).into());
        }
    }

    let valid_surfaces: BTreeSet<&str> = VALID_SURFACES.into_iter().collect();
    let mut seen_ids = BTreeSet::new();
    let mut variants = BTreeSet::new();
    let mut finding_ids = Vec::new();

    for rule in &rules {
        validate_rule(
            rule,
            &profile_ids,
            &group_ids,
            &valid_surfaces,
            &mut seen_ids,
        )?;
        if matches!(rule.mode, RuleMode::Mechanical | RuleMode::Hybrid) {
            let variant = rule.id.to_upper_camel_case();
            if !variants.insert(variant.clone()) {
                return Err(format!(
                    "duplicate FindingId variant '{variant}' for '{}' in catalog/rules.yml",
                    rule.id
                )
                .into());
            }
            finding_ids.push(rule.id.clone());
        }
    }

    Ok(finding_ids)
}

fn validate_rule<'a>(
    rule: &'a RuleEntry,
    profile_ids: &BTreeSet<&str>,
    group_ids: &BTreeSet<&str>,
    valid_surfaces: &BTreeSet<&str>,
    seen_ids: &mut BTreeSet<&'a str>,
) -> Result<(), Box<dyn Error>> {
    let id = &rule.id;
    if id.trim().is_empty() {
        return Err("empty rule id in catalog/rules.yml".into());
    }
    if !seen_ids.insert(id.as_str()) {
        return Err(format!("duplicate rule id '{id}' in catalog/rules.yml").into());
    }
    if !group_ids.contains(rule.group.as_str()) {
        return Err(format!(
            "catalog/rules.yml rule '{id}' references unknown group '{}'",
            rule.group
        )
        .into());
    }
    for (field, value) in [
        ("invariant", &rule.invariant),
        ("why", &rule.why),
        ("measure", &rule.measure),
        ("fix", &rule.fix),
    ] {
        if value.trim().is_empty() {
            return Err(format!("catalog/rules.yml rule '{id}' has empty '{field}'").into());
        }
    }
    validate_subset(id, "profile", &rule.profiles, profile_ids)?;
    validate_subset(id, "surface", &rule.surfaces, valid_surfaces)?;
    if rule.standards.iter().any(|s| s.trim().is_empty()) {
        return Err(
            format!("catalog/rules.yml rule '{id}' has an empty entry in 'standards'").into(),
        );
    }
    Ok(())
}

fn validate_subset(
    rule_id: &str,
    label: &str,
    values: &[String],
    allowed: &BTreeSet<&str>,
) -> Result<(), Box<dyn Error>> {
    if values.is_empty() {
        return Err(
            format!("catalog/rules.yml rule '{rule_id}' must list at least one {label}").into(),
        );
    }
    let mut seen = BTreeSet::new();
    for value in values {
        if !allowed.contains(value.as_str()) {
            return Err(format!(
                "catalog/rules.yml rule '{rule_id}' references unknown {label} '{value}'"
            )
            .into());
        }
        if !seen.insert(value.as_str()) {
            return Err(
                format!("catalog/rules.yml rule '{rule_id}' repeats {label} '{value}'").into(),
            );
        }
    }
    Ok(())
}

fn render_finding_id_enum(ids: &[String]) -> Result<String, Box<dyn Error>> {
    let mut buf = String::new();
    writeln!(
        buf,
        "/// Closed enumeration of every mechanical finding declared in `catalog/rules.yml`."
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
        "    /// Canonical kebab-case finding identifier matching `catalog/rules.yml`."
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
