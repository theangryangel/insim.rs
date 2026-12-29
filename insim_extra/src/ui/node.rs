use std::{any::Any, sync::Arc};

use insim::insim::BtnStyle;

pub(crate) type TypeInMapper<Msg> = Arc<dyn Fn(String) -> Msg + Send + Sync + 'static>;

/// What a button sends when used: a message for its owner, or one routed to a
/// component placed with [`Ui::component`](super::Ui::component).
#[derive(Clone)]
pub enum Action<Msg> {
    /// A message for whoever rendered the button.
    Own(Msg),
    /// A message for a component instance.
    #[doc(hidden)]
    Routed(Routed),
}

/// A component's message, addressed to its instance.
#[derive(Clone)]
#[doc(hidden)]
#[allow(missing_debug_implementations)]
pub struct Routed {
    pub(crate) path: u64,
    pub(crate) msg: Arc<dyn Any + Send + Sync>,
}

impl<Msg> Action<Msg> {
    fn map<P>(self, f: impl FnOnce(Msg) -> P) -> Action<P> {
        match self {
            Self::Own(msg) => Action::Own(f(msg)),
            Self::Routed(routed) => Action::Routed(routed),
        }
    }
}

impl<Msg: std::fmt::Debug> std::fmt::Debug for Action<Msg> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Own(msg) => f.debug_tuple("Own").field(msg).finish(),
            Self::Routed(routed) => f.debug_tuple("Routed").field(&routed.path).finish(),
        }
    }
}

impl<Msg: PartialEq> PartialEq for Action<Msg> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Own(a), Self::Own(b)) => a == b,
            (Self::Routed(a), Self::Routed(b)) => a.path == b.path && Arc::ptr_eq(&a.msg, &b.msg),
            _ => false,
        }
    }
}

#[derive(Clone)]
pub(crate) enum NodeKind<Msg> {
    Container {
        children: Option<Vec<Node<Msg>>>,
        visible: bool,
        bstyle: BtnStyle,
    },
    Button {
        text: String,
        msg: Option<Action<Msg>>,
        key: Option<String>,
        bstyle: BtnStyle,
        typein: Option<(u8, TypeInMapper<Action<Msg>>)>,
    },
    Empty,
}

impl<Msg> std::fmt::Debug for NodeKind<Msg> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Container {
                children,
                visible,
                bstyle,
            } => f
                .debug_struct("Container")
                .field(
                    "children",
                    &children
                        .as_ref()
                        .map(|c| format!("Some({} children)", c.len()))
                        .unwrap_or_else(|| "None".to_string()),
                )
                .field("visible", visible)
                .field("bstyle", bstyle)
                .finish(),
            Self::Button {
                text,
                key,
                bstyle,
                typein,
                ..
            } => f
                .debug_struct("Button")
                .field("text", text)
                .field("key", key)
                .field("bstyle", bstyle)
                .field("typein", &typein.as_ref().map(|(limit, _)| *limit))
                .finish(),
            Self::Empty => f.write_str("Empty"),
        }
    }
}

/// A track sizing function for CSS Grid columns and rows.
#[cfg(feature = "ui-grid")]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridTrack(taffy::TrackSizingFunction);

#[cfg(feature = "ui-grid")]
impl GridTrack {
    /// Fixed size in UI units.
    pub fn fixed(val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        Self(taffy::MinMax {
            min: taffy::MinTrackSizingFunction::length(val),
            max: taffy::MaxTrackSizingFunction::length(val),
        })
    }

    /// Percentage of the grid container's size: `50` is 50%.
    pub fn percent(val: impl Into<f64>) -> Self {
        let val = (val.into() / 100.0) as f32;
        Self(taffy::MinMax {
            min: taffy::MinTrackSizingFunction::percent(val),
            max: taffy::MaxTrackSizingFunction::percent(val),
        })
    }

    /// Flexible share of the remaining space (`1fr`, `2fr`, ...).
    pub fn fr(val: impl Into<f64>) -> Self {
        Self(taffy::MinMax {
            min: taffy::MinTrackSizingFunction::auto(),
            max: taffy::MaxTrackSizingFunction::fr(val.into() as f32),
        })
    }

    /// Automatic track sizing.
    pub fn auto() -> Self {
        Self(taffy::MinMax {
            min: taffy::MinTrackSizingFunction::auto(),
            max: taffy::MaxTrackSizingFunction::auto(),
        })
    }

    /// Size to the largest minimum content contribution of items in the track.
    pub fn min_content() -> Self {
        Self(taffy::MinMax {
            min: taffy::MinTrackSizingFunction::min_content(),
            max: taffy::MaxTrackSizingFunction::min_content(),
        })
    }

    /// Size to the largest maximum content contribution of items in the track.
    pub fn max_content() -> Self {
        Self(taffy::MinMax {
            min: taffy::MinTrackSizingFunction::max_content(),
            max: taffy::MaxTrackSizingFunction::max_content(),
        })
    }

    /// Size range between `min` and `max` (`minmax(min, max)`).
    pub fn minmax(min: Self, max: Self) -> Self {
        Self(taffy::MinMax {
            min: min.0.min,
            max: max.0.max,
        })
    }
}

#[cfg(feature = "ui-grid")]
fn repeat_fr(count: u16) -> Vec<taffy::GridTemplateComponent<String>> {
    if count == 0 {
        return Vec::new();
    }
    vec![taffy::GridTemplateComponent::Repeat(
        taffy::GridTemplateRepetition {
            count: taffy::RepetitionCount::Count(count),
            tracks: vec![GridTrack::fr(1).0],
            line_names: Vec::new(),
        },
    )]
}

