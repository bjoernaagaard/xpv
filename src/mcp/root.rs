//! Project root resolution and path-boundary enforcement for `xpv mcp`.
//!
//! Local file paths passed by an MCP client must resolve inside the active project root,
//! while `http://` and `https://` URLs remain permitted for `look_inspect`.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use percent_encoding::percent_decode_str;
use rmcp::RoleServer;
#[expect(
    deprecated,
    reason = "supports client roots on both MCP 2026-07-28 MRTR and legacy <= 2025-11-25 sessions"
)]
use rmcp::model::{
    InputRequest, InputRequiredResult, InputResponses, ListRootsRequest, ListRootsResult,
};
use rmcp::service::RequestContext;

const ROOTS_INPUT_KEY: &str = "project_roots";
const NO_ROOTS_MSG: &str = "xpv-mcp: project root is unknown because no client roots were supplied. Start with --root or XPV_MCP_ROOT.";

/// Canonicalized project directory bounding all local file reads and writes.
#[derive(Debug, Clone)]
pub(crate) struct ProjectRoot {
    path: PathBuf,
}

impl ProjectRoot {
    /// Canonicalizes an existing directory as the project root.
    ///
    /// # Errors
    ///
    /// Returns an error if `path` does not exist or is not a directory.
    pub(super) fn at(path: &Path) -> Result<Self> {
        let canonical = path
            .canonicalize()
            .with_context(|| format!("xpv-mcp: invalid project root '{}'", path.display()))?;
        if !canonical.is_dir() {
            bail!(
                "xpv-mcp: project root '{}' is not a directory",
                canonical.display()
            );
        }
        Ok(Self { path: canonical })
    }

    /// Resolves an existing or not-yet-created local path inside this project root,
    /// rejecting any traversal or symlink escape outside the boundary.
    ///
    /// # Errors
    ///
    /// Returns an error if `raw` escapes the project root or cannot be canonicalized.
    pub(super) fn resolve_inside(&self, raw: &str) -> Result<PathBuf> {
        let normalized = canonicalize_allowing_missing(&self.path.join(raw))
            .with_context(|| format!("xpv-mcp: cannot resolve path '{raw}'"))?;
        if !normalized.starts_with(&self.path) {
            bail!(
                "xpv-mcp: path '{raw}' resolves outside project root '{}'",
                self.path.display()
            );
        }
        Ok(normalized)
    }
}

/// Strategy determining where a request's project root comes from.
#[derive(Debug, Clone)]
pub(crate) enum ProjectPolicy {
    Fixed(ProjectRoot),
    ClientRoots,
}

/// Outcome of resolving a project root for an incoming MCP request.
#[derive(Debug)]
pub(super) enum RootResolution {
    Ready(ProjectRoot),
    InputRequired(InputRequiredResult),
}

impl ProjectPolicy {
    /// Resolves the project root, requesting `roots/list` via MRTR (`2026-07-28`)
    /// or legacy server-to-client request (`<= 2025-11-25`) when configured for client roots.
    ///
    /// # Errors
    ///
    /// Returns an error if client roots cannot be retrieved or contain no local directory.
    #[expect(
        deprecated,
        reason = "supports client roots on both MCP 2026-07-28 MRTR and legacy <= 2025-11-25 sessions"
    )]
    pub(super) async fn resolve(
        &self,
        context: &RequestContext<RoleServer>,
        input_responses: Option<&InputResponses>,
    ) -> Result<RootResolution> {
        if let Self::Fixed(root) = self {
            return Ok(RootResolution::Ready(root.clone()));
        }
        let listed = if context
            .protocol_version()
            .is_some_and(|v| !v.has_initialize())
        {
            let Some(val) = input_responses.and_then(|map| map.get(ROOTS_INPUT_KEY)) else {
                let requests = BTreeMap::from([(
                    ROOTS_INPUT_KEY.to_string(),
                    InputRequest::ListRoots(ListRootsRequest::default()),
                )]);
                return Ok(RootResolution::InputRequired(InputRequiredResult::new(
                    Some(requests),
                    None,
                )));
            };
            serde_json::from_value(val.clone())
                .context("xpv-mcp: invalid roots/list response in inputResponses")?
        } else {
            context
                .peer
                .list_roots()
                .await
                .map_err(|err| anyhow::anyhow!("{NO_ROOTS_MSG} ({err})"))?
        };
        tokio::task::spawn_blocking(move || first_local_root(&listed))
            .await
            .context("xpv-mcp: client root lookup failed")?
            .map(RootResolution::Ready)
    }
}

