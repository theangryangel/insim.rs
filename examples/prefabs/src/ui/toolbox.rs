use insim::{core::heading::ObjectHeading, insim::BtnStyle};
use insim_extra::ui::{self, Child, Component, Effects, Ui};

use super::scroll_list;
use crate::{Command, SpawnAction, State, tools};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    Build,
    Edit,
    View,
    Teleport,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum BuildTool {
    #[default]
    Linear,
    Radial,
    Spline,
    Ramp,
    Grid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Param {
    SplineSpacing,
    GridWidth,
    GridRows,
    GridColSpacing,
    GridRowSpacing,
    GridLateralOffset,
    NudgeDistance,
    LinearCount,
    LinearSpacing,
    LinearStepZ,
    RadialCount,
    RadialRadius,
    RadialArc,
}

#[derive(Debug, Clone)]
pub(crate) enum ToolboxMsg {
    ToggleMenuHidden,
    TogglePrefabDialog,
    SelectTab(Tab),
    SelectBuild(BuildTool),
    SetParam(Param, String),
    ReloadYaml,
    SavePrefab(String),
    SpawnPrefab(usize),
    TextInput(tools::text::TextKind, String),
    RotateInput(String),
    RotateEachInput(String),
    ParallelOffsetInput(String),
    Flip180,
    MatchHeading,
    SnapHeadingsInput(String),
    Straighten,
    ReplaceWithFirst,
    BuildSpline,
    RebuildSpline,
    ToggleRampLengthMode,
    BuildRamp,
    RebuildRamp,
    CycleGridMode,
    BuildGrid,
    Nudge(ObjectHeading),
    NudgeZ(f64),
    LevelZ,
    DropToGround,
    JiggleSelection,
    ReverseJiggle,
    Mirror(tools::transform::MirrorAxis),
    BuildLinearArray,
    RebuildLinearArray,
    BuildRadialArray,
    RebuildRadialArray,
    ToggleTopDown,
    ToggleSideView,
    RotateCamera90,
    ToggleCompass,
    ToggleSelectionInfo,
    Undo,
}

#[derive(Debug, Default)]
pub(crate) struct Toolbox {
    menu_hidden: bool,
    prefab_dialog_open: bool,
    tab: Tab,
    build_tool: BuildTool,
}

impl Component for Toolbox {
    type Msg = ToolboxMsg;
    type Out = ToolboxMsg;
    type Props<'a> = &'a State;

    fn update(&mut self, msg: ToolboxMsg) -> Effects<ToolboxMsg, ToolboxMsg> {
        match msg {
            ToolboxMsg::ToggleMenuHidden => {
                self.menu_hidden = !self.menu_hidden;
                if self.menu_hidden {
                    self.prefab_dialog_open = false;
                }
            },
            ToolboxMsg::TogglePrefabDialog => {
                self.prefab_dialog_open = !self.prefab_dialog_open;
            },
            ToolboxMsg::SelectTab(tab) => {
                self.tab = tab;
                return Effects::new().emit(ToolboxMsg::SelectTab(tab));
            },
            ToolboxMsg::SelectBuild(tool) => self.build_tool = tool,
            ToolboxMsg::SpawnPrefab(idx) => {
                self.prefab_dialog_open = false;
                return Effects::new().emit(ToolboxMsg::SpawnPrefab(idx));
            },
            other => return Effects::new().emit(other),
        }
        Effects::none()
    }

    fn render(&self, state: &State, ui: &mut Ui<'_, ToolboxMsg>) -> ui::Node<ToolboxMsg> {
        if !state.ui_visible {
            return ui::empty();
        }
        if self.menu_hidden {
            return ui::col([hide_button(true)]).w(170).pt(7).items_end();
        }

        let body = match self.tab {
            Tab::Build => build_tab(state, self.build_tool, self.prefab_dialog_open),
            Tab::Edit => edit_tab(state),
            Tab::View => view_tab(state),
            Tab::Teleport => teleport_tab(state),
        };

        ui::container()
            .flex()
            .flex_col()
            .w(170)
            .pt(7)
            .items_end()
            .with_child(
                state
                    .compass_text
                    .as_ref()
                    .map(|t| ui::text(t, BtnStyle::style_readonly()).size(48, 5)),
            )
            .with_child(header_row(state))
            .with_child(tab_bar(self.tab))
            .with_child(body.w(48))
            .with_child(self.prefab_dialog_open.then(|| prefab_dialog(state, ui)))
    }
}

fn btn_style(enabled: bool) -> BtnStyle {
    if enabled {
        BtnStyle::style_interactive()
    } else {
        BtnStyle::style_unavailable()
    }
}

fn active_style(active: bool) -> BtnStyle {
    if active {
        BtnStyle::style_active()
    } else {
        BtnStyle::style_interactive()
    }
}

fn hide_button(hidden: bool) -> ui::Node<ToolboxMsg> {
    let label = if hidden { "\u{25bc}" } else { "\u{25b2}" };
    ui::clickable(label, active_style(hidden), ToolboxMsg::ToggleMenuHidden)
        .key("hide-menu")
        .square(5)
}

fn grow_btn(label: impl Into<String>, style: BtnStyle, msg: ToolboxMsg) -> ui::Node<ToolboxMsg> {
    ui::clickable(label, style, msg).flex_grow(1).h(5)
}

fn grow_typein<F>(
    label: impl Into<String>,
    style: BtnStyle,
    limit: u8,
    mapper: F,
) -> ui::Node<ToolboxMsg>
where
    F: Fn(String) -> ToolboxMsg + Send + Sync + 'static,
{
    ui::typein(label, style, limit, mapper).flex_grow(1).h(5)
}

fn param_field(state: &State, param: Param) -> ui::Node<ToolboxMsg> {
    let (label, limit) = match param {
        Param::SplineSpacing => (format!("Spacing ({:.1}m)", state.spline_spacing_metres), 16),
        Param::GridWidth => (format!("Width ({})", state.grid.width), 8),
        Param::GridRows => (format!("Rows ({})", state.grid.rows), 8),
        Param::GridColSpacing => (format!("Col Sp ({:.1}m)", state.grid.col_spacing), 8),
        Param::GridRowSpacing => (format!("Row Sp ({:.1}m)", state.grid.row_spacing), 8),
        Param::GridLateralOffset => (format!("Lateral ({:.1}m)", state.grid.lateral_offset), 8),
        Param::NudgeDistance => (
            format!("Nudge Dist ({:.2}m)", state.nudge_distance_metres),
            16,
        ),
        Param::LinearCount => (format!("Count ({})", state.linear.count), 8),
        Param::LinearSpacing => (format!("Spacing ({:.1}m)", state.linear.spacing_metres), 16),
        Param::LinearStepZ => (format!("Step Z ({:.2}m)", state.linear.step_z_metres), 16),
        Param::RadialCount => (format!("Count ({})", state.radial.count), 8),
        Param::RadialRadius => (format!("Radius ({:.1}m)", state.radial.radius_metres), 16),
        Param::RadialArc => (format!("Arc ({:.0}\u{00b0})", state.radial.arc_degrees), 16),
    };
    grow_typein(label, BtnStyle::style_interactive(), limit, move |s| {
        ToolboxMsg::SetParam(param, s)
    })
}

fn header_row(state: &State) -> ui::Node<ToolboxMsg> {
    let sel_text = if state.display_selection_info {
        format!("Sel: {}", state.selection.len())
    } else {
        String::new()
    };

    ui::row([
        ui::text(sel_text, BtnStyle::style_readonly())
            .flex_grow(1)
            .h(5),
        ui::clickable(
            "Undo",
            btn_style(!state.undo_stack.is_empty()),
            ToolboxMsg::Undo,
        )
        .size(11, 5),
        hide_button(false),
    ])
    .w(48)
}

fn tab_bar(active: Tab) -> ui::Node<ToolboxMsg> {
    ui::row(
        [
            ("Build", Tab::Build),
            ("Edit", Tab::Edit),
            ("View", Tab::View),
            ("Teleport", Tab::Teleport),
        ]
        .map(|(label, tab)| {
            grow_btn(
                label,
                active_style(active == tab),
                ToolboxMsg::SelectTab(tab),
            )
        }),
    )
    .w(48)
}

fn prefab_dialog(state: &State, ui: &mut Ui<'_, ToolboxMsg>) -> ui::Node<ToolboxMsg> {
    const WIDTH: u16 = 80;
    const INNER: u16 = WIDTH - 2;

    let heading = ui::row([
        ui::text("Prefabs", BtnStyle::default().yellow().align_left())
            .flex_grow(1)
            .h(5),
        ui::text(
            format!("{} items", state.prefabs.entries.len()),
            BtnStyle::default().white().align_right(),
        )
        .size(16, 5),
    ])
    .w(INNER)
    .gap(1)
    .mb(1);

    let list = ui
        .child(
            Child::with_props(
                scroll_list::ScrollListProps {
                    items: &state.prefabs.entries,
                    label: |entry| &entry.name,
                },
                scroll_list::ScrollList::<tools::prefabs::PrefabEntry>::default,
            )
            .on(ToolboxMsg::SpawnPrefab),
        )
        .w(INNER);

    let footer = ui::row([
        ui::clickable(
            "Reload",
            BtnStyle::default().dark().white(),
            ToolboxMsg::ReloadYaml,
        )
        .size(20, 5),
        ui::clickable(
            "Close",
            BtnStyle::default().dark().green(),
            ToolboxMsg::TogglePrefabDialog,
        )
        .flex_grow(1)
        .h(5),
    ])
    .w(INNER)
    .gap(1)
    .mt(1);

    let panel = ui::background(BtnStyle::default().light())
        .w(WIDTH)
        .flex()
        .flex_col()
        .p(1)
        .with_child(heading)
        .with_child(list)
        .with_child(footer);

    ui::container()
        .position_fixed()
        .inset(0)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .with_child(panel)
}

fn edit_tab(state: &State) -> ui::Node<ToolboxMsg> {
    let has_sel = !state.selection.is_empty();
    let sel = btn_style(has_sel);
    let nudge = |label: &'static str, heading: ObjectHeading| {
        grow_btn(label, sel, ToolboxMsg::Nudge(heading))
    };

    ui::col([
        ui::row([
            grow_typein("Rotate (deg)", sel, 16, ToolboxMsg::RotateInput),
            grow_typein("Rot Each (deg)", sel, 16, ToolboxMsg::RotateEachInput),
        ]),
        ui::typein(
            "Parallel Copy (m)",
            sel,
            16,
            ToolboxMsg::ParallelOffsetInput,
        )
        .block()
        .h(5),
        ui::row([
            grow_btn(
                "Mirror X",
                sel,
                ToolboxMsg::Mirror(tools::transform::MirrorAxis::X),
            ),
            grow_btn(
                "Mirror Y",
                sel,
                ToolboxMsg::Mirror(tools::transform::MirrorAxis::Y),
            ),
        ]),
        ui::row([
            grow_btn("Jiggle", sel, ToolboxMsg::JiggleSelection),
            grow_btn(
                "Rev Jiggle",
                btn_style(has_sel && !state.last_jiggle_deltas.is_empty()),
                ToolboxMsg::ReverseJiggle,
            ),
        ]),
        ui::row([
            grow_btn("Flip 180\u{00b0}", sel, ToolboxMsg::Flip180),
            grow_btn("Match Hdg", sel, ToolboxMsg::MatchHeading),
            grow_typein("Snap (deg)", sel, 8, ToolboxMsg::SnapHeadingsInput),
        ]),
        ui::row([
            grow_btn("Straighten", sel, ToolboxMsg::Straighten),
            grow_btn("Replace w/ 1st", sel, ToolboxMsg::ReplaceWithFirst),
        ]),
        ui::row([param_field(state, Param::NudgeDistance)]),
        ui::row([
            grow_btn("Down (-Z)", sel, ToolboxMsg::NudgeZ(-1.0)),
            nudge("N", ObjectHeading::NORTH),
            grow_btn("Up (+Z)", sel, ToolboxMsg::NudgeZ(1.0)),
        ]),
        ui::row([
            nudge("W", ObjectHeading::WEST),
            ui::text(" ", BtnStyle::style_unavailable())
                .flex_grow(1)
                .h(5),
            nudge("E", ObjectHeading::EAST),
        ]),
        ui::row([
            grow_btn("Drop Ground", sel, ToolboxMsg::DropToGround),
            nudge("S", ObjectHeading::SOUTH),
            grow_btn("Level Z", sel, ToolboxMsg::LevelZ),
        ]),
    ])
}