#[cfg(feature = "ui-grid")]
fn set_grid_span(line: &mut taffy::Line<taffy::GridPlacement>, count: u16) {
    if matches!(line.start, taffy::GridPlacement::Auto) {
        line.start = taffy::GridPlacement::Span(count);
        line.end = taffy::GridPlacement::Auto;
    } else {
        line.end = taffy::GridPlacement::Span(count);
    }
}

#[cfg(feature = "ui-grid")]
fn set_grid_start(line: &mut taffy::Line<taffy::GridPlacement>, index: i16) {
    if let taffy::GridPlacement::Span(span) = line.start
        && matches!(line.end, taffy::GridPlacement::Auto)
    {
        line.end = taffy::GridPlacement::Span(span);
    }
    line.start = taffy::GridPlacement::Line(index.into());
}

#[derive(Debug, Clone)]
pub struct Node<Msg> {
    pub(super) style: Option<Box<taffy::Style>>,
    pub(super) kind: NodeKind<Msg>,
    pub(super) always_on: bool,
}

fn get_or_init_style(style: &mut Option<Box<taffy::Style>>) -> &mut taffy::Style {
    style.get_or_insert_with(|| Box::new(taffy::Style::default()))
}

impl<Msg> Node<Msg> {
    /// Invisible container for laying out children.
    pub fn container() -> Self {
        Self {
            style: Default::default(),
            kind: NodeKind::Container {
                children: None,
                visible: false,
                bstyle: BtnStyle::default(),
            },
            always_on: false,
        }
    }

    /// Visible container, drawn as a non-clickable background button.
    pub fn background(bstyle: BtnStyle) -> Self {
        Self {
            style: Default::default(),
            kind: NodeKind::Container {
                children: None,
                visible: true,
                bstyle,
            },
            always_on: false,
        }
    }

    /// Button that sends `msg` when clicked.
    pub fn clickable(text: impl Into<String>, mut bstyle: BtnStyle, msg: Msg) -> Self {
        bstyle = bstyle.clickable();
        Self {
            style: Default::default(),
            kind: NodeKind::Button {
                text: text.into(),
                msg: Some(Action::Own(msg)),
                key: None,
                bstyle,
                typein: None,
            },
            always_on: false,
        }
    }

    /// Text label.
    pub fn text(text: impl Into<String>, bstyle: BtnStyle) -> Self {
        Self {
            style: Default::default(),
            kind: NodeKind::Button {
                text: text.into(),
                msg: None,
                key: None,
                bstyle,
                typein: None,
            },
            always_on: false,
        }
    }

    /// Type-in button; `mapper` turns the typed text into a message.
    pub fn typein<F>(text: impl Into<String>, mut bstyle: BtnStyle, limit: u8, mapper: F) -> Self
    where
        F: Fn(String) -> Msg + Send + Sync + 'static,
    {
        bstyle = bstyle.clickable();

        Self {
            style: Default::default(),
            kind: NodeKind::Button {
                text: text.into(),
                msg: None,
                key: None,
                bstyle,
                typein: Some((limit, Arc::new(move |text| Action::Own(mapper(text))))),
            },
            always_on: false,
        }
    }

    /// Renders nothing. A stand-in for `None` where an `Option` would be awkward.
    pub fn empty() -> Self {
        Self {
            style: Default::default(),
            kind: NodeKind::Empty,
            always_on: false,
        }
    }

    /// Give a button a stable identity across renders. Use it for buttons in
    /// loops or with changing text or siblings, so updates hit the right button.
    pub fn key<K: Into<String>>(mut self, val: K) -> Self {
        if let NodeKind::Button { ref mut key, .. } = self.kind {
            *key = Some(val.into());
        }

        self
    }

    /// Keep this button visible in all LFS screens (`BtnInst::ALWAYSON`).
    ///
    /// When set on a container or background, applies to all of its
    /// descendants as well.
    pub fn always_on(mut self) -> Self {
        self.always_on = true;
        self
    }

    pub fn with_child<E: Into<Option<Node<Msg>>>>(mut self, val: E) -> Self {
        let val = if let Some(val) = val.into() {
            val
        } else {
            return self;
        };

        if let NodeKind::Container {
            ref mut children, ..
        } = self.kind
        {
            children.get_or_insert_default().push(val);
        }

        self
    }

    /// Append children, skipping `None`.
    ///
    /// Items must share a type, so wrap plain nodes in `Some` when mixing them
    /// with optional ones.
    ///
    /// ```
    /// use insim::insim::BtnStyle;
    /// use insim_extra::ui::Node;
    ///
    /// let show_delta = false;
    /// let hud: Node<()> = Node::container().with_children([
    ///     Some(Node::text("Lap 3 / 10", BtnStyle::default())),
    ///     show_delta.then(|| Node::text("+0.5", BtnStyle::default())),
    /// ]);
    /// ```
    pub fn with_children<I, E>(mut self, children: I) -> Self
    where
        I: IntoIterator<Item = E>,
        E: Into<Option<Self>>,
    {
        for child in children.into_iter() {
            self = self.with_child(child);
        }
        self
    }

    /// Apply `f` only when `condition` holds. Build children inside the closure
    /// and they are never constructed when it doesn't.
    ///
    /// ```
    /// use insim::insim::BtnStyle;
    /// use insim_extra::ui::Node;
    ///
    /// let show_hud = true;
    /// let hud: Node<()> = Node::container()
    ///     .when(show_hud, |node| node.with_children([
    ///         Node::text("Lap 3 / 10", BtnStyle::default()),
    ///         Node::text("Fuel 20%", BtnStyle::default()),
    ///     ]))
    ///     .when(false, |_| panic!("skipped branches are never evaluated"));
    /// ```
    pub fn when<F: FnOnce(Self) -> Self>(self, condition: bool, f: F) -> Self {
        if condition { f(self) } else { self }
    }

