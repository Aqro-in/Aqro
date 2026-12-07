use std::collections::HashMap;

use crate::managers::session_store::{PersistedStudioState, SESSION_STATE_VERSION};
use crate::types::{
    AgentType, CardinalDir, ExecutionPolicy, LayoutNode, PaneLifecycle, PaneRect, PaneState,
    SnapPosition, SplitDirection, Workspace, WorkspaceMode,
};

pub struct WorkspaceManager {
    pub workspaces: Vec<Workspace>,
    pub active_workspace_id: String,
    pub last_pane_rects: HashMap<String, egui::Rect>,
    id_counter: u64,
    ws_title_counter: u64,
    color_cursor: u8,
}

impl WorkspaceManager {
    pub fn new() -> Self {
        let ws = Workspace {
            id: "ws-1".to_string(),
            name: "1: Main".to_string(),
            layout: None,
            panes: HashMap::new(),
            active_pane_id: None,
        };
        Self {
            workspaces: vec![ws],
            active_workspace_id: "ws-1".to_string(),
            last_pane_rects: HashMap::new(),
            id_counter: 1,
            ws_title_counter: 1,
            color_cursor: 0,
        }
    }

    pub fn from_persisted(mut state: PersistedStudioState) -> Self {
        if state.workspaces.is_empty() {
            return Self::new();
        }

        for ws in &mut state.workspaces {
            ws.layout = ws
                .layout
                .take()
                .and_then(|root| prune_missing_panes(root, &ws.panes));

            for pane in ws.panes.values_mut() {
                pane.session_id.clear();
                pane.lifecycle = PaneLifecycle::Dormant {
                    last_exit: None,
                    snapshot_lines: Vec::new(),
                };
            }

            let active_valid = ws
                .active_pane_id
                .as_ref()
                .is_some_and(|pid| ws.panes.contains_key(pid));
            if !active_valid {
                let tiled_ids = collect_pane_ids(ws.layout.as_ref());
                ws.active_pane_id = tiled_ids.into_iter().next().or_else(|| {
                    let mut keys: Vec<String> = ws.panes.keys().cloned().collect();
                    keys.sort();
                    keys.into_iter().next()
                });
            }
        }

        let active_workspace_id = if state
            .workspaces
            .iter()
            .any(|w| w.id == state.active_workspace_id)
        {
            state.active_workspace_id
        } else {
            state.workspaces[0].id.clone()
        };

        let max_existing = max_numeric_id(&state.workspaces);
        let id_counter = state.id_counter.max(max_existing).saturating_add(1).max(1);
        let max_title_num = state
            .workspaces
            .iter()
            .filter_map(|w| parse_leading_workspace_num(&w.name))
            .max()
            .unwrap_or(1);
        let ws_title_counter = (state.workspaces.len() as u64).max(max_title_num).max(1);
        let color_cursor = crate::crew::identity::resume_color_cursor(&state.workspaces);

        Self {
            workspaces: state.workspaces,
            active_workspace_id,
            last_pane_rects: HashMap::new(),
            id_counter,
            ws_title_counter,
            color_cursor,
        }
    }

    pub fn to_persisted(&self, mode: WorkspaceMode, saved_at: i64) -> PersistedStudioState {
        let mut workspaces = self.workspaces.clone();
        for ws in &mut workspaces {
            for pane in ws.panes.values_mut() {
                if let PaneLifecycle::Dormant { snapshot_lines, .. } = &mut pane.lifecycle {
                    snapshot_lines.clear();
                }
            }
        }
        PersistedStudioState {
            version: SESSION_STATE_VERSION,
            mode,
            active_workspace_id: self.active_workspace_id.clone(),
            workspaces,
            id_counter: self.id_counter,
            saved_at,
        }
    }

    pub fn mark_pane_live(&mut self, pane_id: &str, session_id: String) {
        for ws in &mut self.workspaces {
            if let Some(pane) = ws.panes.get_mut(pane_id) {
                pane.session_id = session_id;
                pane.lifecycle = PaneLifecycle::Live;
                break;
            }
        }
    }

    pub fn has_workspace(&self, ws_id: &str) -> bool {
        self.workspaces.iter().any(|w| w.id == ws_id)
    }

    fn next_id(&mut self, prefix: &str) -> String {
        self.id_counter += 1;
        format!("{prefix}-{}", self.id_counter)
    }

    pub fn active(&self) -> &Workspace {
        self.workspaces
            .iter()
            .find(|w| w.id == self.active_workspace_id)
            .unwrap_or(&self.workspaces[0])
    }

    pub fn active_mut(&mut self) -> &mut Workspace {
        let id = self.active_workspace_id.clone();
        if let Some(idx) = self.workspaces.iter().position(|w| w.id == id) {
            &mut self.workspaces[idx]
        } else {
            &mut self.workspaces[0]
        }
    }

    pub fn active_pane(&self) -> Option<&PaneState> {
        let ws = self.active();
        ws.active_pane_id
            .as_ref()
            .and_then(|pid| ws.panes.get(pid))
    }

    /// Creates a new workspace, switches to it immediately, and returns its ID synchronously
    pub fn create_workspace(&mut self, name: Option<&str>) -> String {
        self.ws_title_counter += 1;
        let num = self.ws_title_counter;
        let ws_id = self.next_id("ws");
        let title = name
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("{num}: Workspace"));