fn build_tab(state: &State, tool: BuildTool, dialog_open: bool) -> ui::Node<ToolboxMsg> {
    let has_sel = !state.selection.is_empty();
    let sel = btn_style(has_sel);
    let interactive = BtnStyle::style_interactive();
    let prefabs_style = if dialog_open {
        BtnStyle::style_active()
    } else {
        sel
    };
    let save_style = if has_sel {
        BtnStyle::default().green().light()
    } else {
        BtnStyle::style_unavailable()
    };

    let quick_place = ui::col([
        ui::row([
            grow_btn(
                format!("Prefabs ({})", state.prefabs.entries.len()),
                prefabs_style,
                ToolboxMsg::TogglePrefabDialog,
            ),
            grow_typein("Save Selection", save_style, 64, ToolboxMsg::SavePrefab),
        ]),
        ui::row([
            grow_typein("Paint Text", interactive, 64, |s| {
                ToolboxMsg::TextInput(tools::text::TextKind::Painted, s)
            }),
            grow_typein("Signs Text", interactive, 64, |s| {
                ToolboxMsg::TextInput(tools::text::TextKind::Sign, s)
            }),
        ]),
    ]);

    let selector = ui::row(
        [
            ("Linear", BuildTool::Linear),
            ("Radial", BuildTool::Radial),
            ("Spline", BuildTool::Spline),
            ("Ramp", BuildTool::Ramp),
            ("Grid", BuildTool::Grid),
        ]
        .map(|(label, t)| grow_btn(label, active_style(tool == t), ToolboxMsg::SelectBuild(t))),
    );

    let panel = match tool {
        BuildTool::Linear => ui::col([
            ui::row([param_field(state, Param::LinearCount)]),
            ui::row([param_field(state, Param::LinearSpacing)]),
            ui::row([param_field(state, Param::LinearStepZ)]),
            ui::row([
                grow_btn("Build Array", sel, ToolboxMsg::BuildLinearArray),
                grow_btn(
                    "Rebuild Array",
                    btn_style(state.last_linear_source.is_some()),
                    ToolboxMsg::RebuildLinearArray,
                ),
            ]),
        ]),
        BuildTool::Radial => ui::col([
            ui::row([param_field(state, Param::RadialCount)]),
            ui::row([param_field(state, Param::RadialRadius)]),
            ui::row([param_field(state, Param::RadialArc)]),
            ui::row([
                grow_btn("Build Array", sel, ToolboxMsg::BuildRadialArray),
                grow_btn(
                    "Rebuild Array",
                    btn_style(state.last_radial_source.is_some()),
                    ToolboxMsg::RebuildRadialArray,
                ),
            ]),
        ]),
        BuildTool::Spline => ui::col([
            ui::row([param_field(state, Param::SplineSpacing)]),
            ui::row([
                grow_btn("Build Spline", sel, ToolboxMsg::BuildSpline),
                grow_btn(
                    "Rebuild Spline",
                    btn_style(state.last_spline_source.is_some()),
                    ToolboxMsg::RebuildSpline,
                ),
            ]),
        ]),
        BuildTool::Ramp => {
            let report = tools::ramp::analyze(&state.selection, state.ramp);
            let mode_label = match state.ramp.length_mode {
                tools::ramp::LengthMode::Auto => {
                    format!("Lengths: Auto (W:{}m)", report.width_metres)
                },
                tools::ramp::LengthMode::Fixed => format!(
                    "Lengths: Fixed ({}x{}m)",
                    report.width_metres, report.fixed_length_metres
                ),
            };
            let status_style = if state.selection.len() < 2 {
                BtnStyle::style_readonly()
            } else {
                match report.severity {
                    tools::ramp::Severity::Ok => BtnStyle::default().light().green(),
                    tools::ramp::Severity::Warn => BtnStyle::default().light().yellow(),
                    tools::ramp::Severity::Error => BtnStyle::default().light().red(),
                }
            };
            let can_build = state.selection.len() >= 2 && report.piece_count > 0;

            ui::container()
                .flex()
                .flex_col()
                .with_child(
                    ui::clickable(
                        mode_label,
                        BtnStyle::style_active(),
                        ToolboxMsg::ToggleRampLengthMode,
                    )
                    .h(5),
                )
                .with_child(ui::text(report.summary, status_style).h(5))
                .with_child(report.warning.map(|w| ui::text(w, status_style).h(5)))
                .with_child(ui::row([
                    grow_btn("Build Ramp", btn_style(can_build), ToolboxMsg::BuildRamp),
                    grow_btn(
                        "Rebuild Ramp",
                        btn_style(state.last_ramp_source.is_some()),
                        ToolboxMsg::RebuildRamp,
                    ),
                ]))
        },
        BuildTool::Grid => {
            let mode_label = match state.grid.mode {
                tools::grid::GridMode::StartGrid => "Mode: Start Grid",
                tools::grid::GridMode::Pit => "Mode: Pit",
                tools::grid::GridMode::PitBox => "Mode: Pit Box",
            };
            ui::col([
                ui::clickable(
                    mode_label,
                    BtnStyle::style_active(),
                    ToolboxMsg::CycleGridMode,
                )
                .h(5),
                ui::row([
                    param_field(state, Param::GridWidth),
                    param_field(state, Param::GridRows),
                ]),
                ui::row([
                    param_field(state, Param::GridColSpacing),
                    param_field(state, Param::GridRowSpacing),
                ]),
                ui::row([param_field(state, Param::GridLateralOffset)]),
                ui::clickable("Build Grid", sel, ToolboxMsg::BuildGrid).h(5),
            ])
        },
    };

    ui::col([quick_place, selector, panel])
}