    pub fn bstyle(&self) -> Option<&BtnStyle> {
        match self.kind {
            NodeKind::Container { ref bstyle, .. } => Some(bstyle),
            NodeKind::Button { ref bstyle, .. } => Some(bstyle),
            NodeKind::Empty => None,
        }
    }

    pub fn bstyle_mut(&mut self) -> &mut BtnStyle {
        match self.kind {
            NodeKind::Container { ref mut bstyle, .. } => bstyle,
            NodeKind::Button { ref mut bstyle, .. } => bstyle,
            NodeKind::Empty => unimplemented!("You cannot mutate a bstyle on an Empty node"),
        }
    }

    fn style_mut(&mut self) -> &mut taffy::Style {
        get_or_init_style(&mut self.style)
    }

    /// In normal flow, insets ignored. The default.
    pub fn position_static(mut self) -> Self {
        self.style_mut().position = taffy::Position::Static;
        self
    }

    /// In normal flow, offset by insets. Anchors absolute descendants.
    pub fn position_relative(mut self) -> Self {
        self.style_mut().position = taffy::Position::Relative;
        self
    }

    /// Out of flow, placed against the containing block.
    pub fn position_absolute(mut self) -> Self {
        self.style_mut().position = taffy::Position::Absolute;
        self
    }

    /// Out of flow, placed against the 200 x 200 viewport.
    pub fn position_fixed(mut self) -> Self {
        self.style_mut().position = taffy::Position::Fixed;
        self
    }

    /// All four insets. Ignored on static nodes.
    pub fn inset(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().inset = taffy::Rect::length(val);
        self
    }

    /// Left and right insets.
    pub fn inset_x(self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.left(val).right(val)
    }

    /// Top and bottom insets.
    pub fn inset_y(self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.top(val).bottom(val)
    }

    /// Top inset.
    pub fn top(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().inset.top = taffy::LengthPercentageAuto::length(val);
        self
    }

    /// Clear the top inset.
    pub fn top_auto(mut self) -> Self {
        self.style_mut().inset.top = taffy::LengthPercentageAuto::auto();
        self
    }

    /// Right inset.
    pub fn right(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().inset.right = taffy::LengthPercentageAuto::length(val);
        self
    }

    /// Clear the right inset.
    pub fn right_auto(mut self) -> Self {
        self.style_mut().inset.right = taffy::LengthPercentageAuto::auto();
        self
    }

    /// Bottom inset.
    pub fn bottom(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().inset.bottom = taffy::LengthPercentageAuto::length(val);
        self
    }

    /// Clear the bottom inset.
    pub fn bottom_auto(mut self) -> Self {
        self.style_mut().inset.bottom = taffy::LengthPercentageAuto::auto();
        self
    }

    /// Left inset.
    pub fn left(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().inset.left = taffy::LengthPercentageAuto::length(val);
        self
    }

    /// Clear the left inset.
    pub fn left_auto(mut self) -> Self {
        self.style_mut().inset.left = taffy::LengthPercentageAuto::auto();
        self
    }

    pub fn w(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().size.width = taffy::Dimension::length(val);
        self
    }

    pub fn w_auto(mut self) -> Self {
        self.style_mut().size.width = taffy::Dimension::auto();
        self
    }

    pub fn h(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().size.height = taffy::Dimension::length(val);
        self
    }

    pub fn h_auto(mut self) -> Self {
        self.style_mut().size.height = taffy::Dimension::auto();
        self
    }

    /// Width and height.
    pub fn size(self, width: impl Into<f64>, height: impl Into<f64>) -> Self {
        self.w(width).h(height)
    }

    /// Equal width and height.
    pub fn square(self, size: impl Into<f64>) -> Self {
        let size = size.into();
        self.size(size, size)
    }

    /// Width as a percentage of the container's: `50` is 50%.
    pub fn w_percent(mut self, val: impl Into<f64>) -> Self {
        self.style_mut().size.width = taffy::Dimension::percent((val.into() / 100.0) as f32);
        self
    }

    /// Full width (`100%` of the container).
    pub fn w_full(self) -> Self {
        self.w_percent(100)
    }

    /// Minimum width.
    pub fn min_w(mut self, val: impl Into<f64>) -> Self {
        self.style_mut().min_size.width = taffy::LengthPercentageAuto::length(val.into() as f32);
        self
    }

    /// Minimum width as a percentage of the container's: `50` is 50%.
    pub fn min_w_percent(mut self, val: impl Into<f64>) -> Self {
        self.style_mut().min_size.width =
            taffy::LengthPercentageAuto::percent((val.into() / 100.0) as f32);
        self
    }

    /// Maximum width.
    pub fn max_w(mut self, val: impl Into<f64>) -> Self {
        self.style_mut().max_size.width = taffy::LengthPercentageAuto::length(val.into() as f32);
        self
    }

    /// Maximum width as a percentage of the container's: `50` is 50%.
    pub fn max_w_percent(mut self, val: impl Into<f64>) -> Self {
        self.style_mut().max_size.width =
            taffy::LengthPercentageAuto::percent((val.into() / 100.0) as f32);
        self
    }

    /// Height as a percentage of the container's: `50` is 50%. The container
    /// needs a definite height.
    pub fn h_percent(mut self, val: impl Into<f64>) -> Self {
        self.style_mut().size.height = taffy::Dimension::percent((val.into() / 100.0) as f32);
        self
    }