        self.workspaces.push(Workspace {
            id: ws_id.clone(),
            name: title,
            layout: None,
            panes: HashMap::new(),
            active_pane_id: None,
        });
        self.active_workspace_id = ws_id.clone();
        self.last_pane_rects.clear();
        ws_id
    }

    pub fn switch_workspace(&mut self, ws_id: &str) {
        if self.workspaces.iter().any(|w| w.id == ws_id) {
            if self.active_workspace_id != ws_id {
                self.last_pane_rects.clear();
            }
            self.active_workspace_id = ws_id.to_string();
        }
    }

    pub fn switch_by_index(&mut self, zero_based: usize) {
        if let Some(ws) = self.workspaces.get(zero_based) {
            let target_id = ws.id.clone();
            if self.active_workspace_id != target_id {
                self.last_pane_rects.clear();
            }
            self.active_workspace_id = target_id;
        }
    }

    pub fn rename_workspace(&mut self, ws_id: &str, new_name: &str) {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some(ws) = self.workspaces.iter_mut().find(|w| w.id == ws_id) {
            ws.name = trimmed.to_string();
        }
    }

    /// Removes a workspace and returns ALL session IDs belonging to it so the caller kills their PTYs!
    pub fn delete_workspace(&mut self, ws_id: &str) -> Vec<String> {
        if self.workspaces.len() <= 1 {
            return Vec::new();
        }
        let Some(idx) = self.workspaces.iter().position(|w| w.id == ws_id) else {
            return Vec::new();
        };
        let removed = self.workspaces.remove(idx);
        if self.active_workspace_id == ws_id {
            let next_idx = idx.min(self.workspaces.len() - 1);
            self.active_workspace_id = self.workspaces[next_idx].id.clone();
            self.last_pane_rects.clear();
        }
        removed.panes.into_values().map(|p| p.session_id).collect()
    }

    #[allow(clippy::too_many_arguments, dead_code)]
    pub fn insert_pane_into_workspace(
        &mut self,
        target_ws_id: Option<&str>,
        session_id: String,
        agent: AgentType,
        title: String,
        profile_id: Option<String>,
        profile_alias: Option<String>,
        cwd: String,
        args: Vec<String>,
        split_dir: SplitDirection,
    ) -> String {
        self.insert_pane_splitting_target(
            target_ws_id,
            None,
            session_id,
            agent,
            title,
            profile_id,
            profile_alias,
            cwd,
            args,
            split_dir,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn insert_pane_splitting_target(
        &mut self,
        target_ws_id: Option<&str>,
        explicit_split_target: Option<&str>,
        session_id: String,
        agent: AgentType,
        title: String,
        profile_id: Option<String>,
        profile_alias: Option<String>,
        cwd: String,
        args: Vec<String>,
        split_dir: SplitDirection,
    ) -> String {
        let pane_id = self.next_id("pane");
        let node_id = self.next_id("node");
        let split_id = self.next_id("split");

        let ws_id = target_ws_id
            .map(|s| s.to_string())
            .unwrap_or_else(|| self.active_workspace_id.clone());

        if !self.workspaces.iter().any(|w| w.id == ws_id) {
            return pane_id;
        }

        let (auto_name, auto_handle) =
            crate::crew::identity::auto_identity_for_workspaces(agent, &self.workspaces);
        let assigned_color = crate::crew::identity::next_color_idx(&mut self.color_cursor);

        let Some(ws) = self.workspaces.iter_mut().find(|w| w.id == ws_id) else {
            return pane_id;
        };

        // Unmaximize existing panes so the newly split pane is immediately visible
        for existing in ws.panes.values_mut() {
            existing.is_maximized = false;
        }

        let floating_count = ws.panes.values().filter(|p| p.is_floating).count() as f32;
        let pane = PaneState {
            id: pane_id.clone(),
            session_id,
            agent,
            title,
            profile_id,
            profile_alias,
            worktree_branch: None,
            cwd,
            args,
            is_maximized: false,
            is_floating: false,
            floating_rect: PaneRect {
                x: 90.0 + floating_count * 28.0,
                y: 80.0 + floating_count * 28.0,
                width: 620.0,
                height: 400.0,
            },
            z_index: 100 + ws.panes.len() as u32,
            font_size: 13.0,
            lifecycle: PaneLifecycle::Live,
            policy: ExecutionPolicy::Guarded,
            base_branch: None,
            role_alias: Some(auto_handle),
            custom_title: Some(auto_name),
            color_idx: Some(assigned_color),
            native: None,
            last_active_at: None,
        };

        let new_leaf = LayoutNode::Pane {
            id: node_id,
            pane_id: pane_id.clone(),
        };

        let target_pane = explicit_split_target
            .map(|s| s.to_string())
            .or_else(|| ws.active_pane_id.clone());
        ws.panes.insert(pane_id.clone(), pane);

        ws.layout = match ws.layout.take() {
            None => Some(new_leaf),
            Some(existing_root) => {
                let can_split_target = target_pane
                    .as_ref()
                    .and_then(|tid| ws.panes.get(tid).map(|p| (tid, p)))
                    .map(|(tid, p)| !p.is_floating && subtree_contains(&existing_root, tid))
                    .unwrap_or(false);

                if let (true, Some(tid)) = (can_split_target, target_pane) {
                    Some(replace_pane_with_split(
                        existing_root,
                        &tid,
                        split_id,
                        split_dir,
                        new_leaf,
                    ))
                } else {
                    Some(LayoutNode::Split {
                        id: split_id,
                        direction: split_dir,
                        ratio: 0.5,
                        first: Box::new(existing_root),
                        second: Box::new(new_leaf),
                    })
                }
            }
        };

        ws.active_pane_id = Some(pane_id.clone());
        pane_id
    }

    /// Removes a pane from the active workspace and returns its `session_id` for cleanup
    pub fn remove_pane(&mut self, pane_id: &str) -> Option<String> {
        self.last_pane_rects.remove(pane_id);
        let ws = self.active_mut();
        let removed = ws.panes.remove(pane_id)?;
        ws.layout = ws.layout.take().and_then(|r| remove_pane_node(r, pane_id));

        if ws.active_pane_id.as_deref() == Some(pane_id) {
            let tiled_ids = collect_pane_ids(ws.layout.as_ref());
            ws.active_pane_id = tiled_ids.into_iter().next().or_else(|| {
                let mut keys: Vec<String> = ws.panes.keys().cloned().collect();
                keys.sort();
                keys.into_iter().next()
            });
        }

        Some(removed.session_id)
    }

    pub fn focus_pane(&mut self, pane_id: &str) {
        let ws = self.active_mut();
        if ws.panes.contains_key(pane_id) {
            let max_z = ws
                .panes
                .values()
                .map(|p| p.z_index)
                .max()
                .unwrap_or(100);
            for (id, p) in ws.panes.iter_mut() {
                // Clear any sibling's maximized flag so jumping/focusing another pane reveals it
                if id != pane_id {
                    p.is_maximized = false;
                } else if p.is_floating {
                    p.z_index = max_z + 1;
                }
            }
            ws.active_pane_id = Some(pane_id.to_string());
        }
    }

    pub fn navigate_focus(&mut self, next: bool) {
        let ws = self.active_mut();
        // Unmaximize if navigating focus away from a maximized pane
        for p in ws.panes.values_mut() {
            p.is_maximized = false;
        }
        let mut ids = collect_pane_ids(ws.layout.as_ref());
        let mut floating: Vec<(&String, u32)> = ws
            .panes
            .iter()
            .filter(|(_, p)| p.is_floating)
            .map(|(id, p)| (id, p.z_index))
            .collect();
        floating.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(b.0)));
        for (fid, _) in floating {
            if !ids.iter().any(|x| x == fid) {
                ids.push(fid.clone());
            }
        }
        if ids.is_empty() {
            return;
        }
        let cur = ws
            .active_pane_id
            .as_ref()
            .and_then(|id| ids.iter().position(|x| x == id))
            .unwrap_or(0);
        let idx = if next {
            (cur + 1) % ids.len()
        } else {
            (cur + ids.len() - 1) % ids.len()
        };
        let target_id = ids[idx].clone();
        let max_z = ws.panes.values().map(|p| p.z_index).max().unwrap_or(100);
        if let Some(p) = ws.panes.get_mut(&target_id) {
            if p.is_floating {
                p.z_index = max_z + 1;
            }
        }
        ws.active_pane_id = Some(target_id);
    }

    pub fn resize_split(&mut self, split_id: &str, ratio: f32) {
        let clamped = ratio.clamp(0.08, 0.92);
        let ws = self.active_mut();
        if let Some(root) = ws.layout.as_mut() {
            update_split_ratio(root, split_id, clamped);
        }
    }

    /// Leaf-weighted equalization so 3, 5, or 20 panes get evenly proportioned columns/rows!
    pub fn equalize_splits(&mut self) {
        let ws = self.active_mut();
        if let Some(root) = ws.layout.as_mut() {
            equalize_tree_weighted(root);
        }
    }

    pub fn rotate_layout(&mut self) {
        let ws = self.active_mut();
        if let Some(root) = ws.layout.as_mut() {
            rotate_tree(root);
        }
    }

    pub fn toggle_maximize(&mut self, pane_id: &str) {
        let ws = self.active_mut();
        if !ws.panes.contains_key(pane_id) {
            return;
        }
        let target_state = !ws
            .panes
            .get(pane_id)
            .map(|p| p.is_maximized)
            .unwrap_or(false);
        for (id, p) in ws.panes.iter_mut() {
            p.is_maximized = id == pane_id && target_state;
        }
        ws.active_pane_id = Some(pane_id.to_string());
    }

    pub fn toggle_floating(&mut self, pane_id: &str) {
        let node_id = self.next_id("node");
        let split_id = self.next_id("split");
        let ws = self.active_mut();
        let Some(currently_floating) = ws.panes.get(pane_id).map(|p| p.is_floating) else {
            return;
        };

        if currently_floating {
            // Unmaximize all panes so the newly docked pane is immediately visible
            for p in ws.panes.values_mut() {
                p.is_maximized = false;
            }
            if let Some(p) = ws.panes.get_mut(pane_id) {
                p.is_floating = false;
                p.is_maximized = false;
            }
            let cleaned = ws.layout.take().and_then(|r| remove_pane_node(r, pane_id));
            let leaf = LayoutNode::Pane {
                id: node_id,
                pane_id: pane_id.to_string(),
            };
            ws.layout = Some(match cleaned {
                None => leaf,
                Some(tree) => LayoutNode::Split {
                    id: split_id,
                    direction: SplitDirection::Horizontal,
                    ratio: 0.5,
                    first: Box::new(tree),
                    second: Box::new(leaf),
                },
            });
        } else {
            ws.layout = ws.layout.take().and_then(|r| remove_pane_node(r, pane_id));
            let max_z = ws.panes.values().map(|p| p.z_index).max().unwrap_or(100);
            if let Some(p) = ws.panes.get_mut(pane_id) {
                p.is_floating = true;
                p.is_maximized = false;
                p.z_index = max_z + 1;
            }
        }
        ws.active_pane_id = Some(pane_id.to_string());
    }

    pub fn move_pane(
        &mut self,
        source_id: &str,
        target_id: Option<&str>,
        pos: SnapPosition,
    ) {
        if Some(source_id) == target_id && !pos.is_workspace() {
            return;
        }
        let node_id = self.next_id("node");
        let split_id = self.next_id("split");
        let ws = self.active_mut();

        if !ws.panes.contains_key(source_id) {
            return;
        }

        let source_float_rect = ws.panes.get(source_id).map(|p| p.floating_rect);
        for p in ws.panes.values_mut() {
            p.is_maximized = false;
        }

        if pos == SnapPosition::Swap {
            if let Some(tid) = target_id {
                if source_id == tid || !ws.panes.contains_key(tid) {
                    return;
                }
                if let Some(root) = ws.layout.as_mut() {
                    let src_in_tree = subtree_contains(root, source_id);
                    let tgt_in_tree = subtree_contains(root, tid);
                    if src_in_tree && tgt_in_tree {
                        swap_panes(root, source_id, tid);
                        if let Some(p) = ws.panes.get_mut(source_id) {
                            p.is_floating = false;
                        }
                        if let Some(p) = ws.panes.get_mut(tid) {
                            p.is_floating = false;
                        }
                        ws.active_pane_id = Some(source_id.to_string());
                        return;
                    } else if !src_in_tree && tgt_in_tree {
                        // Floating source swaps into target's tiled slot; target becomes floating with source's old rect
                        replace_pane_id(root, tid, source_id);
                        let max_z = ws.panes.values().map(|p| p.z_index).max().unwrap_or(100);
                        if let Some(p) = ws.panes.get_mut(source_id) {
                            p.is_floating = false;
                        }
                        if let Some(t) = ws.panes.get_mut(tid) {
                            t.is_floating = true;
                            if let Some(rect) = source_float_rect {
                                t.floating_rect = rect;
                            }
                            t.z_index = max_z + 1;
                        }
                        ws.active_pane_id = Some(source_id.to_string());
                        return;
                    } else if src_in_tree && !tgt_in_tree {
                        let target_float_rect = ws.panes.get(tid).map(|p| p.floating_rect);
                        replace_pane_id(root, source_id, tid);
                        let max_z = ws.panes.values().map(|p| p.z_index).max().unwrap_or(100);
                        if let Some(t) = ws.panes.get_mut(tid) {
                            t.is_floating = false;
                        }
                        if let Some(p) = ws.panes.get_mut(source_id) {
                            p.is_floating = true;
                            if let Some(rect) = target_float_rect {
                                p.floating_rect = rect;
                            }
                            p.z_index = max_z + 1;
                        }
                        ws.active_pane_id = Some(source_id.to_string());
                        return;
                    }
                }
            }
        }

        if let Some(p) = ws.panes.get_mut(source_id) {
            p.is_floating = false;
            p.is_maximized = false;
        }

        let without_source = ws.layout.take().and_then(|r| remove_pane_node(r, source_id));
        let source_leaf = LayoutNode::Pane {
            id: node_id,
            pane_id: source_id.to_string(),
        };

        ws.layout = Some(match without_source {
            None => source_leaf,
            Some(tree) => {
                if pos.is_workspace() {
                    let (dir, src_first) = match pos {
                        SnapPosition::WorkspaceLeft => (SplitDirection::Horizontal, true),
                        SnapPosition::WorkspaceRight => (SplitDirection::Horizontal, false),
                        SnapPosition::WorkspaceTop => (SplitDirection::Vertical, true),
                        SnapPosition::WorkspaceBottom => (SplitDirection::Vertical, false),
                        _ => (SplitDirection::Horizontal, false),
                    };
                    let (first, second) = if src_first {
                        (Box::new(source_leaf), Box::new(tree))
                    } else {
                        (Box::new(tree), Box::new(source_leaf))
                    };
                    LayoutNode::Split {
                        id: split_id,
                        direction: dir,
                        ratio: 0.5,
                        first,
                        second,
                    }
                } else if let Some(tid) = target_id.filter(|id| subtree_contains(&tree, id)) {
                    insert_relative(tree, tid, split_id, source_leaf, pos)
                } else {
                    // Never orphan source_leaf if target_id is None or missing from tree
                    LayoutNode::Split {
                        id: split_id,
                        direction: SplitDirection::Horizontal,
                        ratio: 0.5,
                        first: Box::new(tree),
                        second: Box::new(source_leaf),
                    }
                }
            }
        });
        ws.active_pane_id = Some(source_id.to_string());
    }

    pub fn move_active_spatial(&mut self, forward: bool) {
        let ws = self.active();
        let Some(active_id) = ws.active_pane_id.clone() else {
            return;
        };
        let ids = collect_pane_ids(ws.layout.as_ref());
        if ids.len() <= 1 {
            return;
        }
        let Some(cur) = ids.iter().position(|x| x == &active_id) else {
            return;
        };
        let target_idx = if forward {
            (cur + 1) % ids.len()
        } else {
            (cur + ids.len() - 1) % ids.len()
        };
        let target_id = ids[target_idx].clone();
        self.move_pane(&active_id, Some(&target_id), SnapPosition::Swap);
    }

    fn has_geometric_rects_for(&self, active_id: &str) -> bool {
        if !self.last_pane_rects.contains_key(active_id) {
            return false;
        }
        let ws = self.active();
        if ws
            .panes
            .get(active_id)
            .map(|p| p.is_floating)
            .unwrap_or(true)
        {
            return false;
        }
        let valid_tiled_count = self
            .last_pane_rects
            .keys()
            .filter(|pid| ws.panes.get(*pid).is_some_and(|p| !p.is_floating))
            .count();
        valid_tiled_count >= 2
    }

    fn find_geometric_neighbor(&self, source_id: &str, dir: CardinalDir) -> Option<String> {
        let ws = self.active();
        let src_rect = self.last_pane_rects.get(source_id).copied()?;
        let src_center = src_rect.center();
        const EDGE_TOL: f32 = 16.0;

        let mut best: Option<(bool, f32, f32, String)> = None;
        for (cand_id, &cand_rect) in &self.last_pane_rects {
            if cand_id == source_id {
                continue;
            }
            let Some(pane) = ws.panes.get(cand_id) else {
                continue;
            };
            if pane.is_floating {
                continue;
            }
            let cand_center = cand_rect.center();
            let (in_dir, edge_dist, perp_overlap, perp_dist) = match dir {
                CardinalDir::Left => {
                    let ok = cand_center.x < src_center.x - 1.0
                        && cand_rect.right() <= src_rect.left() + EDGE_TOL;
                    let gap = (src_rect.left() - cand_rect.right()).max(0.0);
                    let overlap = (src_rect.bottom().min(cand_rect.bottom())
                        - src_rect.top().max(cand_rect.top()))
                    .max(0.0);
                    let pd = (cand_center.y - src_center.y).abs();
                    (ok, gap, overlap, pd)
                }
                CardinalDir::Right => {
                    let ok = cand_center.x > src_center.x + 1.0
                        && cand_rect.left() >= src_rect.right() - EDGE_TOL;
                    let gap = (cand_rect.left() - src_rect.right()).max(0.0);
                    let overlap = (src_rect.bottom().min(cand_rect.bottom())
                        - src_rect.top().max(cand_rect.top()))
                    .max(0.0);
                    let pd = (cand_center.y - src_center.y).abs();
                    (ok, gap, overlap, pd)
                }
                CardinalDir::Up => {
                    let ok = cand_center.y < src_center.y - 1.0
                        && cand_rect.bottom() <= src_rect.top() + EDGE_TOL;
                    let gap = (src_rect.top() - cand_rect.bottom()).max(0.0);
                    let overlap = (src_rect.right().min(cand_rect.right())
                        - src_rect.left().max(cand_rect.left()))
                    .max(0.0);
                    let pd = (cand_center.x - src_center.x).abs();
                    (ok, gap, overlap, pd)
                }
                CardinalDir::Down => {
                    let ok = cand_center.y > src_center.y + 1.0
                        && cand_rect.top() >= src_rect.bottom() - EDGE_TOL;
                    let gap = (cand_rect.top() - src_rect.bottom()).max(0.0);
                    let overlap = (src_rect.right().min(cand_rect.right())
                        - src_rect.left().max(cand_rect.left()))
                    .max(0.0);
                    let pd = (cand_center.x - src_center.x).abs();
                    (ok, gap, overlap, pd)
                }
            };
            if !in_dir {
                continue;
            }
            let has_overlap = perp_overlap > 1.0;
            let cand_score = (!has_overlap, edge_dist, perp_dist, cand_id.clone());
            let replace = match &best {
                None => true,
                Some(cur) => {
                    cand_score.0.cmp(&cur.0)
                        .then_with(|| cand_score.1.total_cmp(&cur.1))
                        .then_with(|| cand_score.2.total_cmp(&cur.2))
                        .then_with(|| cand_score.3.cmp(&cur.3))
                        == std::cmp::Ordering::Less
                }
            };
            if replace {
                best = Some(cand_score);
            }
        }
        best.map(|b| b.3)
    }

    /// Navigates active pane focus in 2D geometric space using `last_pane_rects`,
    /// falling back to preorder `navigate_focus` when rects are not yet populated.
    pub fn navigate_focus_dir(&mut self, dir: CardinalDir) -> Option<String> {
        if self.active().panes.is_empty() {
            return None;
        }
        let active_id = self.active().active_pane_id.clone();
        if let Some(ref aid) = active_id {
            if self.has_geometric_rects_for(aid) {
                let target = self.find_geometric_neighbor(aid, dir)?;
                for p in self.active_mut().panes.values_mut() {
                    p.is_maximized = false;
                }
                self.focus_pane(&target);
                return Some(target);
            }
        }

        let forward = matches!(dir, CardinalDir::Right | CardinalDir::Down);
        self.navigate_focus(forward);
        self.active().active_pane_id.clone()
    }

    /// Swaps the active pane with its 2D geometric neighbor in `dir`,
    /// falling back to preorder `move_active_spatial` when rects are not yet populated.
    pub fn swap_active_dir(&mut self, dir: CardinalDir) -> bool {
        let Some(active_id) = self.active().active_pane_id.clone() else {
            return false;
        };
        if self.has_geometric_rects_for(&active_id) {
            let Some(target_id) = self.find_geometric_neighbor(&active_id, dir) else {
                return false;
            };
            self.move_pane(&active_id, Some(&target_id), SnapPosition::Swap);
            if let (Some(r_src), Some(r_tgt)) = (
                self.last_pane_rects.get(&active_id).copied(),
                self.last_pane_rects.get(&target_id).copied(),
            ) {
                self.last_pane_rects.insert(active_id, r_tgt);
                self.last_pane_rects.insert(target_id, r_src);
            }
            return true;
        }

        let ids = collect_pane_ids(self.active().layout.as_ref());
        if ids.len() <= 1 || !ids.iter().any(|x| x == &active_id) {
            return false;
        }
        let forward = matches!(dir, CardinalDir::Right | CardinalDir::Down);
        self.move_active_spatial(forward);
        true
    }

    /// Walks up from `active_pane_id` to the nearest ancestor `LayoutNode::Split`
    /// matching `dir`'s axis and nudges its split ratio clamped to `0.10..=0.90`.
    pub fn resize_active_split(&mut self, dir: CardinalDir, step: f32) -> bool {
        if step == 0.0 || !step.is_finite() {
            return false;
        }
        let target_axis = match dir {
            CardinalDir::Left | CardinalDir::Right => SplitDirection::Horizontal,
            CardinalDir::Up | CardinalDir::Down => SplitDirection::Vertical,
        };
        let delta = match dir {
            CardinalDir::Left | CardinalDir::Up => -step,
            CardinalDir::Right | CardinalDir::Down => step,
        };
        let ws = self.active_mut();
        let Some(active_id) = ws.active_pane_id.clone() else {
            return false;
        };
        let Some(root) = ws.layout.as_mut() else {
            return false;
        };
        resize_nearest_ancestor_split(root, &active_id, target_axis, delta)
    }
}