fn view_tab(state: &State) -> ui::Node<ToolboxMsg> {
    let sel = btn_style(!state.selection.is_empty());
    ui::col([
        ui::row([
            grow_btn("Top Down", sel, ToolboxMsg::ToggleTopDown),
            grow_btn("Side View", sel, ToolboxMsg::ToggleSideView),
            ui::clickable(
                "+90\u{00b0}",
                BtnStyle::style_interactive(),
                ToolboxMsg::RotateCamera90,
            )
            .size(10, 5),
        ]),
        ui::clickable(
            if state.compass_visible {
                "Compass: On"
            } else {
                "Compass: Off"
            },
            active_style(state.compass_visible),
            ToolboxMsg::ToggleCompass,
        )
        .h(5),
        ui::clickable(
            if state.display_selection_info {
                "Selected Objects: Yes"
            } else {
                "Selected Objects: No"
            },
            active_style(state.display_selection_info),
            ToolboxMsg::ToggleSelectionInfo,
        )
        .h(5),
    ])
}

fn teleport_tab(state: &State) -> ui::Node<ToolboxMsg> {
    let (label, style) = if state.local_plid.is_some() {
        (
            "Press O (no sel) to teleport",
            BtnStyle::default().light().green(),
        )
    } else {
        ("Join track to teleport", BtnStyle::style_readonly())
    };
    ui::col([ui::text(label, style).h(5)])
}