    /// Full height (`100%` of the container). The container needs a definite height.
    pub fn h_full(self) -> Self {
        self.h_percent(100)
    }

    /// Full width and height (`100%` of the container).
    pub fn size_full(self) -> Self {
        self.w_full().h_full()
    }

    /// Minimum height.
    pub fn min_h(mut self, val: impl Into<f64>) -> Self {
        self.style_mut().min_size.height = taffy::LengthPercentageAuto::length(val.into() as f32);
        self
    }

    /// Minimum height as a percentage of the container's: `50` is 50%.
    pub fn min_h_percent(mut self, val: impl Into<f64>) -> Self {
        self.style_mut().min_size.height =
            taffy::LengthPercentageAuto::percent((val.into() / 100.0) as f32);
        self
    }

    /// Maximum height.
    pub fn max_h(mut self, val: impl Into<f64>) -> Self {
        self.style_mut().max_size.height = taffy::LengthPercentageAuto::length(val.into() as f32);
        self
    }

    /// Maximum height as a percentage of the container's: `50` is 50%.
    pub fn max_h_percent(mut self, val: impl Into<f64>) -> Self {
        self.style_mut().max_size.height =
            taffy::LengthPercentageAuto::percent((val.into() / 100.0) as f32);
        self
    }

    /// Preferred width-to-height ratio (`width / height`).
    pub fn aspect_ratio(mut self, ratio: impl Into<f64>) -> Self {
        self.style_mut().aspect_ratio = Some(ratio.into() as f32);
        self
    }

    #[cfg(feature = "ui-block")]
    pub fn block(mut self) -> Self {
        self.style_mut().display = taffy::Display::Block;
        self
    }

    /// CSS Grid container.
    #[cfg(feature = "ui-grid")]
    pub fn grid(mut self) -> Self {
        self.style_mut().display = taffy::Display::Grid;
        self
    }

    /// CSS Grid container with `count` equal (`1fr`) columns.
    #[cfg(feature = "ui-grid")]
    pub fn grid_cols(mut self, count: u16) -> Self {
        let style = self.style_mut();
        style.display = taffy::Display::Grid;
        style.grid_template_columns = repeat_fr(count);
        self
    }

    /// CSS Grid container with `count` equal (`1fr`) rows.
    #[cfg(feature = "ui-grid")]
    pub fn grid_rows(mut self, count: u16) -> Self {
        let style = self.style_mut();
        style.display = taffy::Display::Grid;
        style.grid_template_rows = repeat_fr(count);
        self
    }

    /// CSS Grid container with explicit column tracks.
    #[cfg(feature = "ui-grid")]
    pub fn grid_template_cols(mut self, tracks: impl IntoIterator<Item = GridTrack>) -> Self {
        let style = self.style_mut();
        style.display = taffy::Display::Grid;
        style.grid_template_columns = tracks
            .into_iter()
            .map(|track| taffy::GridTemplateComponent::Single(track.0))
            .collect();
        self
    }

    /// CSS Grid container with explicit row tracks.
    #[cfg(feature = "ui-grid")]
    pub fn grid_template_rows(mut self, tracks: impl IntoIterator<Item = GridTrack>) -> Self {
        let style = self.style_mut();
        style.display = taffy::Display::Grid;
        style.grid_template_rows = tracks
            .into_iter()
            .map(|track| taffy::GridTemplateComponent::Single(track.0))
            .collect();
        self
    }

    /// Size of implicitly created grid columns.
    #[cfg(feature = "ui-grid")]
    pub fn grid_auto_cols(mut self, track: GridTrack) -> Self {
        self.style_mut().grid_auto_columns = vec![track.0];
        self
    }

    /// Size of implicitly created grid rows.
    #[cfg(feature = "ui-grid")]
    pub fn grid_auto_rows(mut self, track: GridTrack) -> Self {
        self.style_mut().grid_auto_rows = vec![track.0];
        self
    }

    /// Fill grid items row by row (the default).
    #[cfg(feature = "ui-grid")]
    pub fn grid_flow_row(mut self) -> Self {
        self.style_mut().grid_auto_flow = taffy::GridAutoFlow::Row;
        self
    }

    /// Fill grid items column by column.
    #[cfg(feature = "ui-grid")]
    pub fn grid_flow_col(mut self) -> Self {
        self.style_mut().grid_auto_flow = taffy::GridAutoFlow::Column;
        self
    }

    /// Fill grid items row by row, backfilling earlier gaps.
    #[cfg(feature = "ui-grid")]
    pub fn grid_flow_row_dense(mut self) -> Self {
        self.style_mut().grid_auto_flow = taffy::GridAutoFlow::RowDense;
        self
    }

    /// Fill grid items column by column, backfilling earlier gaps.
    #[cfg(feature = "ui-grid")]
    pub fn grid_flow_col_dense(mut self) -> Self {
        self.style_mut().grid_auto_flow = taffy::GridAutoFlow::ColumnDense;
        self
    }

    /// Span `count` grid columns. Composes with [`col_start`](Self::col_start).
    #[cfg(feature = "ui-grid")]
    pub fn col_span(mut self, count: u16) -> Self {
        set_grid_span(&mut self.style_mut().grid_column, count);
        self
    }

    /// Span every explicit column (`1 / -1`).
    #[cfg(feature = "ui-grid")]
    pub fn col_span_full(mut self) -> Self {
        self.style_mut().grid_column = taffy::Line {
            start: taffy::GridPlacement::Line(1.into()),
            end: taffy::GridPlacement::Line((-1).into()),
        };
        self
    }