pub fn collect_pane_ids(node: Option<&LayoutNode>) -> Vec<String> {
    let Some(n) = node else {
        return Vec::new();
    };
    match n {
        LayoutNode::Pane { pane_id, .. } => vec![pane_id.clone()],
        LayoutNode::Split { first, second, .. } => {
            let mut out = collect_pane_ids(Some(first));
            out.extend(collect_pane_ids(Some(second)));
            out
        }
    }
}

fn replace_pane_with_split(
    node: LayoutNode,
    target_pane_id: &str,
    split_id: String,
    direction: SplitDirection,
    new_leaf: LayoutNode,
) -> LayoutNode {
    match node {
        LayoutNode::Pane { ref pane_id, .. } if pane_id == target_pane_id => LayoutNode::Split {
            id: split_id,
            direction,
            ratio: 0.5,
            first: Box::new(node),
            second: Box::new(new_leaf),
        },
        LayoutNode::Pane { .. } => node,
        LayoutNode::Split {
            id,
            direction: d,
            ratio,
            first,
            second,
        } => {
            if subtree_contains(&first, target_pane_id) {
                LayoutNode::Split {
                    id,
                    direction: d,
                    ratio,
                    first: Box::new(replace_pane_with_split(
                        *first,
                        target_pane_id,
                        split_id,
                        direction,
                        new_leaf,
                    )),
                    second,
                }
            } else if subtree_contains(&second, target_pane_id) {
                LayoutNode::Split {
                    id,
                    direction: d,
                    ratio,
                    first,
                    second: Box::new(replace_pane_with_split(
                        *second,
                        target_pane_id,
                        split_id,
                        direction,
                        new_leaf,
                    )),
                }
            } else {
                LayoutNode::Split {
                    id: split_id,
                    direction,
                    ratio: 0.5,
                    first: Box::new(LayoutNode::Split {
                        id,
                        direction: d,
                        ratio,
                        first,
                        second,
                    }),
                    second: Box::new(new_leaf),
                }
            }
        }
    }
}