fn parse_f64(input: &str, name: &str, check: impl Fn(f64) -> bool, err_msg: &str) -> Option<f64> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        tracing::warn!("{name} skipped: input is empty");
        return None;
    }
    match trimmed.parse::<f64>() {
        Ok(value) if value.is_finite() && check(value) => Some(value),
        Ok(_) => {
            tracing::warn!("{name} skipped: {err_msg}");
            None
        },
        Err(_) => {
            tracing::warn!("{name} skipped: input is not a number");
            None
        },
    }
}

fn parse_usize(input: &str, name: &str, min: usize) -> Option<usize> {
    match input.trim().parse::<usize>() {
        Ok(value) if value >= min => Some(value),
        Ok(_) => {
            tracing::warn!("{name} skipped: must be at least {min}");
            None
        },
        Err(_) => {
            tracing::warn!("{name} skipped: not a valid integer");
            None
        },
    }
}

fn apply_param(state: &mut State, param: Param, input: &str) {
    match param {
        Param::SplineSpacing => {
            if let Some(v) = parse_f64(input, "spline spacing", |v| v > 0.0, "must be > 0") {
                state.spline_spacing_metres = v;
            }
        },
        Param::GridWidth => {
            if let Some(v) = parse_usize(input, "grid width", 1) {
                state.grid.width = v;
            }
        },
        Param::GridRows => {
            if let Some(v) = parse_usize(input, "grid rows", 1) {
                state.grid.rows = v;
            }
        },
        Param::GridColSpacing => {
            if let Some(v) = parse_f64(input, "grid col spacing", |v| v > 0.0, "must be > 0") {
                state.grid.col_spacing = v;
            }
        },
        Param::GridRowSpacing => {
            if let Some(v) = parse_f64(input, "grid row spacing", |v| v > 0.0, "must be > 0") {
                state.grid.row_spacing = v;
            }
        },
        Param::GridLateralOffset => {
            if let Some(v) = parse_f64(input, "grid lateral", |_| true, "must be finite") {
                state.grid.lateral_offset = v;
            }
        },
        Param::NudgeDistance => {
            if let Some(v) = parse_f64(input, "nudge distance", |v| v > 0.0, "must be > 0") {
                state.nudge_distance_metres = v;
            }
        },
        Param::LinearCount => {
            if let Some(v) = parse_usize(input, "linear count", 2) {
                state.linear.count = v;
            }
        },
        Param::LinearSpacing => {
            if let Some(v) = parse_f64(input, "linear spacing", |v| v != 0.0, "must be non-zero") {
                state.linear.spacing_metres = v;
            }
        },
        Param::LinearStepZ => {
            if let Some(v) = parse_f64(input, "linear step Z", |_| true, "must be finite") {
                state.linear.step_z_metres = v;
            }
        },
        Param::RadialCount => {
            if let Some(v) = parse_usize(input, "radial count", 2) {
                state.radial.count = v;
            }
        },
        Param::RadialRadius => {
            if let Some(v) = parse_f64(input, "radial radius", |v| v > 0.0, "must be > 0") {
                state.radial.radius_metres = v;
            }
        },
        Param::RadialArc => {
            if let Some(v) = parse_f64(input, "radial arc", |v| v != 0.0, "must be non-zero") {
                state.radial.arc_degrees = v;
            }
        },
    }
}

