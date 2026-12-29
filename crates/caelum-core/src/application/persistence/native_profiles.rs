use super::{Snapshot, Store};
use crate::remote::native::{project_key, NativeTarget};

impl Snapshot {
    pub(in crate::application) fn repair_ssh_checkouts(&mut self) {
        // Migrate checkout-keyed sidebar positions and pins before merging
        // legacy parents. The first slot for each machine wins.
        for groups in [
            &mut self.preferences.project_order,
            &mut self.preferences.pinned_projects,
        ] {
            let mut seen = std::collections::HashSet::new();
            groups.retain_mut(|group| {
                if let Some(machine) = self.remote.ssh_group(group) {
                    *group = machine.to_owned();
                }
                seen.insert(group.clone())
            });
        }
        self.repair_ssh_checkout_parents();
    }

    /// Older SSH pickers could save the container as the checkout itself.
    /// Resolve the child before restoring Home or binding either provider.
    fn repair_ssh_checkout_parents(&mut self) {
        let repairs: Vec<_> = self
            .remote
            .checkouts
            .iter()
            .filter_map(|(id, checkout)| {
                let machine = checkout.ssh_machine_id()?;
                let parent = checkout
                    .root
                    .as_deref()
                    .unwrap_or(&checkout.source.repository)
                    .trim_end_matches('/');
                if !parent.ends_with("/.caelum/checkouts") {
                    return None;
                }
                let source = self.remote.ssh_checkout_source(id)?;
                let root = format!("{parent}/{}", source.leaf());
                let existing = self
                    .remote
                    .ssh_checkout_at(machine, &root)
                    .map(str::to_owned);
                Some((id.clone(), root, existing))
            })
            .collect();
        for (id, root, existing) in repairs {
            if let Some(child) = existing {
                self.merge_ssh_parent(&id, &child, root);
            } else {
                let checkout = self.remote.checkouts.get_mut(&id).unwrap();
                checkout.source.repository.clone_from(&root);
                checkout.root = Some(root);
            }
        }
    }

    /// Keep the existing child's identity and all draft slots when both
    /// paths were saved on the same machine.
    fn merge_ssh_parent(&mut self, parent: &str, child: &str, root: String) {
        let saved = &mut self.remote;
        let old = saved.checkouts.remove(parent).unwrap();
        let checkout = saved.checkouts.get_mut(child).unwrap();
        checkout.root = Some(root);
        checkout.opencode_runner |= old.opencode_runner;
        checkout.pinned_stats |= old.pinned_stats;
        if let Some(source) = saved.ssh_sources.remove(parent) {
            saved.ssh_sources.entry(child.into()).or_insert(source);
        }
        if let Some(provider) = saved.ssh_providers.remove(parent) {
            saved.ssh_providers.entry(child.into()).or_insert(provider);
        }
        if saved.selected.as_deref() == Some(parent) {
            saved.selected = Some(child.into());
        }
        for suffix in ["", "/opencode"] {
            let from = project_key(&format!("{parent}{suffix}"));
            let to = project_key(&format!("{child}{suffix}"));
            for session in &mut self.sessions {
                if session.scope.project == from {
                    session.scope.project.clone_from(&to);
                }
                if session
                    .previous_threads
                    .iter()
                    .any(|t| t.key.scope.project == from)
                {
                    for thread in std::sync::Arc::make_mut(&mut session.previous_threads) {
                        if thread.key.scope.project == from {
                            thread.key.scope.project.clone_from(&to);
                        }
                    }
                }
            }
            if self.home.project.as_ref() == Some(&from) {
                self.home.project = Some(to.clone());
            }
            for map in [&mut self.remembered, &mut self.remembered_checkouts] {
                if let Some(index) = map.remove(&from) {
                    map.entry(to.clone()).or_insert(index);
                }
            }
            if let Some(files) = self.preferences.files.remove(&from) {
                self.preferences.files.entry(to.clone()).or_insert(files);
            }
        }
    }
}

impl Store {
    /// Import the former per-VM window's drafts into regular stable session slots.
    /// The main snapshot and migration receipt are replaced atomically. A profile
    /// still open in an older desktop is left alone and retried on the next launch.
    pub(crate) fn load_workspace(&self) -> Result<Option<Snapshot>, String> {
        let Some((mut state, original)) = self.read_snapshot()? else {
            self.check_missing_workspace()?;
            return Ok(None);
        };
        if state.recovered {
            return Ok(Some(state));
        }
        state.repair_ssh_checkouts();
        let mut changed = false;
        for (id, c) in &mut state.remote.checkouts {
            // Personal checkouts never had a nearby Boat VM window profile.
            if c.is_personal(id) {
                continue;
            }
            let imported = state.remote.imported_profiles.contains(id);
            if imported && c.defaults.is_some() {
                continue;
            }
            let Some(machine) = c.machine() else {
                continue;
            };
            let target = NativeTarget {
                machine: machine.key.clone(),
                repository: c.source.repository.clone(),
                checkout_root: c.root.clone().unwrap_or_default(),
            };
            let legacy = Store(target.store_path(&self.0));
            if !legacy.0.is_file() {
                continue;
            }
            let Ok(_lock) = legacy.lock() else {
                continue;
            };
            let Ok(Some(mut old)) = legacy.load() else {
                continue;
            };
            let Some(root) = old
                .projects
                .first()
                .map(|p| p.path.as_str())
                .or_else(|| old.sessions.first().map(|s| s.scope.project.as_str()))
                .or(c.root.as_deref())
                .map(str::to_owned)
            else {
                continue;
            };
            let project = crate::remote::native::project_key(id);
            if c.defaults.is_none() {
                c.defaults = Some(crate::remote::ProviderDefaults {
                    provider: old.preferences.default_provider,
                    options: old.preferences.providers,
                    focus_models: old.preferences.focus_models,
                    favorites: old.preferences.favorite_models,
                });
                changed = true;
            }
            if imported {
                continue;
            }
            let selected = old.selected;
            let mut imported_selected = None;
            for (old_index, mut s) in old
                .sessions
                .into_iter()
                .enumerate()
                .filter(|(_, session)| session.scope.project == root)
            {
                s.scope.project.clone_from(&project);
                let index = state.sessions.len();
                state.sessions.push(s);
                if selected == Some(old_index) {
                    imported_selected = Some(index);
                }
            }
            if let Some(i) = imported_selected {
                state.remembered_checkouts.insert(project.clone(), i);
            }
            if let Some(files) = old.preferences.files.remove(&root) {
                state
                    .preferences
                    .files
                    .entry(project.clone())
                    .or_insert(files);
            }
            if old.home.project.as_deref() == Some(&root)
                && (!old.home.text.is_empty()
                    || !old.home.attachments.is_empty()
                    || old.home.options != Default::default()
                    || old.home.provider.is_some())
            {
                let mut draft = super::migration::saved(
                    crate::application::Scope {
                        project,
                        provider: old
                            .home
                            .provider
                            .unwrap_or(old.preferences.default_provider),
                    },
                    None,
                );
                draft.draft = old.home.text;
                draft.options = old.home.options;
                draft.attachments = old.home.attachments.into();
                state.sessions.push(draft);
            }
            state.remote.imported_profiles.insert(id.clone());
            changed = true;
        }
        // Capture the exact input, including fields omitted by serde, before
        // committing profile imports, SSH repairs or older wire formats.
        if changed || serde_json::to_vec(&state).map_err(|e| e.to_string())? != original {
            self.before_migration(&state, &original)?;
            self.save(&state)?;
        } else {
            self.seed_backup(&state, &original)?;
        }
        Ok(Some(state))
    }
}