    /// Start at grid column line `line` (1-based; negative counts from the end).
    #[cfg(feature = "ui-grid")]
    pub fn col_start(mut self, line: i16) -> Self {
        set_grid_start(&mut self.style_mut().grid_column, line);
        self
    }

    /// End at grid column line `line` (1-based; negative counts from the end).
    #[cfg(feature = "ui-grid")]
    pub fn col_end(mut self, line: i16) -> Self {
        self.style_mut().grid_column.end = taffy::GridPlacement::Line(line.into());
        self
    }

    /// Reset column placement to automatic.
    #[cfg(feature = "ui-grid")]
    pub fn col_auto(mut self) -> Self {
        self.style_mut().grid_column = taffy::Line {
            start: taffy::GridPlacement::Auto,
            end: taffy::GridPlacement::Auto,
        };
        self
    }

    /// Span `count` grid rows. Composes with [`row_start`](Self::row_start).
    #[cfg(feature = "ui-grid")]
    pub fn row_span(mut self, count: u16) -> Self {
        set_grid_span(&mut self.style_mut().grid_row, count);
        self
    }

    /// Span every explicit row (`1 / -1`).
    #[cfg(feature = "ui-grid")]
    pub fn row_span_full(mut self) -> Self {
        self.style_mut().grid_row = taffy::Line {
            start: taffy::GridPlacement::Line(1.into()),
            end: taffy::GridPlacement::Line((-1).into()),
        };
        self
    }

    /// Start at grid row line `line` (1-based; negative counts from the end).
    #[cfg(feature = "ui-grid")]
    pub fn row_start(mut self, line: i16) -> Self {
        set_grid_start(&mut self.style_mut().grid_row, line);
        self
    }

    /// End at grid row line `line` (1-based; negative counts from the end).
    #[cfg(feature = "ui-grid")]
    pub fn row_end(mut self, line: i16) -> Self {
        self.style_mut().grid_row.end = taffy::GridPlacement::Line(line.into());
        self
    }

    /// Reset row placement to automatic.
    #[cfg(feature = "ui-grid")]
    pub fn row_auto(mut self) -> Self {
        self.style_mut().grid_row = taffy::Line {
            start: taffy::GridPlacement::Auto,
            end: taffy::GridPlacement::Auto,
        };
        self
    }

    #[cfg(feature = "ui-flexbox")]
    pub fn flex(mut self) -> Self {
        self.style_mut().display = taffy::Display::Flex;
        self
    }

    /// Flex, column.
    #[cfg(feature = "ui-flexbox")]
    pub fn flex_col(mut self) -> Self {
        self.style_mut().display = taffy::Display::Flex;
        self.style_mut().flex_direction = taffy::FlexDirection::Column;
        self
    }

    /// Flex, row.
    #[cfg(feature = "ui-flexbox")]
    pub fn flex_row(mut self) -> Self {
        self.style_mut().display = taffy::Display::Flex;
        self.style_mut().flex_direction = taffy::FlexDirection::Row;
        self
    }

    /// Flex, column reversed.
    #[cfg(feature = "ui-flexbox")]
    pub fn flex_col_reverse(mut self) -> Self {
        self.style_mut().display = taffy::Display::Flex;
        self.style_mut().flex_direction = taffy::FlexDirection::ColumnReverse;
        self
    }

    /// Flex, row reversed.
    #[cfg(feature = "ui-flexbox")]
    pub fn flex_row_reverse(mut self) -> Self {
        self.style_mut().display = taffy::Display::Flex;
        self.style_mut().flex_direction = taffy::FlexDirection::RowReverse;
        self
    }

    /// Space between items, both axes.
    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid"))]
    pub fn gap(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().gap = taffy::Size::length(val);
        self
    }

    /// Horizontal space between items, whatever the flex direction.
    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid"))]
    pub fn gap_x(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().gap.width = taffy::LengthPercentage::length(val);
        self
    }

    /// Vertical space between items, whatever the flex direction.
    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid"))]
    pub fn gap_y(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().gap.height = taffy::LengthPercentage::length(val);
        self
    }

    #[cfg(feature = "ui-flexbox")]
    pub fn flex_grow(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().flex_grow = val;
        self
    }

    #[cfg(feature = "ui-flexbox")]
    pub fn flex_shrink(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().flex_shrink = val;
        self
    }

    /// Initial main-axis size before growing or shrinking.
    #[cfg(feature = "ui-flexbox")]
    pub fn flex_basis(mut self, val: impl Into<f64>) -> Self {
        self.style_mut().flex_basis = taffy::Dimension::length(val.into() as f32);
        self
    }

    /// Automatic flex basis.
    #[cfg(feature = "ui-flexbox")]
    pub fn flex_basis_auto(mut self) -> Self {
        self.style_mut().flex_basis = taffy::Dimension::auto();
        self
    }

    /// Initial main-axis size as a percentage of the container: `50` is 50%.
    #[cfg(feature = "ui-flexbox")]
    pub fn flex_basis_percent(mut self, val: impl Into<f64>) -> Self {
        self.style_mut().flex_basis = taffy::Dimension::percent((val.into() / 100.0) as f32);
        self
    }

    /// Grow and shrink from a zero basis (`flex: 1 1 0`).
    #[cfg(feature = "ui-flexbox")]
    pub fn flex_1(mut self) -> Self {
        let style = self.style_mut();
        style.flex_grow = 1.0;
        style.flex_shrink = 1.0;
        style.flex_basis = taffy::Dimension::length(0.0);
        self
    }