fn spawn_result(
    res: anyhow::Result<Vec<insim::insim::ObjectInfo>>,
    label: &'static str,
) -> Option<Command> {
    match res {
        Ok(objects) => Some(Command::SpawnObjects {
            objects,
            action: SpawnAction::ReplaceSelection,
            label,
        }),
        Err(err) => {
            tracing::warn!("{label} skipped: {err}");
            None
        },
    }
}

pub(super) fn reduce(state: &mut State, msg: ToolboxMsg) -> Option<Command> {
    match msg {
        ToolboxMsg::ToggleMenuHidden
        | ToolboxMsg::TogglePrefabDialog
        | ToolboxMsg::SelectBuild(_) => None,
        ToolboxMsg::SelectTab(tab) => {
            state.teleport_on_o = tab == Tab::Teleport;
            None
        },
        ToolboxMsg::SetParam(param, input) => {
            apply_param(state, param, &input);
            None
        },
        ToolboxMsg::SpawnPrefab(idx) => {
            (idx < state.prefabs.entries.len()).then_some(Command::SpawnPrefab(idx))
        },
        ToolboxMsg::ReloadYaml => Some(Command::ReloadPrefabs),
        ToolboxMsg::SavePrefab(name) => Some(Command::SavePrefabs(name.trim().to_string())),
        ToolboxMsg::TextInput(kind, text) => {
            let text = text.trim();
            (!text.is_empty()).then(|| Command::SpawnText {
                text: text.to_string(),
                kind,
            })
        },
        ToolboxMsg::BuildSpline => {
            let cmd = spawn_result(
                tools::spline_distrib::build(&state.selection, state.spline_spacing_metres, None),
                "spline distribution",
            );
            if cmd.is_some() {
                state.last_spline_source = Some(state.selection.clone());
            }
            cmd
        },
        ToolboxMsg::RebuildSpline => {
            let source = state.last_spline_source.as_deref()?;
            spawn_result(
                tools::spline_distrib::build(source, state.spline_spacing_metres, None),
                "rebuild spline",
            )
        },
        ToolboxMsg::ParallelOffsetInput(input) => {
            let v = parse_f64(&input, "parallel offset", |v| v != 0.0, "must be non-zero")?;
            match tools::transform::offset_parallel(&state.selection, v) {
                Ok(objects) => Some(Command::SpawnObjects {
                    objects,
                    action: SpawnAction::AddNew,
                    label: "parallel copy",
                }),
                Err(err) => {
                    tracing::warn!("parallel copy skipped: {err}");
                    None
                },
            }
        },
        ToolboxMsg::Flip180 => spawn_result(
            tools::transform::rotate_each(&state.selection, 180.0),
            "flip 180",
        ),
        ToolboxMsg::MatchHeading => spawn_result(
            tools::transform::match_first_heading(&state.selection),
            "match heading",
        ),
        ToolboxMsg::SnapHeadingsInput(input) => {
            let v = parse_f64(
                &input,
                "snap",
                |v| v > 0.0 && v <= 180.0,
                "must be in (0, 180]",
            )?;
            spawn_result(
                tools::transform::snap_headings(&state.selection, v),
                "snap headings",
            )
        },
        ToolboxMsg::Straighten => {
            spawn_result(tools::transform::straighten(&state.selection), "straighten")
        },
        ToolboxMsg::ReplaceWithFirst => spawn_result(
            tools::transform::replace_with_first(&state.selection),
            "replace with first",
        ),
        ToolboxMsg::RotateInput(input) => {
            let v = parse_f64(&input, "rotation", |_| true, "must be finite")?;
            spawn_result(tools::transform::rotate(&state.selection, v), "rotation")
        },
        ToolboxMsg::RotateEachInput(input) => {
            let v = parse_f64(&input, "rotate each", |_| true, "must be finite")?;
            spawn_result(
                tools::transform::rotate_each(&state.selection, v),
                "rotate each",
            )
        },
        ToolboxMsg::ToggleRampLengthMode => {
            state.ramp.length_mode = state.ramp.length_mode.toggled();
            None
        },
        ToolboxMsg::BuildRamp => match tools::ramp::build(&state.selection, state.ramp) {
            Ok(objects) => {
                state.last_ramp_source = Some(state.selection.clone());
                Some(Command::SpawnObjects {
                    objects,
                    action: SpawnAction::ReplaceInterior,
                    label: "ramp",
                })
            },
            Err(err) => {
                tracing::warn!("ramp skipped: {err}");
                None
            },
        },
        ToolboxMsg::RebuildRamp => {
            let source = state.last_ramp_source.as_deref()?;
            spawn_result(tools::ramp::build(source, state.ramp), "rebuild ramp")
        },
        ToolboxMsg::CycleGridMode => {
            state.grid.mode = state.grid.mode.cycled();
            None
        },
        ToolboxMsg::BuildGrid => {
            spawn_result(tools::grid::build(&state.selection, state.grid), "grid")
        },
        ToolboxMsg::Nudge(heading) => Some(Command::SpawnObjects {
            objects: tools::nudge::nudge(&state.selection, heading, state.nudge_distance_metres),
            action: SpawnAction::ReplaceSelection,
            label: "nudge",
        }),
        ToolboxMsg::NudgeZ(sign) => Some(Command::SpawnObjects {
            objects: tools::nudge::nudge_z(&state.selection, sign * state.nudge_distance_metres),
            action: SpawnAction::ReplaceSelection,
            label: "nudge Z",
        }),
        ToolboxMsg::LevelZ => Some(Command::SpawnObjects {
            objects: tools::nudge::level_z(&state.selection),
            action: SpawnAction::ReplaceSelection,
            label: "level Z",
        }),
        ToolboxMsg::DropToGround => Some(Command::DropToGround),
        ToolboxMsg::JiggleSelection => {
            if state.selection.is_empty() {
                return None;
            }
            let (objects, deltas) = tools::jiggle::jiggle(&state.selection, 5.0, 3.5);
            state.last_jiggle_deltas = deltas;
            Some(Command::SpawnObjects {
                objects,
                action: SpawnAction::ReplaceSelection,
                label: "jiggle",
            })
        },
        ToolboxMsg::ReverseJiggle => {
            if state.selection.is_empty() || state.last_jiggle_deltas.is_empty() {
                return None;
            }
            Some(Command::SpawnObjects {
                objects: tools::jiggle::reverse(&state.selection, &state.last_jiggle_deltas),
                action: SpawnAction::ReplaceSelection,
                label: "reverse jiggle",
            })
        },
        ToolboxMsg::Mirror(axis) => {
            spawn_result(tools::transform::mirror(&state.selection, axis), "mirror")
        },
        ToolboxMsg::BuildLinearArray => {
            let cmd = spawn_result(
                tools::linear_array::build(&state.selection, state.linear),
                "linear array",
            );
            if cmd.is_some() {
                state.last_linear_source = Some(state.selection.clone());
            }
            cmd
        },
        ToolboxMsg::RebuildLinearArray => {
            let source = state.last_linear_source.as_deref()?;
            spawn_result(
                tools::linear_array::build(source, state.linear),
                "rebuild linear array",
            )
        },
        ToolboxMsg::BuildRadialArray => {
            let cmd = spawn_result(
                tools::radial_array::build(&state.selection, state.radial),
                "radial array",
            );
            if cmd.is_some() {
                state.last_radial_source = Some(state.selection.clone());
            }
            cmd
        },
        ToolboxMsg::RebuildRadialArray => {
            let source = state.last_radial_source.as_deref()?;
            spawn_result(
                tools::radial_array::build(source, state.radial),
                "rebuild radial array",
            )
        },
        ToolboxMsg::ToggleTopDown => {
            if state.selection.is_empty() {
                return None;
            }
            state.camera_view = Some(tools::camera::CameraView::TopDown);
            state.camera_rotation_steps = 0;
            tools::camera::get_top_down_view(&state.selection, &state.last_cpp, 0)
                .map(Command::CameraMove)
        },
        ToolboxMsg::ToggleSideView => {
            if state.selection.is_empty() {
                return None;
            }
            state.camera_view = Some(tools::camera::CameraView::SideView);
            state.camera_rotation_steps = 0;
            tools::camera::get_side_view(&state.selection, &state.last_cpp, 0)
                .map(Command::CameraMove)
        },
        ToolboxMsg::RotateCamera90 => {
            state.camera_rotation_steps = (state.camera_rotation_steps + 1) % 4;
            let cpp = match (state.camera_view, state.selection.is_empty()) {
                (Some(tools::camera::CameraView::TopDown), false) => {
                    tools::camera::get_top_down_view(
                        &state.selection,
                        &state.last_cpp,
                        state.camera_rotation_steps,
                    )
                },
                (Some(tools::camera::CameraView::SideView), false) => tools::camera::get_side_view(
                    &state.selection,
                    &state.last_cpp,
                    state.camera_rotation_steps,
                ),
                _ => Some(tools::camera::rotate_heading_90(&state.last_cpp)),
            };
            cpp.map(Command::CameraMove)
        },
        ToolboxMsg::ToggleCompass => {
            state.compass_visible = !state.compass_visible;
            if !state.compass_visible {
                state.compass_text = None;
            }
            None
        },
        ToolboxMsg::ToggleSelectionInfo => {
            state.display_selection_info = !state.display_selection_info;
            None
        },
        ToolboxMsg::Undo => Some(Command::Undo),
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, time::Instant};

    use insim::{
        Packet,
        identifiers::ConnectionId,
        insim::{Btc, Cpp, ObjectInfo},
    };
    use insim_extra::ui::{Screen, id_pool::ClickIdPool};

    use super::*;
    use crate::tools::test_obj;

    fn test_state(selection: Vec<ObjectInfo>) -> State {
        State {
            prefabs: tools::prefabs::Prefabs {
                dir: PathBuf::new(),
                entries: Vec::new(),
            },
            selection,
            ui_visible: true,
            display_selection_info: true,
            nudge_distance_metres: 1.0,
            radial: tools::radial_array::BuildConfig::default(),
            last_radial_source: None,
            linear: tools::linear_array::BuildConfig::default(),
            last_linear_source: None,
            spline_spacing_metres: 4.0,
            last_spline_source: None,
            ramp: tools::ramp::BuildConfig::default(),
            last_ramp_source: None,
            grid: tools::grid::BuildConfig::default(),
            compass_visible: false,
            compass_text: None,
            last_cpp: Cpp::default(),
            last_cursor: None,
            local_plid: None,
            teleport_on_o: false,
            camera_view: None,
            camera_rotation_steps: 0,
            last_jiggle_deltas: Vec::new(),
            undo_stack: Vec::new(),
        }
    }

    #[test]
    fn hide_button_toggles_menu() {
        let state = test_state(vec![test_obj(0.0, 0.0, 0, ObjectHeading::NORTH)]);
        let mut screen = Screen::<ToolboxMsg>::new(ConnectionId::LOCAL);
        let mut pool = ClickIdPool::new();
        let draw = |s: &mut Screen<ToolboxMsg>, p: &mut ClickIdPool| {
            s.render(p, Instant::now(), |ui| {
                Some(ui.child(Child::with_props(&state, Toolbox::default).on(|m| m)))
            })
        };

        let pkts = draw(&mut screen, &mut pool);
        let hide_id = pkts
            .iter()
            .find_map(|p| match p {
                Packet::Btn(b) if b.text == "\u{25b2}" => Some(b.clickid),
                _ => None,
            })
            .unwrap();

        let _ = screen.handle(
            &Packet::Btc(Btc {
                ucid: ConnectionId::LOCAL,
                clickid: hide_id,
                ..Default::default()
            }),
            &mut pool,
        );
        let hidden: Vec<_> = draw(&mut screen, &mut pool)
            .into_iter()
            .filter_map(|p| match p {
                Packet::Btn(b) => Some(b),
                _ => None,
            })
            .collect();
        assert_eq!(hidden.len(), 1);

        let _ = screen.handle(
            &Packet::Btc(Btc {
                ucid: ConnectionId::LOCAL,
                clickid: hidden[0].clickid,
                ..Default::default()
            }),
            &mut pool,
        );
        assert!(
            draw(&mut screen, &mut pool)
                .iter()
                .filter(|p| matches!(p, Packet::Btn(_)))
                .count()
                > 5
        );
    }

    #[test]
    fn array_rebuild_reuses_original_seed() {
        let mut state = test_state(vec![test_obj(0.0, 0.0, 0, ObjectHeading::NORTH)]);
        state.radial.count = 4;

        let Some(Command::SpawnObjects { objects: built, .. }) =
            reduce(&mut state, ToolboxMsg::BuildRadialArray)
        else {
            panic!("expected SpawnObjects");
        };
        state.selection = built;

        // Tweaking count and rebuilding must reuse the 1-object seed (6), not 4 * 6 = 24.
        let _ = reduce(
            &mut state,
            ToolboxMsg::SetParam(Param::RadialCount, "6".into()),
        );
        let Some(Command::SpawnObjects {
            objects: rebuilt, ..
        }) = reduce(&mut state, ToolboxMsg::RebuildRadialArray)
        else {
            panic!("expected SpawnObjects");
        };
        assert_eq!(rebuilt.len(), 6);

        state.selection = vec![test_obj(0.0, 0.0, 0, ObjectHeading::NORTH)];
        state.linear.count = 3;
        let Some(Command::SpawnObjects { objects: built, .. }) =
            reduce(&mut state, ToolboxMsg::BuildLinearArray)
        else {
            panic!("expected SpawnObjects");
        };
        state.selection = built;
        let _ = reduce(
            &mut state,
            ToolboxMsg::SetParam(Param::LinearCount, "5".into()),
        );
        let Some(Command::SpawnObjects {
            objects: rebuilt, ..
        }) = reduce(&mut state, ToolboxMsg::RebuildLinearArray)
        else {
            panic!("expected SpawnObjects");
        };
        assert_eq!(rebuilt.len(), 5);
    }

    #[test]
    fn clicking_prefab_in_dialog_emits_spawn_and_closes_dialog() {
        let mut state = test_state(Vec::new());
        state.prefabs.entries.push(tools::prefabs::PrefabEntry {
            name: "chicane".into(),
            path: PathBuf::from("chicane.yaml"),
        });

        let mut screen = Screen::<ToolboxMsg>::new(ConnectionId::LOCAL);
        let mut pool = ClickIdPool::new();
        let draw = |s: &mut Screen<ToolboxMsg>, p: &mut ClickIdPool, st: &State| {
            s.render(p, Instant::now(), |ui| {
                Some(ui.child(Child::with_props(st, Toolbox::default).on(|m| m)))
            })
        };

        // Open the Prefabs dialog
        let pkts = draw(&mut screen, &mut pool, &state);
        let open_id = pkts
            .iter()
            .find_map(|p| match p {
                Packet::Btn(b) if b.text.starts_with("Prefabs") => Some(b.clickid),
                _ => None,
            })
            .expect("Prefabs button rendered");
        let _ = screen.handle(
            &Packet::Btc(Btc {
                ucid: ConnectionId::LOCAL,
                clickid: open_id,
                ..Default::default()
            }),
            &mut pool,
        );

        // Click "chicane" inside the dialog
        let dialog_pkts = draw(&mut screen, &mut pool, &state);
        let clickid = dialog_pkts
            .iter()
            .find_map(|p| match p {
                Packet::Btn(b) if b.text == "chicane" => Some(b.clickid),
                _ => None,
            })
            .expect("prefab button rendered in dialog");

        let msgs = screen.handle(
            &Packet::Btc(Btc {
                ucid: ConnectionId::LOCAL,
                clickid,
                ..Default::default()
            }),
            &mut pool,
        );
        assert_eq!(msgs.len(), 1);
        assert!(matches!(
            reduce(&mut state, msgs.into_iter().next().unwrap()),
            Some(Command::SpawnPrefab(0))
        ));

        // Dialog should have closed automatically
        let after = draw(&mut screen, &mut pool, &state);
        assert!(
            !after
                .iter()
                .any(|p| matches!(p, Packet::Btn(b) if b.text == "chicane"))
        );
    }
}