fn subtree_contains(node: &LayoutNode, target_pane_id: &str) -> bool {
    match node {
        LayoutNode::Pane { pane_id, .. } => pane_id == target_pane_id,
        LayoutNode::Split { first, second, .. } => {
            subtree_contains(first, target_pane_id) || subtree_contains(second, target_pane_id)
        }
    }
}

fn replace_pane_id(node: &mut LayoutNode, old_id: &str, new_id: &str) {
    match node {
        LayoutNode::Pane { pane_id, .. } => {
            if pane_id == old_id {
                *pane_id = new_id.to_string();
            }
        }
        LayoutNode::Split { first, second, .. } => {
            replace_pane_id(first, old_id, new_id);
            replace_pane_id(second, old_id, new_id);
        }
    }
}

fn remove_pane_node(node: LayoutNode, target_pane_id: &str) -> Option<LayoutNode> {
    match node {
        LayoutNode::Pane { pane_id, .. } if pane_id == target_pane_id => None,
        LayoutNode::Pane { .. } => Some(node),
        LayoutNode::Split {
            id,
            direction,
            ratio,
            first,
            second,
        } => {
            let f = remove_pane_node(*first, target_pane_id);
            let s = remove_pane_node(*second, target_pane_id);
            match (f, s) {
                (Some(f), Some(s)) => Some(LayoutNode::Split {
                    id,
                    direction,
                    ratio,
                    first: Box::new(f),
                    second: Box::new(s),
                }),
                (Some(only), None) | (None, Some(only)) => Some(only),
                (None, None) => None,
            }
        }
    }
}