    /// Prevent growing or shrinking (`flex: 0 0 auto`).
    #[cfg(feature = "ui-flexbox")]
    pub fn flex_none(mut self) -> Self {
        let style = self.style_mut();
        style.flex_grow = 0.0;
        style.flex_shrink = 0.0;
        style.flex_basis = taffy::Dimension::auto();
        self
    }

    #[cfg(feature = "ui-flexbox")]
    pub fn flex_wrap(mut self) -> Self {
        self.style_mut().flex_wrap = taffy::FlexWrap::Wrap;
        self
    }

    #[cfg(feature = "ui-flexbox")]
    pub fn flex_nowrap(mut self) -> Self {
        self.style_mut().flex_wrap = taffy::FlexWrap::NoWrap;
        self
    }

    #[cfg(feature = "ui-flexbox")]
    pub fn flex_wrap_reverse(mut self) -> Self {
        self.style_mut().flex_wrap = taffy::FlexWrap::WrapReverse;
        self
    }

    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid"))]
    pub fn items_start(mut self) -> Self {
        self.style_mut().align_items = taffy::AlignItems::START;
        self
    }

    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid"))]
    pub fn items_end(mut self) -> Self {
        self.style_mut().align_items = taffy::AlignItems::END;
        self
    }

    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid"))]
    pub fn items_center(mut self) -> Self {
        self.style_mut().align_items = taffy::AlignItems::CENTER;
        self
    }

    /// Stretch `auto`-sized children across the cross axis.
    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid"))]
    pub fn items_stretch(mut self) -> Self {
        self.style_mut().align_items = taffy::AlignItems::STRETCH;
        self
    }

    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid"))]
    pub fn items_baseline(mut self) -> Self {
        self.style_mut().align_items = taffy::AlignItems::BASELINE;
        self
    }

    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid"))]
    pub fn justify_start(mut self) -> Self {
        self.style_mut().justify_content = taffy::JustifyContent::START;
        self
    }

    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid"))]
    pub fn justify_end(mut self) -> Self {
        self.style_mut().justify_content = taffy::JustifyContent::END;
        self
    }

    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid"))]
    pub fn justify_center(mut self) -> Self {
        self.style_mut().justify_content = taffy::JustifyContent::CENTER;
        self
    }

    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid"))]
    pub fn justify_between(mut self) -> Self {
        self.style_mut().justify_content = taffy::JustifyContent::SPACE_BETWEEN;
        self
    }

    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid"))]
    pub fn justify_around(mut self) -> Self {
        self.style_mut().justify_content = taffy::JustifyContent::SPACE_AROUND;
        self
    }

    /// Distribute items evenly with equal space around and between them.
    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid"))]
    pub fn justify_evenly(mut self) -> Self {
        self.style_mut().justify_content = taffy::JustifyContent::SPACE_EVENLY;
        self
    }

    /// Align items to the start of their inline axis (grid/block).
    #[cfg(any(feature = "ui-grid", feature = "ui-block"))]
    pub fn justify_items_start(mut self) -> Self {
        self.style_mut().justify_items = taffy::JustifyItems::START;
        self
    }

    /// Align items to the end of their inline axis (grid/block).
    #[cfg(any(feature = "ui-grid", feature = "ui-block"))]
    pub fn justify_items_end(mut self) -> Self {
        self.style_mut().justify_items = taffy::JustifyItems::END;
        self
    }

    /// Center items along their inline axis (grid/block).
    #[cfg(any(feature = "ui-grid", feature = "ui-block"))]
    pub fn justify_items_center(mut self) -> Self {
        self.style_mut().justify_items = taffy::JustifyItems::CENTER;
        self
    }

    /// Stretch `auto`-sized items across their inline axis (grid/block).
    #[cfg(any(feature = "ui-grid", feature = "ui-block"))]
    pub fn justify_items_stretch(mut self) -> Self {
        self.style_mut().justify_items = taffy::JustifyItems::STRETCH;
        self
    }

    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid", feature = "ui-block"))]
    pub fn content_start(mut self) -> Self {
        self.style_mut().align_content = taffy::AlignContent::START;
        self
    }

    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid", feature = "ui-block"))]
    pub fn content_end(mut self) -> Self {
        self.style_mut().align_content = taffy::AlignContent::END;
        self
    }

    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid", feature = "ui-block"))]
    pub fn content_around(mut self) -> Self {
        self.style_mut().align_content = taffy::AlignContent::SPACE_AROUND;
        self
    }

    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid", feature = "ui-block"))]
    pub fn content_between(mut self) -> Self {
        self.style_mut().align_content = taffy::AlignContent::SPACE_BETWEEN;
        self
    }

    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid", feature = "ui-block"))]
    pub fn content_evenly(mut self) -> Self {
        self.style_mut().align_content = taffy::AlignContent::SPACE_EVENLY;
        self
    }

    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid", feature = "ui-block"))]
    pub fn content_stretch(mut self) -> Self {
        self.style_mut().align_content = taffy::AlignContent::STRETCH;
        self
    }

    /// Follow the container's item alignment.
    pub fn self_auto(mut self) -> Self {
        self.style_mut().align_self = None;
        self
    }

    pub fn self_start(mut self) -> Self {
        self.style_mut().align_self = Some(taffy::AlignSelf::FLEX_START);
        self
    }

    pub fn self_end(mut self) -> Self {
        self.style_mut().align_self = Some(taffy::AlignSelf::FLEX_END);
        self
    }

    pub fn self_center(mut self) -> Self {
        self.style_mut().align_self = Some(taffy::AlignSelf::CENTER);
        self
    }

    pub fn self_stretch(mut self) -> Self {
        self.style_mut().align_self = Some(taffy::AlignSelf::STRETCH);
        self
    }

