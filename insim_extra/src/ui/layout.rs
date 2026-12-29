// XXX: this is separated for compile times. Keeping Taffy layout and button
// diffing out of generic `Canvas<M>` lets rustc compile it once in
// `insim_extra` instead of monomorphizing it per message type in downstream
// crates.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

use insim::{
    identifiers::{ClickId, ConnectionId, RequestId},
    insim::{Bfn, BfnType, Btn, BtnInst, BtnStyle, BtnStyleFlags},
};

use super::{canvas::CanvasDiff, id_pool::ClickIdPool};

#[derive(Debug, Clone, Copy)]
pub(super) struct ButtonState {
    pub(super) click_id: ClickId,
    pub(super) rendered_hash: u64,
    pub(super) clickable: bool,
}

/// Single-frame layout and diff pass for a [`Canvas`](super::Canvas).
pub(super) struct LayoutPass {
    ucid: ConnectionId,
    new_buttons: HashMap<u64, ButtonState>,
    pool: ClickIdPool,
    tree: taffy::TaffyTree,
    node_map: Vec<(taffy::NodeId, u64, Btn)>,
}

impl LayoutPass {
    pub(super) fn new(ucid: ConnectionId, shared: &ClickIdPool) -> Self {
        Self {
            ucid,
            new_buttons: HashMap::new(),
            pool: shared.clone(),
            tree: taffy::TaffyTree::new(),
            node_map: Vec::new(),
        }
    }

    pub(super) fn node_map_len(&self) -> usize {
        self.node_map.len()
    }

    /// Lease a container background's click id before visiting children:
    /// LFS draws buttons in ascending ClickId order, so a parent background
    /// must have a lower ClickId than its descendants.
    pub(super) fn begin_container_bg(
        &mut self,
        parent_hash: u64,
        visible: bool,
        prev_buttons: &HashMap<u64, ButtonState>,
    ) -> Option<(u64, ClickId)> {
        if !visible {
            return None;
        }
        let stable_hash = stable_hash_with_tag(parent_hash, "container");
        let click_id = self.allocate_click_id(stable_hash, prev_buttons)?;
        let _ = self.new_buttons.insert(
            stable_hash,
            ButtonState {
                click_id,
                rendered_hash: 0,
                clickable: false,
            },
        );
        Some((stable_hash, click_id))
    }

    pub(super) fn finish_container(
        &mut self,
        style: Option<Box<taffy::Style>>,
        child_ids: &[taffy::NodeId],
        bg_alloc: Option<(u64, ClickId)>,
        mut bstyle: BtnStyle,
        inst: BtnInst,
        node_map_start: usize,
    ) -> Option<taffy::NodeId> {
        let style = style.map(|s| *s).unwrap_or_default();
        let node_id = match self.tree.new_with_children(style, child_ids) {
            Ok(id) => id,
            Err(e) => {
                self.node_map.truncate(node_map_start);
                tracing::warn!("Could not add container to taffy layout: {e}");
                return None;
            },
        };

        if let Some((stable_hash, click_id)) = bg_alloc {
            bstyle.flags.set(BtnStyleFlags::CLICK, false);
            self.node_map.insert(
                node_map_start,
                (
                    node_id,
                    stable_hash,
                    Btn {
                        text: String::new(),
                        ucid: self.ucid,
                        reqi: RequestId(click_id.0),
                        clickid: click_id,
                        inst,
                        bstyle,
                        ..Default::default()
                    },
                ),
            );
        }

        Some(node_id)
    }

