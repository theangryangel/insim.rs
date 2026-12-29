use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

use insim::{
    Packet,
    identifiers::{ClickId, ConnectionId, RequestId},
    insim::{Bfn, BfnType, Btn, BtnInst, BtnStyleFlags},
};

use super::{
    Action, Node,
    id_pool::ClickIdPool,
    node::{NodeKind, TypeInMapper},
};

#[derive(Debug, Default)]
pub struct CanvasDiff {
    pub update: Vec<Btn>,
    pub remove: Vec<Bfn>,
}

impl CanvasDiff {
    #[must_use]
    pub fn merge(self) -> Vec<Packet> {
        self.remove
            .into_iter()
            .map(Packet::from)
            .chain(self.update.into_iter().map(Packet::from))
            .collect()
    }
}

#[derive(Debug, Clone, Copy)]
struct ButtonState {
    click_id: ClickId,
    rendered_hash: u64,
    clickable: bool,
}

#[derive(Clone)]
struct ButtonBinding<Msg> {
    click: Option<Action<Msg>>,
    typein: Option<TypeInMapper<Action<Msg>>>,
}

#[allow(missing_debug_implementations)]
pub struct Canvas<M: Clone + 'static> {
    ucid: ConnectionId,
    pool: ClickIdPool,
    // Stable hash -> click id and last rendered hash.
    buttons: HashMap<u64, ButtonState>,
    click_map: HashMap<ClickId, ButtonBinding<M>>,
}

impl<M: Clone + 'static> std::fmt::Debug for Canvas<M> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Canvas")
            .field("ucid", &self.ucid)
            .field("buttons", &self.buttons.len())
            .field("click_map", &self.click_map.len())
            .finish_non_exhaustive()
    }
}