    /// Align this item's baseline with its siblings.
    pub fn self_baseline(mut self) -> Self {
        self.style_mut().align_self = Some(taffy::AlignSelf::BASELINE);
        self
    }

    /// Follow the container's inline-axis item alignment.
    pub fn justify_self_auto(mut self) -> Self {
        self.style_mut().justify_self = None;
        self
    }

    /// Align this item to the start of its inline axis.
    pub fn justify_self_start(mut self) -> Self {
        self.style_mut().justify_self = Some(taffy::JustifySelf::START);
        self
    }

    /// Align this item to the end of its inline axis.
    pub fn justify_self_end(mut self) -> Self {
        self.style_mut().justify_self = Some(taffy::JustifySelf::END);
        self
    }

    /// Center this item along its inline axis.
    pub fn justify_self_center(mut self) -> Self {
        self.style_mut().justify_self = Some(taffy::JustifySelf::CENTER);
        self
    }

    /// Stretch this item across its inline axis.
    pub fn justify_self_stretch(mut self) -> Self {
        self.style_mut().justify_self = Some(taffy::JustifySelf::STRETCH);
        self
    }

    pub fn m(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().margin = taffy::Rect::length(val);
        self
    }

    /// Automatic margin on all four sides.
    pub fn m_auto(mut self) -> Self {
        self.style_mut().margin = taffy::Rect::auto();
        self
    }

    pub fn mt_auto(mut self) -> Self {
        self.style_mut().margin.top = taffy::LengthPercentageAuto::auto();
        self
    }

    /// Automatic bottom margin.
    pub fn mb_auto(mut self) -> Self {
        self.style_mut().margin.bottom = taffy::LengthPercentageAuto::auto();
        self
    }

    /// Automatic left margin.
    pub fn ml_auto(mut self) -> Self {
        self.style_mut().margin.left = taffy::LengthPercentageAuto::auto();
        self
    }

    /// Automatic right margin.
    pub fn mr_auto(mut self) -> Self {
        self.style_mut().margin.right = taffy::LengthPercentageAuto::auto();
        self
    }

    pub fn mt(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().margin.top = taffy::LengthPercentageAuto::length(val);
        self
    }

    pub fn mb(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().margin.bottom = taffy::LengthPercentageAuto::length(val);
        self
    }

    pub fn ml(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().margin.left = taffy::LengthPercentageAuto::length(val);
        self
    }

    pub fn mr(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().margin.right = taffy::LengthPercentageAuto::length(val);
        self
    }

    pub fn mx(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().margin.left = taffy::LengthPercentageAuto::length(val);
        self.style_mut().margin.right = taffy::LengthPercentageAuto::length(val);
        self
    }

    pub fn my(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().margin.top = taffy::LengthPercentageAuto::length(val);
        self.style_mut().margin.bottom = taffy::LengthPercentageAuto::length(val);
        self
    }

    pub fn mx_auto(mut self) -> Self {
        self.style_mut().margin.left = taffy::LengthPercentageAuto::auto();
        self.style_mut().margin.right = taffy::LengthPercentageAuto::auto();
        self
    }

    pub fn my_auto(mut self) -> Self {
        self.style_mut().margin.top = taffy::LengthPercentageAuto::auto();
        self.style_mut().margin.bottom = taffy::LengthPercentageAuto::auto();
        self
    }

    pub fn p(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().padding = taffy::Rect::length(val);
        self
    }

    pub fn pt(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().padding.top = taffy::LengthPercentage::length(val);
        self
    }

    pub fn pb(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().padding.bottom = taffy::LengthPercentage::length(val);
        self
    }

    pub fn pl(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().padding.left = taffy::LengthPercentage::length(val);
        self
    }

    pub fn pr(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().padding.right = taffy::LengthPercentage::length(val);
        self
    }

    pub fn px(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().padding.left = taffy::LengthPercentage::length(val);
        self.style_mut().padding.right = taffy::LengthPercentage::length(val);
        self
    }

    pub fn py(mut self, val: impl Into<f64>) -> Self {
        let val = val.into() as f32;
        self.style_mut().padding.top = taffy::LengthPercentage::length(val);
        self.style_mut().padding.bottom = taffy::LengthPercentage::length(val);
        self
    }

    /// Width and height `auto`.
    pub fn size_auto(self) -> Self {
        self.w_auto().h_auto()
    }

    /// CSS `fit-content` width. Sizes to children; button text is not measured.
    pub fn w_fit_content(mut self) -> Self {
        self.style_mut().size.width = taffy::Dimension::fit_content();
        self
    }

    /// CSS `fit-content` height. Button text is not measured.
    pub fn h_fit_content(mut self) -> Self {
        self.style_mut().size.height = taffy::Dimension::fit_content();
        self
    }

    /// CSS `fit-content` in both dimensions. Button text is not measured; for
    /// plain `auto`, use [`Self::size_auto`].
    pub fn fit_content(self) -> Self {
        self.w_fit_content().h_fit_content()
    }

    /// Wrap this node's messages in a parent's, usually an enum variant.
    ///
    /// Use it for children the parent owns because it needs their state:
    /// `self.list.render(props).map(ParentMsg::List)`, then forward the
    /// messages back. Self-contained pieces don't need this; make them
    /// [`Component`](super::Component)s with
    /// [`Ui::component`](super::Ui::component) and their clicks reach them
    /// directly.
    pub fn map<F, ParentMsg>(self, f: F) -> Node<ParentMsg>
    where
        F: Fn(Msg) -> ParentMsg + Clone + Send + Sync + 'static,
        Msg: 'static,
    {
        self.actions(move |action| action.map(&f))
    }

