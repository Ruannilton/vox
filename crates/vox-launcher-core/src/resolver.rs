use std::collections::HashSet;
use std::fmt;

use crate::error::LauncherError;
use crate::library::{InstalledMod, ModLibrary, compare_versions};
use crate::profile::{CORE_MOD_ID, Profile, ProfileMod};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileProblem {
    MissingVersion { id: String, version: String },
    MissingDependency { id: String, dependency: String },
    DisabledDependency { id: String, dependency: String },
    DependencyCycle { ids: Vec<String> },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnableOutcome {
    pub enabled_dependencies: Vec<String>,
    pub missing_dependencies: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveDirection {
    Up,
    Down,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileModRow {
    pub id: String,
    pub name: String,
    pub selected_version: String,
    pub versions: Vec<String>,
    pub newer_version: Option<String>,
    pub enabled: bool,
    pub locked: bool,
    pub problems: Vec<ProfileProblem>,
}

impl fmt::Display for ProfileProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingVersion { id, version } if version.is_empty() => {
                write!(formatter, "o mod '{id}' não está instalado. Importe o mod.")
            }
            Self::MissingVersion { id, version } => write!(
                formatter,
                "a versão {version} do mod '{id}' não está instalada. Importe-a ou escolha outra."
            ),
            Self::MissingDependency { id, dependency } => write!(
                formatter,
                "o mod '{id}' precisa de '{dependency}', que não está instalado. Importe o mod."
            ),
            Self::DisabledDependency { id, dependency } => write!(
                formatter,
                "o mod '{id}' precisa de '{dependency}', que está desativado. Ative-o."
            ),
            Self::DependencyCycle { ids } => write!(
                formatter,
                "dependência circular entre {}. Desative um desses mods.",
                ids.join(", ")
            ),
        }
    }
}

pub fn resolve_load_order(
    profile: &Profile,
    library: &ModLibrary,
) -> Result<Vec<InstalledMod>, Vec<ProfileProblem>> {
    let problems = profile_problems(profile, library);
    if !problems.is_empty() {
        return Err(problems);
    }
    sort_by_dependencies(&enabled_mods(profile, library))
        .map_err(|ids| vec![ProfileProblem::DependencyCycle { ids }])
}

pub fn profile_problems(profile: &Profile, library: &ModLibrary) -> Vec<ProfileProblem> {
    let mut problems = Vec::new();
    for entry in profile.mods.iter().filter(|entry| entry.enabled) {
        let Some(installed) = library.find(&entry.id, &entry.version) else {
            problems.push(ProfileProblem::MissingVersion {
                id: entry.id.clone(),
                version: entry.version.clone(),
            });
            continue;
        };
        for dependency in &installed.dependencies {
            let active = profile
                .mods
                .iter()
                .any(|other| other.enabled && &other.id == dependency);
            if active {
                continue;
            }
            let id = entry.id.clone();
            let dependency = dependency.clone();
            problems.push(if library.latest(&dependency).is_some() {
                ProfileProblem::DisabledDependency { id, dependency }
            } else {
                ProfileProblem::MissingDependency { id, dependency }
            });
        }
    }
    if let Err(ids) = sort_by_dependencies(&enabled_mods(profile, library)) {
        problems.push(ProfileProblem::DependencyCycle { ids });
    }
    problems
}

pub fn enable_mod(profile: &mut Profile, library: &ModLibrary, id: &str) -> EnableOutcome {
    let mut outcome = EnableOutcome::default();
    let mut pending = vec![id.to_string()];
    let mut visited = HashSet::new();
    let mut next = 0;
    while next < pending.len() {
        let current = &pending[next];
        next += 1;
        if visited.contains(current) {
            continue;
        }
        let current = current.clone();
        visited.insert(current.clone());
        let Some(latest) = library.latest(&current) else {
            outcome.missing_dependencies.push(current);
            continue;
        };
        let (version, changed) = match profile.mods.iter_mut().find(|entry| entry.id == current) {
            Some(entry) => {
                let changed = !entry.enabled;
                entry.enabled = true;
                (entry.version.clone(), changed)
            }
            None => {
                let version = latest.key.version.clone();
                profile.mods.push(ProfileMod {
                    id: current.clone(),
                    version: version.clone(),
                    enabled: true,
                });
                (version, true)
            }
        };
        if changed && current != id {
            outcome.enabled_dependencies.push(current.clone());
        }
        if let Some(installed) = library.find(&current, &version) {
            pending.extend(installed.dependencies.iter().cloned());
        }
    }
    place_dependencies_first(profile, library);
    outcome
}