    pub(super) fn add_background_leaf(
        &mut self,
        parent_hash: u64,
        style: Option<Box<taffy::Style>>,
        mut bstyle: BtnStyle,
        inst: BtnInst,
        prev_buttons: &HashMap<u64, ButtonState>,
    ) -> Option<taffy::NodeId> {
        let style = style.map(|s| *s).unwrap_or_default();
        let node_id = self
            .tree
            .new_leaf(style)
            .map_err(|e| {
                tracing::warn!("Could not add container background to taffy layout: {e}");
            })
            .ok()?;

        let stable_hash = stable_hash_with_tag(parent_hash, "container");
        if let Some(click_id) = self.allocate_click_id(stable_hash, prev_buttons) {
            let _ = self.new_buttons.insert(
                stable_hash,
                ButtonState {
                    click_id,
                    rendered_hash: 0,
                    clickable: false,
                },
            );

            bstyle.flags.set(BtnStyleFlags::CLICK, false);
            self.node_map.push((
                node_id,
                stable_hash,
                Btn {
                    text: String::new(),
                    ucid: self.ucid,
                    reqi: RequestId(click_id.0),
                    clickid: click_id,
                    inst,
                    bstyle,
                    ..Default::default()
                },
            ));
        }

        Some(node_id)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn add_button(
        &mut self,
        parent_hash: u64,
        key: Option<&str>,
        style: Option<Box<taffy::Style>>,
        text: String,
        bstyle: BtnStyle,
        inst: BtnInst,
        typein_limit: Option<u8>,
        prev_buttons: &HashMap<u64, ButtonState>,
    ) -> Option<(taffy::NodeId, ClickId)> {
        let mut hasher = DefaultHasher::new();
        parent_hash.hash(&mut hasher);

        if let Some(k) = key {
            // Keyed: identity ignores position, so the button keeps its
            // click id when it moves in a list.
            k.hash(&mut hasher);
        } else {
            // Unkeyed: identity is position alone (parent_hash includes the
            // sibling index), so it survives text changes.
            "btn".hash(&mut hasher);
        }

        let stable_hash = hasher.finish();
        let click_id = self.allocate_click_id(stable_hash, prev_buttons)?;

        // rendered_hash is filled in after layout.
        let _ = self.new_buttons.insert(
            stable_hash,
            ButtonState {
                click_id,
                rendered_hash: 0,
                clickable: false,
            },
        );

        let style = style.map(|s| *s).unwrap_or_default();
        let node_id = self
            .tree
            .new_leaf(style)
            .map_err(|e| {
                tracing::warn!("Could not add button to taffy layout: {e}");
            })
            .ok()?;

        self.node_map.push((
            node_id,
            stable_hash,
            Btn {
                text,
                ucid: self.ucid,
                reqi: RequestId(click_id.0),
                clickid: click_id,
                inst,
                typein: typein_limit,
                bstyle,
                ..Default::default()
            },
        ));

        Some((node_id, click_id))
    }

    /// Compute layout, resolve screen positions, and diff against `buttons`.
    /// Returns `Err(())` if layout fails, leaving `buttons` and `shared` untouched.
    pub(super) fn finish(
        mut self,
        root_id: Option<taffy::NodeId>,
        buttons: &mut HashMap<u64, ButtonState>,
        shared: &mut ClickIdPool,
    ) -> Result<Option<CanvasDiff>, ()> {
        if let Some(root_id) = root_id
            && let Err(e) = self
                .tree
                .compute_layout(root_id, taffy::Size::length(200.0_f32))
        {
            tracing::error!("Failed to compute UI layout: {e}");
            return Err(());
        }

        let positions = match root_id
            .map(|root| screen_positions(&self.tree, root))
            .transpose()
        {
            Ok(positions) => positions.unwrap_or_default(),
            Err(e) => {
                tracing::error!("Failed to resolve UI screen positions: {e}");
                return Err(());
            },
        };

        // Ids drawn last frame but not this one.
        let dead_ids: Vec<ClickId> = buttons
            .iter()
            .filter(|(hash, _)| !self.new_buttons.contains_key(hash))
            .map(|(_, state)| state.click_id)
            .collect();

        if !dead_ids.is_empty() {
            self.pool.release(&dead_ids);
        }

        let mut updates = Vec::new();
        let mut transition_removals = Vec::new();

        for (nodeid, stable_hash, mut btn) in self.node_map {
            let (x, y) = match positions.get(&nodeid).copied() {
                Some(position) => position,
                None => {
                    tracing::warn!("Failed to resolve absolute UI position for button");
                    continue;
                },
            };
            let layout = match self.tree.layout(nodeid) {
                Ok(layout) => layout,
                Err(e) => {
                    tracing::warn!("Failed to resolve UI layout for button: {e}");
                    continue;
                },
            };

            btn.l = x as u8;
            btn.t = y as u8;
            btn.w = layout.size.width as u8;
            btn.h = layout.size.height as u8;

            // Only what LFS draws; unchanged buttons aren't resent.
            let mut hasher = DefaultHasher::new();
            btn.text.hash(&mut hasher);
            btn.l.hash(&mut hasher);
            btn.t.hash(&mut hasher);
            btn.w.hash(&mut hasher);
            btn.h.hash(&mut hasher);
            btn.bstyle.hash(&mut hasher);
            btn.inst.hash(&mut hasher);
            let rendered_hash = hasher.finish();

            let prev_state = buttons.get(&stable_hash);

            // LFS quirk: turning a clickable button non-clickable can leave the cursor
            // as a pointer unless we delete the click id first.
            let is_clickable = btn.bstyle.flags.contains(BtnStyleFlags::CLICK);
            if prev_state.is_some_and(|state| state.clickable && !is_clickable) {
                transition_removals.push(Bfn {
                    ucid: self.ucid,
                    subt: BfnType::DelBtn,
                    clickid: btn.clickid,
                    ..Default::default()
                });
            }

            if prev_state.map(|s| s.rendered_hash) != Some(rendered_hash) {
                updates.push(btn);
            }

            if let Some(state) = self.new_buttons.get_mut(&stable_hash) {
                state.rendered_hash = rendered_hash;
                state.clickable = is_clickable;
            }
        }

        let mut removals = transition_removals;
        removals.extend(dead_ids.into_iter().map(|clickid| Bfn {
            ucid: self.ucid,
            subt: BfnType::DelBtn,
            clickid,
            ..Default::default()
        }));

        *buttons = self.new_buttons;
        *shared = self.pool;

        if updates.is_empty() && removals.is_empty() {
            Ok(None)
        } else {
            Ok(Some(CanvasDiff {
                update: updates,
                remove: removals,
            }))
        }
    }

    fn allocate_click_id(
        &mut self,
        stable_hash: u64,
        prev_buttons: &HashMap<u64, ButtonState>,
    ) -> Option<ClickId> {
        if let Some(state) = prev_buttons.get(&stable_hash) {
            Some(state.click_id)
        } else if let Some(state) = self.new_buttons.get(&stable_hash) {
            Some(state.click_id)
        } else {
            self.pool.lease().or_else(|| {
                tracing::warn!(
                    "UI click-id pool exhausted for UCID {}, skipping button",
                    self.ucid
                );
                None
            })
        }
    }
}

pub(super) fn child_hash(parent_hash: u64, idx: usize) -> u64 {
    let mut hasher = DefaultHasher::new();
    parent_hash.hash(&mut hasher);
    idx.hash(&mut hasher);
    hasher.finish()
}

fn stable_hash_with_tag(parent_hash: u64, tag: &'static str) -> u64 {
    let mut hasher = DefaultHasher::new();
    parent_hash.hash(&mut hasher);
    tag.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn clear_buttons(buttons: &mut HashMap<u64, ButtonState>, shared: &mut ClickIdPool) {
    let ids: Vec<ClickId> = buttons.values().map(|state| state.click_id).collect();
    shared.release(&ids);
    buttons.clear();
}

// Mirrors Taffy's rounding pass: hoisted boxes sit relative to their containing
// block, not their tree parent.
fn screen_positions(
    tree: &taffy::TaffyTree,
    root: taffy::NodeId,
) -> Result<HashMap<taffy::NodeId, (f32, f32)>, taffy::TaffyError> {
    let mut positions = HashMap::with_capacity(tree.total_node_count());
    let mut pending = vec![(root, (0.0, 0.0))];
    while let Some((node, (parent_x, parent_y))) = pending.pop() {
        let location = tree.layout(node)?.location;
        let position = (parent_x + location.x, parent_y + location.y);
        let _ = positions.insert(node, position);
        for child in tree.children(node)? {
            let style = tree.style(child)?;
            if !style.position.is_out_of_flow() || style.display == taffy::Display::None {
                pending.push((child, position));
            }
        }
        for &child in tree.hoisted_children(node)? {
            pending.push((child, position));
        }
    }
    Ok(positions)
}