fn swap_panes(node: &mut LayoutNode, p1: &str, p2: &str) {
    match node {
        LayoutNode::Pane { pane_id, .. } => {
            if pane_id == p1 {
                *pane_id = p2.to_string();
            } else if pane_id == p2 {
                *pane_id = p1.to_string();
            }
        }
        LayoutNode::Split { first, second, .. } => {
            swap_panes(first, p1, p2);
            swap_panes(second, p1, p2);
        }
    }
}

fn insert_relative(
    node: LayoutNode,
    target_pane_id: &str,
    split_id: String,
    source_leaf: LayoutNode,
    pos: SnapPosition,
) -> LayoutNode {
    match node {
        LayoutNode::Pane { ref pane_id, .. } if pane_id == target_pane_id => {
            let (dir, src_first) = match pos {
                SnapPosition::Left => (SplitDirection::Horizontal, true),
                SnapPosition::Right => (SplitDirection::Horizontal, false),
                SnapPosition::Top => (SplitDirection::Vertical, true),
                _ => (SplitDirection::Vertical, false),
            };
            let (first, second) = if src_first {
                (Box::new(source_leaf), Box::new(node))
            } else {
                (Box::new(node), Box::new(source_leaf))
            };
            LayoutNode::Split {
                id: split_id,
                direction: dir,
                ratio: 0.5,
                first,
                second,
            }
        }
        LayoutNode::Pane { .. } => node,
        LayoutNode::Split {
            id,
            direction,
            ratio,
            first,
            second,
        } => {
            if subtree_contains(&first, target_pane_id) {
                LayoutNode::Split {
                    id,
                    direction,
                    ratio,
                    first: Box::new(insert_relative(
                        *first,
                        target_pane_id,
                        split_id,
                        source_leaf,
                        pos,
                    )),
                    second,
                }
            } else if subtree_contains(&second, target_pane_id) {
                LayoutNode::Split {
                    id,
                    direction,
                    ratio,
                    first,
                    second: Box::new(insert_relative(
                        *second,
                        target_pane_id,
                        split_id,
                        source_leaf,
                        pos,
                    )),
                }
            } else {
                LayoutNode::Split {
                    id: split_id,
                    direction: SplitDirection::Horizontal,
                    ratio: 0.5,
                    first: Box::new(LayoutNode::Split {
                        id,
                        direction,
                        ratio,
                        first,
                        second,
                    }),
                    second: Box::new(source_leaf),
                }
            }
        }
    }
}