pub fn disable_mod(
    profile: &mut Profile,
    library: &ModLibrary,
    id: &str,
) -> Result<Vec<String>, LauncherError> {
    if id == CORE_MOD_ID {
        return Err(LauncherError::CoreRequired);
    }
    if let Some(entry) = profile.mods.iter_mut().find(|entry| entry.id == id) {
        entry.enabled = false;
    }
    let enabled = enabled_mods(profile, library);
    let mut affected = HashSet::from([id.to_string()]);
    let mut dependents = Vec::new();
    let mut grew = true;
    while grew {
        grew = false;
        for installed in &enabled {
            let depends = installed
                .dependencies
                .iter()
                .any(|dependency| affected.contains(dependency));
            if depends && affected.insert(installed.key.id.clone()) {
                dependents.push(installed.key.id.clone());
                grew = true;
            }
        }
    }
    Ok(dependents)
}

pub fn select_version(profile: &mut Profile, library: &ModLibrary, id: &str, version: &str) {
    match profile.mods.iter_mut().find(|entry| entry.id == id) {
        Some(entry) => entry.version = version.to_string(),
        None => profile.mods.push(ProfileMod {
            id: id.to_string(),
            version: version.to_string(),
            enabled: false,
        }),
    }
    place_dependencies_first(profile, library);
}

pub fn can_move_mod(
    profile: &Profile,
    library: &ModLibrary,
    id: &str,
    direction: MoveDirection,
) -> bool {
    move_positions(profile, library, id, direction).is_some()
}

pub fn move_mod(
    profile: &mut Profile,
    library: &ModLibrary,
    id: &str,
    direction: MoveDirection,
) -> bool {
    let Some((index, target)) = move_positions(profile, library, id, direction) else {
        return false;
    };
    profile.mods.swap(index, target);
    true
}

pub fn profile_rows(profile: &Profile, library: &ModLibrary) -> Vec<ProfileModRow> {
    let problems = profile_problems(profile, library);
    let mut rows: Vec<ProfileModRow> = profile
        .mods
        .iter()
        .map(|entry| profile_row(library, &problems, &entry.id, &entry.version, entry.enabled))
        .collect();
    let mut others: Vec<ProfileModRow> = library
        .identifiers()
        .into_iter()
        .filter(|id| !profile.mods.iter().any(|entry| entry.id == *id))
        .filter_map(|id| {
            library
                .latest(id)
                .map(|latest| profile_row(library, &problems, id, &latest.key.version, false))
        })
        .collect();
    others.sort_by_key(|row| (row.name.to_lowercase(), row.id.clone()));
    rows.extend(others);
    rows
}

fn move_positions(
    profile: &Profile,
    library: &ModLibrary,
    id: &str,
    direction: MoveDirection,
) -> Option<(usize, usize)> {
    let index = profile.mods.iter().position(|entry| entry.id == id)?;
    let target = match direction {
        MoveDirection::Up => index.checked_sub(1)?,
        MoveDirection::Down => index + 1,
    };
    let neighbor = profile.mods.get(target)?;
    let moved = &profile.mods[index];
    if moved.id == CORE_MOD_ID || neighbor.id == CORE_MOD_ID {
        return None;
    }
    let (dependent, dependency) = match direction {
        MoveDirection::Up => (moved, neighbor),
        MoveDirection::Down => (neighbor, moved),
    };
    (!depends_on(library, dependent, &dependency.id)).then_some((index, target))
}

fn place_dependencies_first(profile: &mut Profile, library: &ModLibrary) {
    let mut remaining = std::mem::take(&mut profile.mods);
    remaining.sort_by_key(|entry| entry.id != CORE_MOD_ID);
    while !remaining.is_empty() {
        let ready = remaining
            .iter()
            .position(|candidate| {
                !remaining
                    .iter()
                    .any(|other| depends_on(library, candidate, &other.id))
            })
            .unwrap_or(0);
        profile.mods.push(remaining.remove(ready));
    }
}

fn depends_on(library: &ModLibrary, entry: &ProfileMod, dependency: &str) -> bool {
    library
        .find(&entry.id, &entry.version)
        .is_some_and(|installed| installed.dependencies.iter().any(|id| id == dependency))
}

