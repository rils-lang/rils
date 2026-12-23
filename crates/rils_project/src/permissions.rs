//! Standard-library capability permission policies (allowlist / denylist).

use std::collections::BTreeSet;

use crate::error::{ProjectError, project_error};

/// All standard-library host capability names recognized by `[permissions]` and CLI flags.
pub const KNOWN_STD_CAPABILITIES: &[&str] = &[
    "std::io",
    "std::fs",
    "std::env",
    "std::process",
    "std::time",
];

/// Runtime permission policy controlling which `std::*` host capabilities a program may invoke.
///
/// By default (`AllowAll`), all standard-library capabilities are permitted.
/// Users can restrict access via a whitelist (`Allow`) or blacklist (`Deny`) in `rils.toml`
/// or via CLI flags (which override `rils.toml`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum StdPermissions {
    /// Permit all standard-library host capabilities (default).
    #[default]
    AllowAll,
    /// Whitelist: permit only the listed `std::*` capabilities (empty set denies all).
    Allow(BTreeSet<String>),
    /// Blacklist: permit all `std::*` capabilities except those listed.
    Deny(BTreeSet<String>),
}

impl StdPermissions {
    pub fn allow_all() -> Self {
        Self::AllowAll
    }

    pub fn allow<I, S>(items: I) -> Result<Self, ProjectError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Ok(Self::Allow(normalize_capability_list(
            items,
            "[permissions].allow",
        )?))
    }

    pub fn deny<I, S>(items: I) -> Result<Self, ProjectError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Ok(Self::Deny(normalize_capability_list(
            items,
            "[permissions].deny",
        )?))
    }

    /// Parses a comma-separated CLI capability list into a whitelist or blacklist.
    /// The sentinel `"none"` (or an empty string) produces an empty capability set.
    pub fn parse_cli_allow(raw: &str) -> Result<Self, ProjectError> {
        let items = split_cli_list(raw);
        Ok(Self::Allow(normalize_capability_list(
            items,
            "--allow-std",
        )?))
    }

    pub fn parse_cli_deny(raw: &str) -> Result<Self, ProjectError> {
        let items = split_cli_list(raw);
        Ok(Self::Deny(normalize_capability_list(items, "--deny-std")?))
    }

    pub fn allows(&self, capability: &str) -> bool {
        match self {
            Self::AllowAll => true,
            Self::Allow(allowed) => allowed.contains(capability),
            Self::Deny(denied) => !denied.contains(capability),
        }
    }

    pub fn is_allow_all(&self) -> bool {
        matches!(self, Self::AllowAll)
    }
}

fn split_cli_list(raw: &str) -> Vec<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
        return Vec::new();
    }
    trimmed
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .collect()
}

pub(crate) fn normalize_std_capability(
    raw: &str,
    field: &str,
) -> Result<&'static str, ProjectError> {
    let trimmed = raw.trim();
    match trimmed {
        "std::io" | "io" => Ok("std::io"),
        "std::fs" | "fs" => Ok("std::fs"),
        "std::env" | "env" => Ok("std::env"),
        "std::process" | "process" => Ok("std::process"),
        "std::time" | "time" => Ok("std::time"),
        other => Err(project_error(format!(
            "unknown std capability `{other}` in {field}; expected one of: {}",
            KNOWN_STD_CAPABILITIES.join(", ")
        ))),
    }
}

fn normalize_capability_list<I, S>(items: I, field: &str) -> Result<BTreeSet<String>, ProjectError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut set = BTreeSet::new();
    for item in items {
        let canonical = normalize_std_capability(item.as_ref(), field)?;
        set.insert(canonical.to_owned());
    }
    Ok(set)
}