fn update_split_ratio(node: &mut LayoutNode, target_split_id: &str, ratio: f32) {
    if let LayoutNode::Split {
        id,
        ratio: r,
        first,
        second,
        ..
    } = node
    {
        if id == target_split_id {
            *r = ratio;
        } else {
            update_split_ratio(first, target_split_id, ratio);
            update_split_ratio(second, target_split_id, ratio);
        }
    }
}

/// Counts leaves along matching axis and assigns balanced ratio `w1 / (w1 + w2)`
fn equalize_tree_weighted(node: &mut LayoutNode) -> usize {
    match node {
        LayoutNode::Pane { .. } => 1,
        LayoutNode::Split {
            direction,
            ratio,
            first,
            second,
            ..
        } => {
            let f_count = equalize_tree_weighted(first).max(1);
            let s_count = equalize_tree_weighted(second).max(1);
            let f_same_axis = axis_span(first, *direction);
            let s_same_axis = axis_span(second, *direction);
            let total = (f_same_axis + s_same_axis).max(2) as f32;
            *ratio = (f_same_axis as f32 / total).clamp(0.08, 0.92);
            f_count + s_count
        }
    }
}

fn axis_span(node: &LayoutNode, axis: SplitDirection) -> usize {
    match node {
        LayoutNode::Pane { .. } => 1,
        LayoutNode::Split {
            direction,
            first,
            second,
            ..
        } => {
            if *direction == axis {
                axis_span(first, axis) + axis_span(second, axis)
            } else {
                axis_span(first, axis).max(axis_span(second, axis))
            }
        }
    }
}

fn rotate_tree(node: &mut LayoutNode) {
    if let LayoutNode::Split {
        direction,
        first,
        second,
        ..
    } = node
    {
        *direction = match direction {
            SplitDirection::Horizontal => SplitDirection::Vertical,
            SplitDirection::Vertical => SplitDirection::Horizontal,
        };
        rotate_tree(first);
        rotate_tree(second);
    }
}

fn prune_missing_panes(
    node: LayoutNode,
    panes: &HashMap<String, PaneState>,
) -> Option<LayoutNode> {
    match node {
        LayoutNode::Pane { ref pane_id, .. } => {
            if panes.contains_key(pane_id) {
                Some(node)
            } else {
                None
            }
        }
        LayoutNode::Split {
            id,
            direction,
            ratio,
            first,
            second,
        } => {
            let f = prune_missing_panes(*first, panes);
            let s = prune_missing_panes(*second, panes);
            match (f, s) {
                (Some(f), Some(s)) => Some(LayoutNode::Split {
                    id,
                    direction,
                    ratio: ratio.clamp(0.08, 0.92),
                    first: Box::new(f),
                    second: Box::new(s),
                }),
                (Some(only), None) | (None, Some(only)) => Some(only),
                (None, None) => None,
            }
        }
    }
}

fn extract_numeric_suffix(id: &str) -> u64 {
    id.rsplit('-')
        .next()
        .and_then(|part| part.parse::<u64>().ok())
        .unwrap_or(0)
}

fn max_id_in_layout(node: &LayoutNode) -> u64 {
    match node {
        LayoutNode::Pane { id, pane_id } => {
            extract_numeric_suffix(id).max(extract_numeric_suffix(pane_id))
        }
        LayoutNode::Split {
            id, first, second, ..
        } => extract_numeric_suffix(id)
            .max(max_id_in_layout(first))
            .max(max_id_in_layout(second)),
    }
}

fn max_numeric_id(workspaces: &[Workspace]) -> u64 {
    let mut max_id = 0u64;
    for ws in workspaces {
        max_id = max_id.max(extract_numeric_suffix(&ws.id));
        for pane_id in ws.panes.keys() {
            max_id = max_id.max(extract_numeric_suffix(pane_id));
        }
        if let Some(root) = ws.layout.as_ref() {
            max_id = max_id.max(max_id_in_layout(root));
        }
    }
    max_id
}

fn parse_leading_workspace_num(name: &str) -> Option<u64> {
    let (prefix, _) = name.split_once(':')?;
    prefix.trim().parse::<u64>().ok()
}