fn profile_row(
    library: &ModLibrary,
    problems: &[ProfileProblem],
    id: &str,
    version: &str,
    enabled: bool,
) -> ProfileModRow {
    let latest = library.latest(id);
    let name = library
        .find(id, version)
        .or(latest)
        .map(|installed| installed.name.clone())
        .unwrap_or_else(|| id.to_string());
    let newer_version = latest
        .map(|installed| installed.key.version.clone())
        .filter(|newest| compare_versions(newest, version).is_gt());
    let problems = problems
        .iter()
        .filter(|problem| match problem {
            ProfileProblem::MissingVersion { id: owner, .. }
            | ProfileProblem::MissingDependency { id: owner, .. }
            | ProfileProblem::DisabledDependency { id: owner, .. } => owner == id,
            ProfileProblem::DependencyCycle { ids } => ids.iter().any(|member| member == id),
        })
        .cloned()
        .collect();
    ProfileModRow {
        id: id.to_string(),
        name,
        selected_version: version.to_string(),
        versions: library
            .versions(id)
            .iter()
            .map(|installed| installed.key.version.clone())
            .collect(),
        newer_version,
        enabled,
        locked: id == CORE_MOD_ID,
        problems,
    }
}

fn enabled_mods<'library>(
    profile: &Profile,
    library: &'library ModLibrary,
) -> Vec<&'library InstalledMod> {
    let mut enabled: Vec<&InstalledMod> = profile
        .mods
        .iter()
        .filter(|entry| entry.enabled)
        .filter_map(|entry| library.find(&entry.id, &entry.version))
        .collect();
    enabled.sort_by_key(|installed| installed.key.id != CORE_MOD_ID);
    enabled
}

fn sort_by_dependencies(mods: &[&InstalledMod]) -> Result<Vec<InstalledMod>, Vec<String>> {
    let mut remaining: Vec<&InstalledMod> = mods.to_vec();
    let mut ordered = Vec::with_capacity(mods.len());
    while !remaining.is_empty() {
        let ready = remaining.iter().position(|candidate| {
            candidate
                .dependencies
                .iter()
                .all(|dependency| !remaining.iter().any(|other| &other.key.id == dependency))
        });
        match ready {
            Some(index) => ordered.push(remaining.remove(index).clone()),
            None => {
                return Err(remaining
                    .iter()
                    .filter(|candidate| reaches_itself(candidate, &remaining))
                    .map(|candidate| candidate.key.id.clone())
                    .collect());
            }
        }
    }
    Ok(ordered)
}