    /// Address this node's own messages to the component instance at `path`.
    pub(crate) fn route<ParentMsg>(self, path: u64) -> Node<ParentMsg>
    where
        Msg: Send + Sync + 'static,
    {
        self.actions(move |action| match action {
            Action::Own(msg) => Action::Routed(Routed {
                path,
                msg: Arc::new(msg),
            }),
            Action::Routed(routed) => Action::Routed(routed),
        })
    }

    fn actions<F, ParentMsg>(self, f: F) -> Node<ParentMsg>
    where
        F: Fn(Action<Msg>) -> Action<ParentMsg> + Clone + Send + Sync + 'static,
        Msg: 'static,
    {
        let kind = match self.kind {
            NodeKind::Container {
                children,
                visible,
                bstyle,
            } => NodeKind::Container {
                children: children.map(|c| c.into_iter().map(|k| k.actions(f.clone())).collect()),
                visible,
                bstyle,
            },
            NodeKind::Button {
                text,
                msg,
                key,
                bstyle,
                typein,
            } => NodeKind::Button {
                text,
                msg: msg.map(&f),
                key,
                bstyle,
                typein: typein.map(|(limit, mapper)| {
                    let f = f.clone();
                    let mapper: TypeInMapper<Action<ParentMsg>> =
                        Arc::new(move |text| f(mapper(text)));
                    (limit, mapper)
                }),
            },
            NodeKind::Empty => NodeKind::Empty,
        };

        Node {
            kind,
            style: self.style,
            always_on: self.always_on,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    enum TestMsg {
        Click,
    }

    #[derive(Debug, Clone, PartialEq)]
    enum ParentMsg {
        Child(TestMsg),
    }

    #[test]
    fn tree_building_filters_optional_children_and_ignores_invalid_modifiers() {
        let container: Node<TestMsg> = Node::container().with_children([
            Some(Node::text("a", BtnStyle::default()).key("k1")),
            None,
            Some(Node::text("b", BtnStyle::default())),
            false.then(|| Node::text("hidden", BtnStyle::default())),
            Some(Node::text("c", BtnStyle::default())),
        ]);

        match container.kind {
            NodeKind::Container {
                children: Some(children),
                visible: false,
                ..
            } => {
                let texts: Vec<_> = children
                    .iter()
                    .map(|child| match &child.kind {
                        NodeKind::Button { text, .. } => text.as_str(),
                        _ => panic!("expected text button"),
                    })
                    .collect();
                assert_eq!(texts, ["a", "b", "c"]);
                assert!(matches!(
                    &children[0].kind,
                    NodeKind::Button { key: Some(k), .. } if k == "k1"
                ));
            },
            _ => panic!("expected invisible container with children"),
        }

        // with_child on a button and key on a container are no-ops.
        let btn: Node<TestMsg> =
            Node::text("btn", BtnStyle::default()).with_child(Node::text("x", BtnStyle::default()));
        assert!(matches!(btn.kind, NodeKind::Button { .. }));
        let cont: Node<TestMsg> = Node::container().key("ignored");
        assert!(matches!(
            cont.kind,
            NodeKind::Container { children: None, .. }
        ));
    }

    #[test]
    fn map_transforms_messages_across_a_mixed_tree() {
        let dark = BtnStyle::default().dark();
        let tree: Node<TestMsg> = Node::background(dark)
            .with_child(Node::clickable("go", BtnStyle::default(), TestMsg::Click))
            .with_child(Node::text("label", BtnStyle::default()))
            .with_child(Node::empty())
            .with_child(Node::container());

        let mapped: Node<ParentMsg> = tree.map(ParentMsg::Child);
        match mapped.kind {
            NodeKind::Container {
                visible: true,
                bstyle,
                children: Some(children),
            } => {
                assert_eq!(bstyle, dark);
                assert_eq!(children.len(), 4);
                assert!(matches!(
                    &children[0].kind,
                    NodeKind::Button {
                        msg: Some(Action::Own(ParentMsg::Child(TestMsg::Click))),
                        ..
                    }
                ));
                assert!(matches!(
                    &children[1].kind,
                    NodeKind::Button { msg: None, .. }
                ));
                assert!(matches!(children[2].kind, NodeKind::Empty));
                assert!(matches!(
                    children[3].kind,
                    NodeKind::Container {
                        children: None,
                        visible: false,
                        ..
                    }
                ));
            },
            _ => panic!("expected visible container with mapped children"),
        }
    }

    #[test]
    #[cfg(any(feature = "ui-flexbox", feature = "ui-grid"))]
    fn composite_helpers_compose_without_clobbering() {
        let node: Node<TestMsg> = Node::container()
            .w(50.0)
            .mx(10.0)
            .py(4.0)
            .gap(3.0)
            .gap_x(5.0)
            .h(20.0);

        let style = node.style.unwrap();
        assert_eq!(style.size.width, taffy::Dimension::length(50.0));
        assert_eq!(style.size.height, taffy::Dimension::length(20.0));
        assert_eq!(style.gap.width, taffy::LengthPercentage::length(5.0));
        assert_eq!(style.gap.height, taffy::LengthPercentage::length(3.0));
        assert_eq!(style.margin.left, taffy::LengthPercentageAuto::length(10.0));
        assert_eq!(
            style.margin.right,
            taffy::LengthPercentageAuto::length(10.0)
        );
        assert_eq!(style.padding.top, taffy::LengthPercentage::length(4.0));
        assert_eq!(style.padding.bottom, taffy::LengthPercentage::length(4.0));
    }
}