#[expect(
    deprecated,
    reason = "reads Root::uri from ListRootsResult for client root resolution"
)]
fn first_local_root(listed: &ListRootsResult) -> Result<ProjectRoot> {
    for entry in &listed.roots {
        if let Some(dir) = file_uri_to_dir(&entry.uri) {
            return ProjectRoot::at(&dir);
        }
    }
    bail!("{NO_ROOTS_MSG}")
}

fn file_uri_to_dir(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let (authority, _) = rest.split_once('/')?;
    if !authority.is_empty() && !authority.eq_ignore_ascii_case("localhost") {
        return None;
    }
    let decoded = percent_decode_str(&rest[authority.len()..])
        .decode_utf8()
        .ok()?;
    let path = decoded.as_ref();
    #[cfg(windows)]
    let path = path
        .strip_prefix('/')
        .filter(|p| matches!(p.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', b'/', ..]))?;
    let path = PathBuf::from(path);
    path.is_dir().then_some(path)
}

fn canonicalize_allowing_missing(path: &Path) -> std::io::Result<PathBuf> {
    match path.canonicalize() {
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        result => return result,
    }

    // After missing/.. the next component can be an existing link again.
    // A dangling link has metadata but must fail canonicalization.
    let mut resolved = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Normal(name) => {
                resolved.push(name);
                match fs::symlink_metadata(&resolved) {
                    // Windows junctions also need canonicalization.
                    Ok(meta) if cfg!(windows) || meta.is_symlink() => {
                        resolved = resolved.canonicalize()?;
                    }
                    Ok(_) => {}
                    Err(err) if err.kind() == ErrorKind::NotFound => {}
                    Err(err) => return Err(err),
                }
            }
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => resolved.push(component),
        }
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::{ProjectRoot, file_uri_to_dir, fs};
    use crate::target_io::unique_temp_path;

    #[test]
    fn local_directory_uri_boundaries() {
        let dir = unique_temp_path("xpv uri", "");
        fs::create_dir(&dir).expect("create URI fixture");
        let path = dir
            .to_string_lossy()
            .replace('\\', "/")
            .replace('%', "%25")
            .replace(' ', "%20");
        let path = format!("/{}", path.trim_start_matches('/'));
        for (prefix, accepted) in [
            ("file://", true),
            ("file://LOCALHOST", true),
            ("file://localhostfoo", false),
            ("https://localhost", false),
        ] {
            let uri = format!("{prefix}{path}");
            assert_eq!(
                file_uri_to_dir(&uri).as_ref(),
                accepted.then_some(&dir),
                "{uri}"
            );
        }
        fs::remove_dir(dir).expect("remove URI fixture");
    }

    #[test]
    fn project_path_boundaries() {
        let dir = unique_temp_path("xpv-root", "");
        fs::create_dir(&dir).expect("create root fixture");
        let root = ProjectRoot::at(&dir).expect("fixture root");
        fs::write(dir.join("chart.png"), []).expect("existing file");
        #[cfg(unix)]
        std::os::unix::fs::symlink(unique_temp_path("outside", ".png"), dir.join("dangling"))
            .expect("dangling link");
        for (raw, expected) in [
            ("chart.png", Some("chart.png")),
            ("nested/chart.png", Some("nested/chart.png")),
            ("new_dir/../chart.png", Some("chart.png")),
            ("../escape", None),
            #[cfg(unix)]
            ("dangling", None),
            #[cfg(unix)]
            ("new_dir/../dangling", None),
        ] {
            assert_eq!(
                root.resolve_inside(raw).ok(),
                expected.map(|p| root.path.join(p)),
                "{raw}"
            );
        }
        fs::remove_dir_all(dir).expect("remove root fixture");
    }
}