fn reaches_itself(start: &InstalledMod, mods: &[&InstalledMod]) -> bool {
    let mut pending: Vec<&str> = start.dependencies.iter().map(String::as_str).collect();
    let mut visited = HashSet::new();
    while let Some(id) = pending.pop() {
        if id == start.key.id {
            return true;
        }
        if !visited.insert(id) {
            continue;
        }
        if let Some(installed) = mods.iter().find(|installed| installed.key.id == id) {
            pending.extend(installed.dependencies.iter().map(String::as_str));
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::test_support::{TemporaryDirectory, install};

    fn profile(entries: &[(&str, &str, bool)]) -> Profile {
        Profile {
            format_version: 1,
            name: "Teste".to_string(),
            record_events: false,
            launch: Default::default(),
            saves_directory: None,
            mods: entries
                .iter()
                .map(|(id, version, enabled)| ProfileMod {
                    id: id.to_string(),
                    version: version.to_string(),
                    enabled: *enabled,
                })
                .collect(),
        }
    }

    fn library(label: &str, mods: &[(&str, &str, &[&str])]) -> ModLibrary {
        let directory = TemporaryDirectory::new(label);
        let paths = directory.paths();
        for (id, version, dependencies) in mods {
            install(&paths, id, version, dependencies);
        }
        ModLibrary::scan(&paths).expect("varrer")
    }

    fn order(mods: &[InstalledMod]) -> Vec<&str> {
        mods.iter()
            .map(|installed| installed.key.id.as_str())
            .collect()
    }

    #[test]
    fn launcher_resolver_sorts_dependencies_and_keeps_player_order() {
        let library = library(
            "resolver-order",
            &[
                ("core", "1", &[]),
                ("alpha", "1", &["gamma"]),
                ("beta", "1", &[]),
                ("gamma", "1", &[]),
            ],
        );
        let profile = profile(&[
            ("core", "1", true),
            ("alpha", "1", true),
            ("beta", "1", true),
            ("gamma", "1", true),
        ]);
        let resolved = resolve_load_order(&profile, &library).expect("resolver");
        assert_eq!(order(&resolved), ["core", "beta", "gamma", "alpha"]);
    }

    #[test]
    fn launcher_resolver_reports_problems() {
        let library = library(
            "resolver-problems",
            &[
                ("core", "1", &[]),
                ("alpha", "1", &["beta"]),
                ("beta", "1", &["alpha"]),
                ("gamma", "1", &["missing", "delta"]),
                ("delta", "1", &[]),
            ],
        );
        let profile = profile(&[
            ("core", "2", true),
            ("alpha", "1", true),
            ("beta", "1", true),
            ("gamma", "1", true),
        ]);
        let problems = resolve_load_order(&profile, &library).expect_err("problemas");
        assert_eq!(problems.len(), 4);
        assert!(problems.contains(&ProfileProblem::DependencyCycle {
            ids: vec!["alpha".to_string(), "beta".to_string()],
        }));
    }

    #[test]
    fn launcher_resolver_enable_and_disable() {
        let library = library(
            "resolver-enable",
            &[
                ("core", "1", &[]),
                ("alpha", "1", &["beta", "missing"]),
                ("beta", "1", &["alpha"]),
                ("beta", "2", &["alpha"]),
            ],
        );
        let mut profile = profile(&[("core", "1", true), ("beta", "1", false)]);
        let outcome = enable_mod(&mut profile, &library, "alpha");
        assert_eq!(outcome.enabled_dependencies, ["beta"]);
        assert_eq!(outcome.missing_dependencies, ["missing"]);
        assert_eq!(profile.mods[1].version, "1");
        let dependents = disable_mod(&mut profile, &library, "beta").expect("desativar");
        assert_eq!(dependents, ["alpha"]);
        assert!(disable_mod(&mut profile, &library, "core").is_err());
    }

    #[test]
    fn launcher_resolver_versions_moves_and_rows() {
        let library = library(
            "resolver-rows",
            &[
                ("core", "1", &[]),
                ("alpha", "1", &[]),
                ("alpha", "2", &[]),
                ("beta", "1", &[]),
                ("zeta", "1", &[]),
            ],
        );
        let mut profile = profile(&[
            ("core", "1", true),
            ("alpha", "1", true),
            ("beta", "1", true),
        ]);
        assert!(!move_mod(
            &mut profile,
            &library,
            "alpha",
            MoveDirection::Up
        ));
        assert!(!move_mod(
            &mut profile,
            &library,
            "core",
            MoveDirection::Down
        ));
        let rows = profile_rows(&profile, &library);
        assert_eq!(rows.len(), 4);
        assert!(rows[0].locked);
        assert_eq!(rows[1].newer_version.as_deref(), Some("2"));
        assert_eq!(rows[3].id, "zeta");
        assert!(!rows[3].enabled);
        select_version(&mut profile, &library, "alpha", "2");
        assert_eq!(profile.mods[1].version, "2");
        assert!(move_mod(
            &mut profile,
            &library,
            "alpha",
            MoveDirection::Down
        ));
        assert_eq!(profile.mods[2].id, "alpha");
    }

    #[test]
    fn launcher_resolver_shows_dependencies_above_dependents() {
        let library = library(
            "resolver-visible-order",
            &[
                ("core", "1", &[]),
                ("alpha", "1", &["beta"]),
                ("beta", "1", &["gamma"]),
                ("gamma", "1", &[]),
                ("zeta", "1", &[]),
            ],
        );
        let mut profile = profile(&[("core", "1", true), ("zeta", "1", true)]);
        enable_mod(&mut profile, &library, "alpha");
        let shown: Vec<String> = profile.mods.iter().map(|entry| entry.id.clone()).collect();
        assert_eq!(shown, ["core", "zeta", "gamma", "beta", "alpha"]);
        let resolved = resolve_load_order(&profile, &library).expect("resolver");
        assert_eq!(order(&resolved), shown);
        assert!(!can_move_mod(
            &profile,
            &library,
            "alpha",
            MoveDirection::Up
        ));
        assert!(!move_mod(
            &mut profile,
            &library,
            "gamma",
            MoveDirection::Down
        ));
        assert!(move_mod(&mut profile, &library, "gamma", MoveDirection::Up));
        assert_eq!(profile.mods[1].id, "gamma");
    }
}