fn resize_nearest_ancestor_split(
    node: &mut LayoutNode,
    active_pane_id: &str,
    target_axis: SplitDirection,
    delta: f32,
) -> bool {
    match node {
        LayoutNode::Pane { .. } => false,
        LayoutNode::Split {
            direction,
            ratio,
            first,
            second,
            ..
        } => {
            let in_first = subtree_contains(first, active_pane_id);
            let in_second = !in_first && subtree_contains(second, active_pane_id);
            if !in_first && !in_second {
                return false;
            }
            let child_resized = if in_first {
                resize_nearest_ancestor_split(first, active_pane_id, target_axis, delta)
            } else {
                resize_nearest_ancestor_split(second, active_pane_id, target_axis, delta)
            };
            if child_resized {
                return true;
            }
            if *direction == target_axis {
                *ratio = (*ratio + delta).clamp(0.10, 0.90);
                return true;
            }
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_creation_and_targeted_pane_insertion_no_stale_closure() {
        let mut mgr = WorkspaceManager::new();
        let ws2 = mgr.create_workspace(Some("RustBackend"));
        assert_eq!(mgr.active_workspace_id, ws2);

        let p1 = mgr.insert_pane_into_workspace(
            Some(&ws2),
            "pty-1".into(),
            AgentType::Agy,
            "AGY".into(),
            None,
            None,
            "C:\\proj".into(),
            vec![],
            SplitDirection::Horizontal,
        );
        let p2 = mgr.insert_pane_into_workspace(
            Some(&ws2),
            "pty-2".into(),
            AgentType::Claude,
            "CLAUDE".into(),
            None,
            None,
            "C:\\proj".into(),
            vec![],
            SplitDirection::Vertical,
        );

        assert_ne!(p1, p2);
        assert_eq!(mgr.active().panes.len(), 2);
        assert_eq!(mgr.workspaces[0].panes.len(), 0);
    }

    #[test]
    fn delete_workspace_returns_session_ids_for_cleanup() {
        let mut mgr = WorkspaceManager::new();
        let ws2 = mgr.create_workspace(Some("Temp"));
        mgr.insert_pane_into_workspace(
            Some(&ws2),
            "pty-orphan-check".into(),
            AgentType::Agy,
            "AGY".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Horizontal,
        );
        let sids = mgr.delete_workspace(&ws2);
        assert_eq!(sids, vec!["pty-orphan-check".to_string()]);
    }

    #[test]
    fn split_swap_equalize_and_twenty_panes() {
        let mut mgr = WorkspaceManager::new();
        let mut ids = Vec::new();
        for i in 0..20 {
            let dir = if i % 2 == 0 {
                SplitDirection::Horizontal
            } else {
                SplitDirection::Vertical
            };
            let pid = mgr.insert_pane_into_workspace(
                None,
                format!("s{i}"),
                AgentType::Agy,
                format!("AGY-{i}"),
                None,
                None,
                ".".into(),
                vec![],
                dir,
            );
            ids.push(pid);
        }
        assert_eq!(collect_pane_ids(mgr.active().layout.as_ref()).len(), 20);
        mgr.equalize_splits();
        mgr.rotate_layout();

        let p0 = ids[0].clone();
        let p1 = ids[1].clone();
        mgr.move_pane(&p0, Some(&p1), SnapPosition::Swap);
        let removed_sid = mgr.remove_pane(&p0);
        assert_eq!(removed_sid.as_deref(), Some("s0"));
        assert_eq!(collect_pane_ids(mgr.active().layout.as_ref()).len(), 19);
    }

    #[test]
    fn floating_swap_preserves_target_pane_and_unmaximizes_on_focus() {
        let mut mgr = WorkspaceManager::new();
        let p1 = mgr.insert_pane_into_workspace(
            None,
            "s1".into(),
            AgentType::Agy,
            "P1".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Horizontal,
        );
        let p2 = mgr.insert_pane_into_workspace(
            None,
            "s2".into(),
            AgentType::Claude,
            "P2".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Horizontal,
        );

        mgr.toggle_floating(&p2);
        let orig_rect = mgr.active().panes[&p2].floating_rect;
        assert!(mgr.active().panes[&p2].is_floating);
        assert_eq!(collect_pane_ids(mgr.active().layout.as_ref()), vec![p1.clone()]);

        // C-2: Floating p2 dropped onto p1 with SnapPosition::Swap must swap p2 into grid and float p1
        mgr.move_pane(&p2, Some(&p1), SnapPosition::Swap);
        assert!(!mgr.active().panes[&p2].is_floating);
        assert!(mgr.active().panes[&p1].is_floating);
        assert_eq!(mgr.active().panes[&p1].floating_rect, orig_rect);
        assert_eq!(collect_pane_ids(mgr.active().layout.as_ref()), vec![p2.clone()]);
        assert_eq!(mgr.active().panes.len(), 2);

        // navigate_focus includes floating panes
        mgr.focus_pane(&p2);
        mgr.navigate_focus(true);
        assert_eq!(mgr.active().active_pane_id.as_deref(), Some(p1.as_str()));

        // H-2: focus_pane on sibling clears maximized state on previous maximized pane
        mgr.toggle_maximize(&p2);
        assert!(mgr.active().panes[&p2].is_maximized);
        mgr.focus_pane(&p1);
        assert!(!mgr.active().panes[&p2].is_maximized);
    }

    #[test]
    fn workspace_monotonic_names_and_adjacent_delete_fallback() {
        let mut mgr = WorkspaceManager::new();
        let ws2 = mgr.create_workspace(None);
        let ws3 = mgr.create_workspace(None);
        assert_eq!(mgr.workspaces[1].name, "2: Workspace");
        assert_eq!(mgr.workspaces[2].name, "3: Workspace");

        mgr.switch_workspace(&ws2);
        mgr.delete_workspace(&ws2);
        assert_eq!(mgr.active_workspace_id, ws3);

        let ws4 = mgr.create_workspace(None);
        assert_eq!(mgr.workspaces.last().unwrap().id, ws4);
        assert_eq!(mgr.workspaces.last().unwrap().name, "4: Workspace");
    }

    #[test]
    fn persisted_round_trip_marks_dormant_and_restores_monotonic_id_counter() {
        let mut mgr = WorkspaceManager::new();
        let ws2 = mgr.create_workspace(Some("2: Agents"));
        let p1 = mgr.insert_pane_into_workspace(
            Some(&ws2),
            "live-pty-1".into(),
            AgentType::Codex,
            "CODEX".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Horizontal,
        );
        let p2 = mgr.insert_pane_into_workspace(
            Some(&ws2),
            "live-pty-2".into(),
            AgentType::Gemini,
            "GEMINI".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Vertical,
        );
        let max_before = max_numeric_id(&mgr.workspaces);

        let mut persisted = mgr.to_persisted(WorkspaceMode::Board, 1_700_000_123);
        persisted.id_counter = 0; // simulate missing/low id_counter

        let mut restored = WorkspaceManager::from_persisted(persisted);
        assert_eq!(restored.active_workspace_id, ws2);
        assert!(restored.id_counter > max_before);

        for pane in restored.active().panes.values() {
            assert!(pane.session_id.is_empty());
            assert_eq!(
                pane.lifecycle,
                PaneLifecycle::Dormant {
                    last_exit: None,
                    snapshot_lines: Vec::new()
                }
            );
        }

        restored.mark_pane_live(&p1, "new-pty-1".into());
        assert_eq!(restored.active().panes[&p1].session_id, "new-pty-1");
        assert_eq!(restored.active().panes[&p1].lifecycle, PaneLifecycle::Live);
        assert!(restored.active().panes[&p2].session_id.is_empty());

        let new_pane = restored.insert_pane_into_workspace(
            Some(&ws2),
            "new-pty-3".into(),
            AgentType::Aider,
            "AIDER".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Horizontal,
        );
        assert!(extract_numeric_suffix(&new_pane) > max_before);
    }

    #[test]
    fn geometric_2d_navigation_swap_and_fallback_behavior() {
        let mut mgr = WorkspaceManager::new();
        // Build 3-pane L-shape: p1 on left, p2 top-right, p3 bottom-right
        let p1 = mgr.insert_pane_into_workspace(
            None,
            "s1".into(),
            AgentType::Agy,
            "P1".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Horizontal,
        );
        let p2 = mgr.insert_pane_into_workspace(
            None,
            "s2".into(),
            AgentType::Claude,
            "P2".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Horizontal,
        );
        let p3 = mgr.insert_pane_splitting_target(
            None,
            Some(&p2),
            "s3".into(),
            AgentType::Codex,
            "P3".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Vertical,
        );

        // Fallback works cleanly before last_pane_rects are populated
        mgr.focus_pane(&p1);
        assert_eq!(
            mgr.navigate_focus_dir(CardinalDir::Right),
            Some(p2.clone())
        );
        assert!(mgr.swap_active_dir(CardinalDir::Left));

        // Populate actual 2D rects: p1=[0..400, 0..600], p2=[405..800, 0..295], p3=[405..800, 300..600]
        mgr.last_pane_rects.insert(
            p1.clone(),
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(400.0, 600.0)),
        );
        mgr.last_pane_rects.insert(
            p2.clone(),
            egui::Rect::from_min_max(egui::pos2(405.0, 0.0), egui::pos2(800.0, 295.0)),
        );
        mgr.last_pane_rects.insert(
            p3.clone(),
            egui::Rect::from_min_max(egui::pos2(405.0, 300.0), egui::pos2(800.0, 600.0)),
        );

        mgr.focus_pane(&p2);
        assert_eq!(mgr.navigate_focus_dir(CardinalDir::Down), Some(p3.clone()));
        assert_eq!(mgr.navigate_focus_dir(CardinalDir::Down), None);
        assert_eq!(mgr.navigate_focus_dir(CardinalDir::Left), Some(p1.clone()));
        assert_eq!(mgr.navigate_focus_dir(CardinalDir::Left), None);

        // Geometric swap moves p1 to p2's slot when p1 swaps Right
        mgr.focus_pane(&p1);
        assert!(mgr.swap_active_dir(CardinalDir::Right));
        assert!(!mgr.swap_active_dir(CardinalDir::Right));
    }

    #[test]
    fn resize_active_split_walks_matching_axis_and_clamps() {
        let mut mgr = WorkspaceManager::new();
        let p1 = mgr.insert_pane_into_workspace(
            None,
            "s1".into(),
            AgentType::Agy,
            "P1".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Horizontal,
        );
        let p2 = mgr.insert_pane_into_workspace(
            None,
            "s2".into(),
            AgentType::Claude,
            "P2".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Horizontal,
        );
        let p3 = mgr.insert_pane_splitting_target(
            None,
            Some(&p2),
            "s3".into(),
            AgentType::Aider,
            "P3".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Vertical,
        );

        // Active is p3 (inside Vertical split under root Horizontal split)
        mgr.focus_pane(&p3);
        assert!(mgr.resize_active_split(CardinalDir::Down, 0.10));
        // Root Horizontal split is still reached when resizing along Horizontal axis!
        assert!(mgr.resize_active_split(CardinalDir::Right, 0.15));

        match mgr.active().layout.as_ref().unwrap() {
            LayoutNode::Split {
                ratio: root_r,
                second,
                ..
            } => {
                assert!((*root_r - 0.65).abs() < 1e-4, "got root_r={root_r}");
                match second.as_ref() {
                    LayoutNode::Split { ratio: inner_r, .. } => {
                        assert!((*inner_r - 0.60).abs() < 1e-4, "got inner_r={inner_r}");
                    }
                    _ => panic!("Expected nested vertical split"),
                }
            }
            _ => panic!("Expected root horizontal split"),
        }

        // Clamps to 0.10..=0.90
        mgr.focus_pane(&p1);
        assert!(mgr.resize_active_split(CardinalDir::Right, 0.80));
        if let LayoutNode::Split { ratio, .. } = mgr.active().layout.as_ref().unwrap() {
            assert!((*ratio - 0.90).abs() < 1e-4, "expected clamp 0.90, got {ratio}");
        }
        assert!(mgr.resize_active_split(CardinalDir::Left, 0.95));
        if let LayoutNode::Split { ratio, .. } = mgr.active().layout.as_ref().unwrap() {
            assert!((*ratio - 0.10).abs() < 1e-4, "expected clamp 0.10, got {ratio}");
        }
    }

    #[test]
    fn auto_naming_and_round_robin_colors_across_workspaces() {
        let mut mgr = WorkspaceManager::new();
        let p1 = mgr.insert_pane_into_workspace(
            None,
            "s1".into(),
            AgentType::Claude,
            "CLAUDE".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Horizontal,
        );
        let ws2 = mgr.create_workspace(Some("2: Second"));
        let p2 = mgr.insert_pane_into_workspace(
            Some(&ws2),
            "s2".into(),
            AgentType::Claude,
            "CLAUDE".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Horizontal,
        );
        let p3 = mgr.insert_pane_into_workspace(
            Some(&ws2),
            "s3".into(),
            AgentType::Agy,
            "AGY".into(),
            None,
            None,
            ".".into(),
            vec![],
            SplitDirection::Vertical,
        );

        let pane1 = &mgr.workspaces[0].panes[&p1];
        assert_eq!(pane1.custom_title.as_deref(), Some("Claude 1"));
        assert_eq!(pane1.role_alias.as_deref(), Some("@claude-1"));
        assert_eq!(pane1.color_idx, Some(0));

        let pane2 = &mgr.workspaces[1].panes[&p2];
        assert_eq!(pane2.custom_title.as_deref(), Some("Claude 2"));
        assert_eq!(pane2.role_alias.as_deref(), Some("@claude-2"));
        assert_eq!(pane2.color_idx, Some(1));

        let pane3 = &mgr.workspaces[1].panes[&p3];
        assert_eq!(pane3.custom_title.as_deref(), Some("AGY 1"));
        assert_eq!(pane3.role_alias.as_deref(), Some("@agy-1"));
        assert_eq!(pane3.color_idx, Some(2));

        // Cycle past CREW_PALETTE_LEN (8) to verify wrap-around
        let mut last_colors = Vec::new();
        for idx in 3..10 {
            let pid = mgr.insert_pane_into_workspace(
                Some(&ws2),
                format!("s-extra-{idx}"),
                AgentType::Codex,
                "CODEX".into(),
                None,
                None,
                ".".into(),
                vec![],
                SplitDirection::Horizontal,
            );
            last_colors.push(mgr.workspaces[1].panes[&pid].color_idx.unwrap());
        }
        assert_eq!(last_colors, vec![3, 4, 5, 6, 7, 0, 1]);
    }
}