impl<M: Clone + 'static> Canvas<M> {
    pub fn new(ucid: ConnectionId) -> Self {
        Self {
            ucid,
            pool: ClickIdPool::new(),
            buttons: Default::default(),
            click_map: Default::default(),
        }
    }

    /// Diff `root` against what was last drawn, leasing click ids from this
    /// canvas's own pool.
    pub fn reconcile(&mut self, root: Node<M>) -> Option<CanvasDiff> {
        let mut pool = std::mem::replace(&mut self.pool, ClickIdPool::new());
        let diff = self.reconcile_in(root, &mut pool);
        self.pool = pool;
        diff
    }

    /// Diff `root` against what was last drawn, leasing click ids from `shared`.
    /// Share one pool between every canvas on a connection so their click ids
    /// never collide. The pool is untouched if layout fails.
    pub fn reconcile_in(&mut self, root: Node<M>, shared: &mut ClickIdPool) -> Option<CanvasDiff> {
        let mut click_map = HashMap::new();
        let mut new_buttons = HashMap::new();
        let mut pool = shared.clone();

        let mut tree = taffy::TaffyTree::new();
        let mut node_map = Vec::new();

        let root_id = Self::visit(
            root,
            0,
            false,
            self.ucid,
            &self.buttons,
            &mut pool,
            &mut new_buttons,
            &mut tree,
            &mut node_map,
            &mut click_map,
        );

        if let Some(root_id) = root_id
            && let Err(e) = tree.compute_layout(root_id, taffy::Size::length(200.0_f32))
        {
            tracing::error!("Failed to compute UI layout: {e}");
            return None;
        }

        let positions = match root_id
            .map(|root| screen_positions(&tree, root))
            .transpose()
        {
            Ok(positions) => positions.unwrap_or_default(),
            Err(e) => {
                tracing::error!("Failed to resolve UI screen positions: {e}");
                return None;
            },
        };

        // Ids drawn last frame but not this one.
        let dead_ids: Vec<ClickId> = self
            .buttons
            .iter()
            .filter(|(hash, _)| !new_buttons.contains_key(hash))
            .map(|(_, state)| state.click_id)
            .collect();

        if !dead_ids.is_empty() {
            pool.release(&dead_ids);
        }

        self.click_map = click_map;

        let mut updates = Vec::new();
        let mut transition_removals = Vec::new();

        for (nodeid, stable_hash, mut btn) in node_map {
            let (x, y) = match positions.get(&nodeid).copied() {
                Some(position) => position,
                None => {
                    tracing::warn!("Failed to resolve absolute UI position for button");
                    continue;
                },
            };
            let layout = match tree.layout(nodeid) {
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

            let prev_state = self.buttons.get(&stable_hash);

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

            if let Some(state) = new_buttons.get_mut(&stable_hash) {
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

        self.buttons = new_buttons;
        *shared = pool;

        if updates.is_empty() && removals.is_empty() {
            None
        } else {
            Some(CanvasDiff {
                update: updates,
                remove: removals,
            })
        }
    }

    fn child_hash(parent_hash: u64, idx: usize) -> u64 {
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

    fn allocate_click_id(
        stable_hash: u64,
        ucid: ConnectionId,
        buttons: &HashMap<u64, ButtonState>,
        new_buttons: &HashMap<u64, ButtonState>,
        pool: &mut ClickIdPool,
    ) -> Option<ClickId> {
        if let Some(state) = buttons.get(&stable_hash) {
            Some(state.click_id)
        } else if let Some(state) = new_buttons.get(&stable_hash) {
            Some(state.click_id)
        } else {
            pool.lease().or_else(|| {
                tracing::warn!(
                    "UI click-id pool exhausted for UCID {}, skipping button",
                    ucid
                );
                None
            })
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn visit(
        node: Node<M>,
        parent_hash: u64,
        inherited_always_on: bool,
        ucid: ConnectionId,
        buttons: &HashMap<u64, ButtonState>,
        pool: &mut ClickIdPool,
        new_buttons: &mut HashMap<u64, ButtonState>,
        tree: &mut taffy::TaffyTree,
        node_map: &mut Vec<(taffy::NodeId, u64, Btn)>,
        click_map: &mut HashMap<ClickId, ButtonBinding<M>>,
    ) -> Option<taffy::NodeId> {
        let always_on = inherited_always_on || node.always_on;
        let inst = if always_on {
            BtnInst::ALWAYSON
        } else {
            BtnInst::empty()
        };

        match node.kind {
            NodeKind::Container {
                children,
                visible,
                mut bstyle,
            } => match children {
                Some(children) => {
                    // Lease the background's click id before visiting children:
                    // LFS draws buttons in ascending ClickId order, so a parent
                    // background must have a lower ClickId than its descendants.
                    let bg_alloc = if visible {
                        let stable_hash = Self::stable_hash_with_tag(parent_hash, "container");
                        Self::allocate_click_id(stable_hash, ucid, buttons, new_buttons, pool).map(
                            |click_id| {
                                let _ = new_buttons.insert(
                                    stable_hash,
                                    ButtonState {
                                        click_id,
                                        rendered_hash: 0,
                                        clickable: false,
                                    },
                                );
                                (stable_hash, click_id)
                            },
                        )
                    } else {
                        None
                    };

                    let mut subtree_node_map = Vec::new();
                    let child_ids: Vec<taffy::NodeId> = children
                        .into_iter()
                        .enumerate()
                        .filter_map(|(idx, child)| {
                            let my_hash = match &child.kind {
                                NodeKind::Button { key: Some(_), .. } => parent_hash,
                                _ => Self::child_hash(parent_hash, idx),
                            };

                            Self::visit(
                                child,
                                my_hash,
                                always_on,
                                ucid,
                                buttons,
                                pool,
                                new_buttons,
                                tree,
                                &mut subtree_node_map,
                                click_map,
                            )
                        })
                        .collect();

                    let node_id = tree
                        .new_with_children(node.style.unwrap_or_default(), &child_ids)
                        .map_err(|e| {
                            tracing::warn!("Could not add container to taffy layout: {e}");
                        })
                        .ok()?;

                    if let Some((stable_hash, click_id)) = bg_alloc {
                        bstyle.flags.set(BtnStyleFlags::CLICK, false);
                        node_map.push((
                            node_id,
                            stable_hash,
                            Btn {
                                text: String::new(),
                                ucid,
                                reqi: RequestId(click_id.0),
                                clickid: click_id,
                                inst,
                                bstyle,
                                ..Default::default()
                            },
                        ));
                    }

                    node_map.extend(subtree_node_map);

                    Some(node_id)
                },

                None if visible => {
                    let node_id = tree
                        .new_leaf(node.style.unwrap_or_default())
                        .map_err(|e| {
                            tracing::warn!(
                                "Could not add container background to taffy layout: {e}"
                            );
                        })
                        .ok()?;

                    let stable_hash = Self::stable_hash_with_tag(parent_hash, "container");
                    if let Some(click_id) =
                        Self::allocate_click_id(stable_hash, ucid, buttons, new_buttons, pool)
                    {
                        let _ = new_buttons.insert(
                            stable_hash,
                            ButtonState {
                                click_id,
                                rendered_hash: 0,
                                clickable: false,
                            },
                        );

                        bstyle.flags.set(BtnStyleFlags::CLICK, false);
                        node_map.push((
                            node_id,
                            stable_hash,
                            Btn {
                                text: String::new(),
                                ucid,
                                reqi: RequestId(click_id.0),
                                clickid: click_id,
                                inst,
                                bstyle,
                                ..Default::default()
                            },
                        ));
                    }

                    Some(node_id)
                },

                None => None,
            },

            NodeKind::Button {
                text,
                msg,
                key,
                bstyle,
                typein,
            } => {
                let mut hasher = DefaultHasher::new();
                parent_hash.hash(&mut hasher);

                if let Some(ref k) = key {
                    // Keyed: identity ignores position, so the button keeps its
                    // click id when it moves in a list.
                    k.hash(&mut hasher);
                } else {
                    // Unkeyed: identity is position alone (parent_hash includes the
                    // sibling index), so it survives text changes.
                    "btn".hash(&mut hasher);
                }

                let stable_hash = hasher.finish();

                let click_id =
                    Self::allocate_click_id(stable_hash, ucid, buttons, new_buttons, pool)?;

                // rendered_hash is filled in after layout.
                let _ = new_buttons.insert(
                    stable_hash,
                    ButtonState {
                        click_id,
                        rendered_hash: 0,
                        clickable: false,
                    },
                );

                let typein_limit = typein.as_ref().map(|(limit, _)| *limit);
                let typein_mapper = typein.map(|(_, mapper)| mapper);

                if msg.is_some() || typein_mapper.is_some() {
                    let _ = click_map.insert(
                        click_id,
                        ButtonBinding {
                            click: msg,
                            typein: typein_mapper,
                        },
                    );
                }

                let node_id = tree
                    .new_leaf(node.style.unwrap_or_default())
                    .map_err(|e| {
                        tracing::warn!("Could not add button to taffy layout: {e}");
                    })
                    .ok()?;
                node_map.push((
                    node_id,
                    stable_hash,
                    Btn {
                        text,
                        ucid,
                        reqi: RequestId(click_id.0),
                        clickid: click_id,
                        inst,
                        typein: typein_limit,
                        bstyle,
                        ..Default::default()
                    },
                ));

                Some(node_id)
            },
            NodeKind::Empty => None,
        }
    }

    /// Forget every button, as after the user clears them, returning their click
    /// ids to this canvas's own pool.
    pub fn clear(&mut self) {
        let mut pool = std::mem::replace(&mut self.pool, ClickIdPool::new());
        self.clear_in(&mut pool);
        self.pool = pool;
    }

    /// Forget every button, returning only this canvas's click ids to `shared`.
    pub fn clear_in(&mut self, shared: &mut ClickIdPool) {
        let ids: Vec<ClickId> = self.buttons.values().map(|state| state.click_id).collect();
        shared.release(&ids);
        self.buttons.clear();
        self.click_map.clear();
    }

    /// What clicking `clickid` does, if it is one of this canvas's buttons.
    pub fn translate_clickid(&self, clickid: &ClickId) -> Option<Action<M>> {
        self.click_map
            .get(clickid)
            .and_then(|binding| binding.click.clone())
    }

    /// What typing `text` into `clickid` does, if it is one of this canvas's buttons.
    pub fn translate_typein_clickid(&self, clickid: &ClickId, text: String) -> Option<Action<M>> {
        self.click_map
            .get(clickid)
            .and_then(|binding| binding.typein.as_ref())
            .map(|mapper| mapper(text))
    }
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

#[cfg(test)]
mod tests {
    use insim::insim::{BtnStyle, BtnStyleFlags};

    use super::*;

    #[allow(dead_code)]
    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        Click,
        TypeIn(String),
    }

    #[cfg(any(feature = "ui-block", feature = "ui-flexbox", feature = "ui-grid"))]
    fn label(text: &str) -> Node<TestMsg> {
        Node::text(text, BtnStyle::default()).w(10).h(10u8)
    }

    #[cfg(any(feature = "ui-block", feature = "ui-flexbox", feature = "ui-grid"))]
    fn button_position(diff: &CanvasDiff, text: &str) -> (u8, u8) {
        let btn = diff.update.iter().find(|btn| btn.text == text).unwrap();
        (btn.l, btn.t)
    }

    #[test]
    #[cfg(feature = "ui-flexbox")]
    fn static_ignores_insets_and_relative_preserves_flow() {
        let mut canvas = Canvas::<TestMsg>::new(ConnectionId(1));
        let root = Node::container().flex_col().with_children([
            label("static").position_static().left(30).top(40u8),
            label("relative").position_relative().left(5i16).top(6.0f32),
            label("following"),
        ]);
        let diff = canvas.reconcile(root).unwrap();
        assert_eq!(button_position(&diff, "static"), (0, 0));
        assert_eq!(button_position(&diff, "relative"), (5, 16));
        assert_eq!(button_position(&diff, "following"), (0, 20));
    }

    #[test]
    #[cfg(any(feature = "ui-block", feature = "ui-flexbox", feature = "ui-grid"))]
    fn absolute_uses_containing_block_and_fixed_uses_viewport() {
        let mut canvas = Canvas::<TestMsg>::new(ConnectionId(1));
        let root = Node::container()
            .position_relative()
            .left(20.0)
            .top(30.0)
            .w(100.0)
            .h(100.0)
            .with_child(
                Node::container().p(15.0).with_children([
                    Node::container()
                        .position_absolute()
                        .left(7.0)
                        .top(9.0)
                        .w(20.0)
                        .h(20.0)
                        .p(2.0)
                        .with_child(label("absolute child")),
                    label("fixed").position_fixed().right(5.0).bottom(6.0),
                ]),
            );
        let diff = canvas.reconcile(root.clone()).unwrap();
        assert_eq!(button_position(&diff, "absolute child"), (29, 41));
        assert_eq!(button_position(&diff, "fixed"), (185, 184));
        assert!(canvas.reconcile(root).is_none());
    }

    #[test]
    #[cfg(any(feature = "ui-block", feature = "ui-flexbox", feature = "ui-grid"))]
    fn absolute_without_positioned_ancestor_uses_viewport() {
        let mut canvas = Canvas::<TestMsg>::new(ConnectionId(1));
        let root = Node::container().m(20.0).w(100.0).h(100.0).with_child(
            Node::container().p(15.0).with_children([
                label("absolute").position_absolute().right(5.0).bottom(6.0),
                Node::container()
                    .position_fixed()
                    .left(7.0)
                    .top(9.0)
                    .w(20.0)
                    .h(20.0)
                    .p(2.0)
                    .with_child(label("fixed child")),
            ]),
        );
        let diff = canvas.reconcile(root).unwrap();
        assert_eq!(button_position(&diff, "absolute"), (185, 184));
        assert_eq!(button_position(&diff, "fixed child"), (9, 11));
    }

    #[test]
    #[cfg(feature = "ui-flexbox")]
    fn out_of_flow_auto_insets_use_flex_static_alignment_without_taking_space() {
        let mut canvas = Canvas::<TestMsg>::new(ConnectionId(1));
        let root = Node::container().flex_col().p(5.0).with_children([
            label("first"),
            label("absolute")
                .position_absolute()
                .left(50.0)
                .left_auto()
                .top(50.0)
                .top_auto()
                .right(50.0)
                .right_auto()
                .bottom(50.0)
                .bottom_auto(),
            label("following"),
        ]);
        let diff = canvas.reconcile(root).unwrap();
        // Flex static alignment treats the out-of-flow box as the only item.
        assert_eq!(button_position(&diff, "absolute"), (5, 5));
        assert_eq!(button_position(&diff, "following"), (5, 15));
    }

    #[test]
    #[cfg(any(feature = "ui-block", feature = "ui-flexbox", feature = "ui-grid"))]
    fn fractional_offsets_accumulate_through_hoisted_containers() {
        let mut canvas = Canvas::<TestMsg>::new(ConnectionId(1));
        let root = Node::container()
            .position_relative()
            .left(0.4)
            .top(0.4)
            .with_child(
                Node::container().p(10.0).with_child(
                    Node::container()
                        .position_absolute()
                        .left(0.4)
                        .top(0.4)
                        .w(20.0)
                        .h(20.0)
                        .p(0.4)
                        .with_child(label("nested")),
                ),
            );
        let diff = canvas.reconcile(root).unwrap();
        assert_eq!(button_position(&diff, "nested"), (1, 1));
    }

    #[test]
    #[cfg(all(feature = "ui-block", feature = "ui-flexbox"))]
    fn flex_direction_helpers_enable_flex_and_gaps_use_physical_axes() {
        for (root, expected) in [
            (Node::container().block().flex_row(), (23, 0)),
            (Node::container().block().flex_col(), (0, 17)),
            (Node::container().block().flex_row_reverse(), (67, 0)),
            (Node::container().block().flex_col_reverse(), (0, 73)),
        ] {
            let root = root
                .w(100.0)
                .h(100.0)
                .gap(2u8)
                .gap_x(13)
                .gap_y(7.0f64)
                .with_children([label("first"), label("second")]);
            let diff = Canvas::<TestMsg>::new(ConnectionId(1))
                .reconcile(root)
                .unwrap();
            assert_eq!(button_position(&diff, "second"), expected);
        }
    }

    #[test]
    #[cfg(any(feature = "ui-block", feature = "ui-flexbox", feature = "ui-grid"))]
    fn inset_helpers_stretch_fixed_overlay_against_viewport() {
        let root = Node::container().w(50.0).h(50.0).with_child(
            Node::background(BtnStyle::default())
                .position_fixed()
                .inset(5)
                .inset_x(10u16)
                .inset_y(15.0f64),
        );
        let diff = Canvas::<TestMsg>::new(ConnectionId(1))
            .reconcile(root)
            .unwrap();
        let btn = &diff.update[0];
        assert_eq!((btn.l, btn.t, btn.w, btn.h), (10, 15, 180, 170));
    }

    #[test]
    #[cfg(feature = "ui-block")]
    fn fit_content_shrinks_block_while_size_auto_fills_available_width() {
        for (fit, expected_width) in [(true, 10), (false, 100)] {
            let background = Node::background(BtnStyle::default())
                .block()
                .w(80.0)
                .h(80.0)
                .with_child(label("child"));
            let background = if fit {
                background.fit_content()
            } else {
                background.size_auto()
            };
            let root = Node::container().block().w(100.0).with_child(background);
            let diff = Canvas::<TestMsg>::new(ConnectionId(1))
                .reconcile(root)
                .unwrap();
            let btn = &diff.update[0];
            assert_eq!((btn.w, btn.h), (expected_width, 10));
        }
    }

    #[test]
    #[cfg(feature = "ui-block")]
    fn percentage_sizes_respect_minimum_and_maximum_dimensions() {
        let root = Node::container().block().size(100, 80).with_children([
            label("percent").w_percent(50).h_percent(25),
            label("min").w_percent(10).h_percent(10).min_w(20).min_h(15),
            label("max")
                .w_percent(100)
                .h_percent(100)
                .max_w(30)
                .max_h(20),
        ]);
        let diff = Canvas::<TestMsg>::new(ConnectionId(1))
            .reconcile(root)
            .unwrap();
        for (text, expected) in [("percent", (50, 20)), ("min", (20, 15)), ("max", (30, 20))] {
            let btn = diff.update.iter().find(|btn| btn.text == text).unwrap();
            assert_eq!((btn.w, btn.h), expected);
        }
    }

    #[test]
    #[cfg(feature = "ui-flexbox")]
    fn self_auto_restores_container_stretch_alignment() {
        let root = Node::container()
            .flex_row()
            .size(100, 40)
            .items_stretch()
            .with_children([
                label("square").square(15u8),
                label("stretch").h_auto().self_start().self_auto(),
            ]);
        let diff = Canvas::<TestMsg>::new(ConnectionId(1))
            .reconcile(root)
            .unwrap();
        let square = diff.update.iter().find(|btn| btn.text == "square").unwrap();
        let stretch = diff
            .update
            .iter()
            .find(|btn| btn.text == "stretch")
            .unwrap();
        assert_eq!((square.w, square.h), (15, 15));
        assert_eq!((stretch.w, stretch.h), (10, 40));
    }

    #[test]
    fn diff_merge_sends_deletes_before_updates() {
        assert!(CanvasDiff::default().merge().is_empty());

        let ucid = ConnectionId(1);
        let packets = CanvasDiff {
            update: vec![Btn {
                ucid,
                clickid: ClickId(1),
                text: "test".into(),
                ..Default::default()
            }],
            remove: vec![Bfn {
                ucid,
                subt: BfnType::DelBtn,
                clickid: ClickId(2),
                ..Default::default()
            }],
        }
        .merge();
        assert!(matches!(packets[..], [Packet::Bfn(_), Packet::Btn(_)]));
    }

    #[test]
    fn reconcile_lifecycle_add_noop_update_remove() {
        let mut canvas = Canvas::<TestMsg>::new(ConnectionId(1));

        // Empty and invisible containers emit nothing.
        assert!(canvas.reconcile(Node::empty()).is_none());
        assert!(canvas.reconcile(Node::container()).is_none());

        let tree = |label: &str| {
            Node::container()
                .w(200.0)
                .h(100.0)
                .with_child(Node::text(label, BtnStyle::default()).w(50.0).h(10.0))
        };

        // First render adds the button; identical render is a no-op.
        let added = canvas.reconcile(tree("Hello")).unwrap();
        assert_eq!(added.update.len(), 1);
        assert_eq!(added.update[0].text, "Hello");
        assert!(added.remove.is_empty());
        assert!(canvas.reconcile(tree("Hello")).is_none());

        // Text change updates in place.
        let updated = canvas.reconcile(tree("World")).unwrap();
        assert_eq!(updated.update.len(), 1);
        assert_eq!(updated.update[0].text, "World");
        assert!(updated.remove.is_empty());

        // Removing the child emits a delete.
        let removed = canvas
            .reconcile(Node::container().w(200.0).h(100.0))
            .unwrap();
        assert!(removed.update.is_empty());
        assert_eq!(removed.remove.len(), 1);
    }

    #[test]
    fn visible_container_renders_behind_children_non_clickable_and_removes_cleanly() {
        let mut canvas = Canvas::<TestMsg>::new(ConnectionId(1));
        let root: Node<TestMsg> = Node::background(BtnStyle::default().clickable())
            .w(200.0)
            .h(100.0)
            .with_child(Node::text("Child", BtnStyle::default()).w(50.0).h(10.0));

        let diff = canvas.reconcile(root).unwrap();
        assert_eq!(diff.update.len(), 2);
        assert_eq!(diff.update[0].text, "");
        assert_eq!(diff.update[1].text, "Child");
        assert!(!diff.update[0].bstyle.flags.contains(BtnStyleFlags::CLICK));

        let removed = canvas
            .reconcile(Node::container().w(200.0).h(100.0))
            .unwrap();
        assert!(removed.update.is_empty());
        assert_eq!(removed.remove.len(), 2);
    }

    #[test]
    #[cfg(feature = "ui-flexbox")]
    fn click_and_typein_translation_and_clear() {
        let mut canvas = Canvas::<TestMsg>::new(ConnectionId(1));
        assert!(canvas.translate_clickid(&ClickId(99)).is_none());

        let root: Node<TestMsg> = Node::container()
            .w(200.0)
            .h(100.0)
            .flex()
            .flex_col()
            .with_child(
                Node::clickable("Click", BtnStyle::default(), TestMsg::Click)
                    .w(50.0)
                    .h(10.0),
            )
            .with_child(
                Node::typein("Input", BtnStyle::default(), 32, TestMsg::TypeIn)
                    .w(50.0)
                    .h(10.0),
            );

        let diff = canvas.reconcile(root).unwrap();
        let click_id = diff.update[0].clickid;
        let typein_id = diff.update[1].clickid;

        assert_eq!(
            canvas.translate_clickid(&click_id),
            Some(Action::Own(TestMsg::Click))
        );
        assert_eq!(
            canvas.translate_typein_clickid(&typein_id, "hello".into()),
            Some(Action::Own(TestMsg::TypeIn("hello".into())))
        );

        // Clearing forgets both click mappings and rendered buttons.
        canvas.clear();
        assert!(canvas.translate_clickid(&click_id).is_none());
        assert!(
            canvas
                .reconcile(
                    Node::container()
                        .w(200.0)
                        .h(100.0)
                        .with_child(Node::text("Fresh", BtnStyle::default()).w(50.0).h(10.0))
                )
                .is_some()
        );
    }

    #[test]
    fn clickable_transitions_delete_before_update_only_when_dropping_click_flag() {
        let mut canvas = Canvas::<TestMsg>::new(ConnectionId(1));
        let clickable = || {
            Node::container().w(200.0).h(100.0).with_child(
                Node::clickable("Hello", BtnStyle::default(), TestMsg::Click)
                    .w(50.0)
                    .h(10.0),
            )
        };
        let plain = || {
            Node::container()
                .w(200.0)
                .h(100.0)
                .with_child(Node::text("Hello", BtnStyle::default()).w(50.0).h(10.0))
        };

        let _ = canvas.reconcile(clickable());

        // Dropping CLICK requires Bfn(DelBtn) before Btn on the same ClickId.
        let to_plain = canvas.reconcile(plain()).unwrap();
        assert_eq!(to_plain.remove.len(), 1);
        assert_eq!(to_plain.update.len(), 1);
        assert_eq!(to_plain.remove[0].clickid, to_plain.update[0].clickid);
        assert!(matches!(
            to_plain.merge()[..],
            [Packet::Bfn(_), Packet::Btn(_)]
        ));

        // Adding CLICK updates in place without deleting.
        let to_click = canvas.reconcile(clickable()).unwrap();
        assert!(to_click.remove.is_empty());
        assert_eq!(to_click.update.len(), 1);
        assert!(
            to_click.update[0]
                .bstyle
                .flags
                .contains(BtnStyleFlags::CLICK)
        );
    }

    #[test]
    #[cfg(feature = "ui-flexbox")]
    fn keyed_buttons_keep_their_clickid_when_reordered() {
        let mut canvas = Canvas::<TestMsg>::new(ConnectionId(1));
        let btn = |label: &str, key: &str| {
            Node::text(label, BtnStyle::default())
                .w(50.0)
                .h(10.0)
                .key(key)
        };
        let row = |first, second| {
            Node::container()
                .w(200.0)
                .h(100.0)
                .flex()
                .flex_col()
                .with_child(first)
                .with_child(second)
        };

        let first = canvas.reconcile(row(btn("A", "a"), btn("B", "b"))).unwrap();
        let id_a = first.update.iter().find(|b| b.text == "A").unwrap().clickid;
        let id_b = first.update.iter().find(|b| b.text == "B").unwrap().clickid;

        let reordered = canvas.reconcile(row(btn("B", "b"), btn("A", "a"))).unwrap();
        assert!(reordered.remove.is_empty(), "reordering should not delete");
        assert_eq!(
            reordered
                .update
                .iter()
                .find(|b| b.text == "A")
                .unwrap()
                .clickid,
            id_a
        );
        assert_eq!(
            reordered
                .update
                .iter()
                .find(|b| b.text == "B")
                .unwrap()
                .clickid,
            id_b
        );
    }

    #[test]
    #[cfg(feature = "ui-flexbox")]
    fn background_leases_lower_clickid_than_its_children() {
        let mut canvas = Canvas::<TestMsg>::new(ConnectionId(1));
        let root = Node::background(BtnStyle::default().dark())
            .w(100.0)
            .flex()
            .flex_col()
            .with_child(
                Node::background(BtnStyle::default().light())
                    .w(100.0)
                    .flex()
                    .flex_row()
                    .with_child(Node::text("Child", BtnStyle::default()).w(50.0).h(5.0)),
            );

        let diff = canvas.reconcile(root).unwrap();
        let outer_bg = diff
            .update
            .iter()
            .find(|b| b.text.is_empty() && b.bstyle.flags.contains(BtnStyleFlags::DARK))
            .unwrap();
        let inner_bg = diff
            .update
            .iter()
            .find(|b| b.text.is_empty() && b.bstyle.flags.contains(BtnStyleFlags::LIGHT))
            .unwrap();
        let child = diff.update.iter().find(|b| b.text == "Child").unwrap();

        assert!(
            outer_bg.clickid.0 < inner_bg.clickid.0,
            "outer background {:?} must draw behind inner background {:?}",
            outer_bg.clickid,
            inner_bg.clickid
        );
        assert!(
            inner_bg.clickid.0 < child.clickid.0,
            "inner background {:?} must draw behind child {:?}",
            inner_bg.clickid,
            child.clickid
        );
    }

    #[test]
    #[cfg(feature = "ui-flexbox")]
    fn always_on_cascades_and_reconciles_changes() {
        let mut canvas = Canvas::<TestMsg>::new(ConnectionId(1));
        let root = Node::container().flex_col().with_children([
            label("normal"),
            Node::background(BtnStyle::default().dark())
                .w(20)
                .h(20)
                .always_on()
                .with_child(label("child")),
        ]);

        let diff = canvas.reconcile(root).unwrap();
        let inst = |text: &str| diff.update.iter().find(|b| b.text == text).unwrap().inst;
        assert_eq!(inst("normal"), BtnInst::empty());
        assert_eq!(inst(""), BtnInst::ALWAYSON);
        assert_eq!(inst("child"), BtnInst::ALWAYSON);

        let updated = canvas
            .reconcile(
                Node::container().flex_col().with_children([
                    label("normal").always_on(),
                    Node::background(BtnStyle::default().dark())
                        .w(20)
                        .h(20)
                        .always_on()
                        .with_child(label("child")),
                ]),
            )
            .unwrap();
        assert_eq!(updated.update.len(), 1);
        assert_eq!(updated.update[0].text, "normal");
        assert_eq!(updated.update[0].inst, BtnInst::ALWAYSON);
    }
}
