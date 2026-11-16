use std::collections::HashMap;

use crate::types::{
    AgentType, LayoutNode, PaneRect, PaneState, SnapPosition, SplitDirection, Workspace,
};

pub struct WorkspaceManager {
    pub workspaces: Vec<Workspace>,
    pub active_workspace_id: String,
    id_counter: u64,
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
            id_counter: 1,
        }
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
        let num = self.workspaces.len() + 1;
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
        ws_id
    }

    pub fn switch_workspace(&mut self, ws_id: &str) {
        if self.workspaces.iter().any(|w| w.id == ws_id) {
            self.active_workspace_id = ws_id.to_string();
        }
    }

    pub fn switch_by_index(&mut self, zero_based: usize) {
        if let Some(ws) = self.workspaces.get(zero_based) {
            self.active_workspace_id = ws.id.clone();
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
            self.active_workspace_id = self.workspaces[0].id.clone();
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
                    .and_then(|tid| ws.panes.get(tid))
                    .map(|p| !p.is_floating)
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
        let ws = self.active_mut();
        let removed = ws.panes.remove(pane_id)?;
        ws.layout = ws.layout.take().and_then(|r| remove_pane_node(r, pane_id));

        if ws.active_pane_id.as_deref() == Some(pane_id) {
            let tiled_ids = collect_pane_ids(ws.layout.as_ref());
            ws.active_pane_id = tiled_ids
                .into_iter()
                .next()
                .or_else(|| ws.panes.keys().next().cloned());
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
            if let Some(p) = ws.panes.get_mut(pane_id) {
                if p.is_floating {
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
        let ids = collect_pane_ids(ws.layout.as_ref());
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
        ws.active_pane_id = Some(ids[idx].clone());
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
        if let Some(p) = ws.panes.get_mut(source_id) {
            p.is_floating = false;
            p.is_maximized = false;
        }

        if pos == SnapPosition::Swap {
            if let (Some(tid), Some(root)) = (target_id, ws.layout.as_mut()) {
                swap_panes(root, source_id, tid);
                ws.active_pane_id = Some(source_id.to_string());
            }
            return;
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
                } else if let Some(tid) = target_id {
                    insert_relative(tree, tid, split_id, source_leaf, pos)
                } else {
                    tree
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
            } else {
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
            } else {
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
}
