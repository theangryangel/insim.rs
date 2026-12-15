//! Prefab toolbox for LFS layout editing.
use std::{
    net::SocketAddr,
    path::PathBuf,
    time::{Duration, Instant},
};

use clap::Parser;
use insim::{
    Packet, Session, WithRequestId,
    core::{heading::ObjectHeading, object::ObjectCoordinate},
    identifiers::{ConnectionId, PlayerId, RequestId},
    insim::{
        Axm, Cpp, GetZEntry, Isi, IsiFlags, Jrr, JrrAction, JrrStartPosition, ObjectInfo,
        PmoAction, PmoFlags, TinyType, TtcType,
    },
};
use insim_extra::ui::{Child, Screen, id_pool::ClickIdPool};
use tokio::time::{MissedTickBehavior, sleep};

mod tools;
mod ui;

// Keep hand-picked ReqIs below 128: 128-255 are reserved for Session::request.
const REQI_SELECTION: RequestId = RequestId(10);
const REQI_CAMERA: RequestId = RequestId(11);
const REQI_STATE: RequestId = RequestId(12);
const REQI_GETZ: RequestId = RequestId(13);
const REQI_PLAYERS: RequestId = RequestId(14);
const COMPASS_WIDTH: usize = 31;

type LfsSession = insim::Session<insim::net::Tokio>;

#[derive(Parser)]
#[command(author, version, about, long_about = None)]
#[command(propagate_version = true)]
struct Cli {
    /// host:port of LFS to connect to
    #[arg(long, default_value = "127.0.0.1:29999")]
    addr: SocketAddr,

    /// Path to directory containing prefab YAML files (one file per prefab)
    #[arg(long, default_value = "prefabs")]
    prefabs: PathBuf,
}

#[derive(Debug)]
struct UndoEntry {
    deleted: Vec<ObjectInfo>,
    added: Vec<ObjectInfo>,
    selection_before: Vec<ObjectInfo>,
}

#[derive(Debug)]
struct State {
    prefabs: tools::prefabs::Prefabs,
    selection: Vec<ObjectInfo>,
    ui_visible: bool,
    display_selection_info: bool,
    nudge_distance_metres: f64,
    radial: tools::radial_array::BuildConfig,
    last_radial_source: Option<Vec<ObjectInfo>>,
    linear: tools::linear_array::BuildConfig,
    last_linear_source: Option<Vec<ObjectInfo>>,
    spline_spacing_metres: f64,
    last_spline_source: Option<Vec<ObjectInfo>>,
    ramp: tools::ramp::BuildConfig,
    last_ramp_source: Option<Vec<ObjectInfo>>,
    grid: tools::grid::BuildConfig,
    compass_visible: bool,
    compass_text: Option<String>,
    last_cpp: Cpp,
    last_cursor: Option<(ObjectCoordinate, ObjectHeading)>,
    local_plid: Option<PlayerId>,
    teleport_on_o: bool,
    camera_view: Option<tools::camera::CameraView>,
    camera_rotation_steps: u8,
    last_jiggle_deltas: Vec<f64>,
    undo_stack: Vec<UndoEntry>,
}

#[derive(Debug)]
enum GhostPayload {
    Prefab(tools::prefabs::Prefab),
    Text {
        text: String,
        kind: tools::text::TextKind,
    },
}

impl GhostPayload {
    fn label(&self) -> &'static str {
        match self {
            Self::Prefab(_) => "prefab",
            Self::Text {
                kind: tools::text::TextKind::Painted,
                ..
            } => "painted text",
            Self::Text {
                kind: tools::text::TextKind::Sign,
                ..
            } => "signs text",
        }
    }

    fn build(
        &self,
        anchor: ObjectCoordinate,
        heading: ObjectHeading,
        anchor_obj: Option<&ObjectInfo>,
    ) -> Vec<ObjectInfo> {
        match self {
            Self::Prefab(prefab) => prefab.place_at_anchor(anchor),
            Self::Text { text, kind } => {
                tools::text::build_at(text, anchor, heading, anchor_obj, *kind)
            },
        }
    }
}

#[derive(Debug)]
enum PendingGetZ {
    DropToGround {
        objects: Vec<ObjectInfo>,
        resolved: Vec<GetZEntry>,
    },
    Ghost {
        payload: GhostPayload,
        heading: ObjectHeading,
        fallback: ObjectCoordinate,
    },
}

#[derive(Debug, Clone, Copy)]
enum SpawnAction {
    ReplaceSelection,
    /// Keep the first and last selected objects untouched; delete any interior guides.
    ReplaceInterior,
    AddNew,
}

#[derive(Debug)]
enum Command {
    ReloadPrefabs,
    SavePrefabs(String),
    SpawnPrefab(usize),
    SpawnText {
        text: String,
        kind: tools::text::TextKind,
    },
    DropToGround,
    SpawnObjects {
        objects: Vec<ObjectInfo>,
        action: SpawnAction,
        label: &'static str,
    },
    CameraMove(Cpp),
    Undo,
}

fn clamp_i16(value: i32) -> i16 {
    value.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
}

/// Clamp a raw LFS Z byte to LFS's valid range (`0..=240`, i.e. 0m..60m).
fn clamp_u8(value: i32) -> u8 {
    value.clamp(0, 240) as u8
}

async fn place_ghost_or_getz(
    connection: &mut LfsSession,
    state: &mut State,
    pending_getz: &mut Option<PendingGetZ>,
    payload: GhostPayload,
) -> anyhow::Result<()> {
    let direct = state
        .selection
        .first()
        .map(|obj| {
            (
                *obj.position(),
                obj.heading().unwrap_or_default(),
                Some(obj),
            )
        })
        .or_else(|| state.last_cursor.map(|(xyz, h)| (xyz, h, None)));

    if let Some((anchor, heading, anchor_obj)) = direct {
        let objects = payload.build(anchor, heading, anchor_obj);
        if objects.is_empty() {
            tracing::warn!("{} skipped: nothing to place", payload.label());
        } else {
            let n = spawn_objects(connection, state, objects, SpawnAction::AddNew).await?;
            tracing::info!("Spawned {n} objects ({})", payload.label());
        }
    } else {
        let (target, heading) = tools::camera::ground_target_in_front(&state.last_cpp);
        tracing::info!(
            "Placing {} in front of camera (querying ground Z at {}, {})",
            payload.label(),
            target.x,
            target.y
        );
        connection
            .write(Axm {
                reqi: REQI_GETZ,
                ucid: ConnectionId::LOCAL,
                action: PmoAction::GetZ(vec![GetZEntry {
                    xyz: target,
                    adjusted: false,
                }]),
                ..Default::default()
            })
            .await?;
        *pending_getz = Some(PendingGetZ::Ghost {
            payload,
            heading,
            fallback: ObjectCoordinate { z: 0, ..target },
        });
    }
    Ok(())
}

async fn run_command(
    connection: &mut LfsSession,
    state: &mut State,
    pending_getz: &mut Option<PendingGetZ>,
    command: Command,
) -> anyhow::Result<()> {
    match command {
        Command::ReloadPrefabs => {
            state.prefabs = tools::prefabs::Prefabs::load(state.prefabs.dir.clone())?;
        },
        Command::SpawnPrefab(idx) => match state.prefabs.load_prefab(idx) {
            Ok(prefab) => {
                place_ghost_or_getz(
                    connection,
                    state,
                    pending_getz,
                    GhostPayload::Prefab(prefab),
                )
                .await?;
            },
            Err(err) => tracing::warn!("spawn skipped: {err}"),
        },
        Command::SpawnText { text, kind } => {
            place_ghost_or_getz(
                connection,
                state,
                pending_getz,
                GhostPayload::Text { text, kind },
            )
            .await?;
        },
        Command::DropToGround => {
            if state.selection.is_empty() {
                tracing::warn!("drop to ground skipped: selection is empty");
                return Ok(());
            }
            let objects = state.selection.clone();
            for chunk in objects.chunks(60) {
                let entries = chunk
                    .iter()
                    .map(|obj| GetZEntry {
                        xyz: ObjectCoordinate {
                            z: 240,
                            ..*obj.position()
                        },
                        adjusted: false,
                    })
                    .collect();
                connection
                    .write(Axm {
                        reqi: REQI_GETZ,
                        ucid: ConnectionId::LOCAL,
                        action: PmoAction::GetZ(entries),
                        ..Default::default()
                    })
                    .await?;
            }
            *pending_getz = Some(PendingGetZ::DropToGround {
                resolved: Vec::with_capacity(objects.len()),
                objects,
            });
        },
        Command::SavePrefabs(name) => {
            match state
                .prefabs
                .add_and_save_selection(&name, &state.selection)
            {
                Ok(saved) => tracing::info!("Saved prefab '{saved}'"),
                Err(err) => tracing::warn!("save skipped: {err}"),
            }
        },
        Command::SpawnObjects {
            objects,
            action,
            label,
        } => {
            let n = spawn_objects(connection, state, objects, action).await?;
            if n > 0 {
                tracing::info!("Spawned {n} objects ({label})");
            }
        },
        Command::CameraMove(cpp) => connection.write(cpp).await?,
        Command::Undo => {
            if let Some(entry) = state.undo_stack.pop() {
                if !entry.added.is_empty() {
                    connection
                        .write(Axm {
                            ucid: ConnectionId::LOCAL,
                            action: PmoAction::DelObjects(entry.added),
                            ..Default::default()
                        })
                        .await?;
                }
                for chunk in entry.deleted.chunks(60) {
                    connection
                        .write(Axm {
                            ucid: ConnectionId::LOCAL,
                            action: PmoAction::AddObjects(chunk.to_vec()),
                            ..Default::default()
                        })
                        .await?;
                }
                if !entry.selection_before.is_empty() {
                    sleep(Duration::from_millis(50)).await;
                    select_real(connection, &entry.selection_before).await?;
                }
            }
        },
    }
    Ok(())
}

async fn select_real(connection: &mut LfsSession, objects: &[ObjectInfo]) -> insim::Result<()> {
    for chunk in objects.chunks(60) {
        connection
            .write(Axm {
                ucid: ConnectionId::LOCAL,
                flags: PmoFlags::SELECTION_REAL,
                action: PmoAction::Selection(chunk.to_vec()),
                ..Default::default()
            })
            .await?;
    }
    Ok(())
}

async fn spawn_objects(
    connection: &mut LfsSession,
    state: &mut State,
    objects: Vec<ObjectInfo>,
    action: SpawnAction,
) -> insim::Result<usize> {
    if objects.is_empty() {
        return Ok(0);
    }

    let deleted = match action {
        SpawnAction::ReplaceSelection => state.selection.clone(),
        SpawnAction::ReplaceInterior if state.selection.len() > 2 => {
            state.selection[1..state.selection.len() - 1].to_vec()
        },
        SpawnAction::ReplaceInterior | SpawnAction::AddNew => Vec::new(),
    };

    state.undo_stack.push(UndoEntry {
        deleted: deleted.clone(),
        added: objects.clone(),
        selection_before: state.selection.clone(),
    });
    if state.undo_stack.len() > 20 {
        let _ = state.undo_stack.remove(0);
    }

    if !deleted.is_empty() {
        connection
            .write(Axm {
                ucid: ConnectionId::LOCAL,
                action: PmoAction::DelObjects(deleted),
                ..Default::default()
            })
            .await?;
    }

    for chunk in objects.chunks(60) {
        connection
            .write(Axm {
                ucid: ConnectionId::LOCAL,
                action: PmoAction::AddObjects(chunk.to_vec()),
                ..Default::default()
            })
            .await?;
    }

    sleep(Duration::from_millis(50)).await;
    select_real(connection, &objects).await?;
    Ok(objects.len())
}

async fn handle_getz_reply(
    connection: &mut LfsSession,
    state: &mut State,
    pending_getz: &mut Option<PendingGetZ>,
    entries: Vec<GetZEntry>,
) -> anyhow::Result<()> {
    let Some(mut pending) = pending_getz.take() else {
        return Ok(());
    };

    match &mut pending {
        PendingGetZ::DropToGround { objects, resolved } => {
            resolved.extend(entries);
            if resolved.len() < objects.len() {
                *pending_getz = Some(pending);
                return Ok(());
            }
            let updated = tools::nudge::apply_ground_z(objects, resolved);
            let n =
                spawn_objects(connection, state, updated, SpawnAction::ReplaceSelection).await?;
            if n > 0 {
                tracing::info!("Spawned {n} objects (drop to ground)");
            }
        },
        PendingGetZ::Ghost {
            payload,
            heading,
            fallback,
        } => {
            let anchor = entries
                .first()
                .filter(|e| e.adjusted)
                .map(|e| e.xyz)
                .unwrap_or(*fallback);
            let objects = payload.build(anchor, *heading, None);
            if objects.is_empty() {
                tracing::warn!("{} skipped: nothing to place", payload.label());
            } else {
                let n = spawn_objects(connection, state, objects, SpawnAction::AddNew).await?;
                tracing::info!("Spawned {n} objects ({})", payload.label());
            }
        },
    }
    Ok(())
}

async fn send_teleport(
    connection: &mut LfsSession,
    plid: PlayerId,
    xyz: ObjectCoordinate,
    heading: ObjectHeading,
) -> insim::Result<()> {
    connection
        .write(Jrr {
            reqi: RequestId(0),
            plid,
            ucid: ConnectionId::LOCAL,
            jrraction: JrrAction::Reset,
            startpos: JrrStartPosition::Custom { xyz, heading },
        })
        .await?;
    tracing::info!(
        "Teleported player {plid:?} to ({:.1}, {:.1}, {:.2})",
        xyz.x_metres(),
        xyz.y_metres(),
        xyz.z_metres()
    );
    Ok(())
}

const RECONNECT_DELAY: Duration = Duration::from_secs(2);

async fn connect(addr: SocketAddr) -> anyhow::Result<LfsSession> {
    let stream = tokio::time::timeout(Duration::from_secs(5), tokio::net::TcpStream::connect(addr))
        .await??;
    stream.set_nodelay(true)?;
    let isi = Isi {
        reqi: RequestId(1),
        flags: IsiFlags::LOCAL | IsiFlags::AXM_EDIT,
        iname: "prefab-toolbox".into(),
        ..Isi::default()
    };
    Ok(Session::tcp(stream)?.handshake(isi).await?)
}

/// Runs one InSim session. Returns `Ok(true)` if shutdown was requested (Ctrl+C),
/// or `Ok(false)` / `Err(_)` if the connection dropped and should be retried.
async fn run_session(mut connection: LfsSession, state: &mut State) -> anyhow::Result<bool> {
    state.ui_visible = false;
    state.selection.clear();
    state.last_radial_source = None;
    state.last_linear_source = None;
    state.last_spline_source = None;
    state.last_ramp_source = None;
    state.last_jiggle_deltas.clear();
    state.last_cursor = None;
    state.local_plid = None;
    state.teleport_on_o = false;
    state.camera_view = None;
    state.camera_rotation_steps = 0;
    state.undo_stack.clear();

    let mut pending_getz: Option<PendingGetZ> = None;
    let mut screen = Screen::<ui::ToolboxMsg>::new(ConnectionId::LOCAL);
    let mut pool = ClickIdPool::new();
    let mut dirty = true;
    let mut camera_tick = tokio::time::interval(Duration::from_millis(100));
    camera_tick.set_missed_tick_behavior(MissedTickBehavior::Skip);

    connection
        .write(TinyType::Scp.with_request_id(REQI_CAMERA))
        .await?;
    connection
        .write(TinyType::Sst.with_request_id(REQI_STATE))
        .await?;
    connection
        .write(TinyType::Npl.with_request_id(REQI_PLAYERS))
        .await?;

    loop {
        if dirty || screen.is_dirty() {
            for packet in screen.render(&mut pool, Instant::now(), |ui| {
                Some(ui.child(Child::with_props(&*state, ui::Toolbox::default).on(|m| m)))
            }) {
                connection.write(packet).await?;
            }
            dirty = false;
        }

        tokio::select! {
            _ = camera_tick.tick() => {
                connection
                    .write(TinyType::Scp.with_request_id(REQI_CAMERA))
                    .await?;
            }
            _ = tokio::signal::ctrl_c() => {
                tracing::info!("Shutting down");
                return Ok(true);
            }
            packet = connection.read() => {
                let packet = match packet {
                    Ok(packet) => packet,
                    Err(err) => {
                        tracing::warn!("Connection dropped: {err}");
                        return Ok(false);
                    }
                };

                for msg in screen.handle(&packet, &mut pool) {
                    dirty = true;
                    if let Some(command) = ui::reduce_message(state, msg) {
                        run_command(&mut connection, state, &mut pending_getz, command).await?;
                    }
                }

                match packet {
                    Packet::Sta(sta) => {
                        state.last_cpp.ingamecam = sta.ingamecam;
                        let now_visible = sta.flags.is_shiftu() || sta.flags.is_shiftu_following();

                        if now_visible != state.ui_visible {
                            state.ui_visible = now_visible;
                            state.selection.clear();
                            if !now_visible {
                                state.last_radial_source = None;
                                state.last_linear_source = None;
                                state.last_spline_source = None;
                                state.last_ramp_source = None;
                                state.last_jiggle_deltas.clear();
                                state.last_cursor = None;
                                state.camera_view = None;
                                state.camera_rotation_steps = 0;
                                pending_getz = None;
                            }
                            dirty = true;

                            if now_visible {
                                connection
                                    .write(TtcType::SelStart.with_request_id(REQI_SELECTION))
                                    .await?;
                                connection
                                    .write(TtcType::Sel.with_request_id(REQI_SELECTION))
                                    .await?;
                            } else {
                                connection
                                    .write(TtcType::SelStop.with_request_id(REQI_SELECTION))
                                    .await?;
                            }
                        }
                    },
                    Packet::Cpp(cpp) => {
                        state.last_cpp = cpp.clone();
                        if state.compass_visible {
                            let next =
                                Some(tools::compass::generate(cpp.h.to_degrees(), COMPASS_WIDTH));
                            if state.compass_text != next {
                                state.compass_text = next;
                                dirty = true;
                            }
                        }
                    },
                    Packet::Npl(npl) => {
                        if npl.plid != PlayerId(0)
                            && npl.ucid == ConnectionId::LOCAL
                            && !npl.ptype.is_ai()
                        {
                            state.local_plid = Some(npl.plid);
                            dirty = true;
                        }
                    },
                    Packet::Pll(pll) => {
                        if state.local_plid == Some(pll.plid) {
                            state.local_plid = None;
                            dirty = true;
                        }
                    },
                    Packet::Axm(axm) => match axm.action {
                        PmoAction::TtcSel(info) if axm.reqi == REQI_SELECTION => {
                            state.selection = info;
                            dirty = true;
                        },
                        PmoAction::Position { xyz, heading } => {
                            let h = ObjectHeading::from_degrees(
                                f64::from(i16::from(heading) - 128) * (180.0 / 128.0),
                            );
                            state.last_cursor = Some((xyz, h));
                            if state.teleport_on_o
                                && let Some(plid) = state.local_plid
                            {
                                let target = ObjectCoordinate {
                                    z: clamp_u8(i32::from(xyz.z) + 1),
                                    ..xyz
                                };
                                send_teleport(&mut connection, plid, target, h).await?;
                            }
                        },
                        PmoAction::GetZ(entries) if axm.reqi == REQI_GETZ => {
                            handle_getz_reply(
                                &mut connection,
                                state,
                                &mut pending_getz,
                                entries,
                            )
                            .await?;
                        },
                        _ => {},
                    },
                    _ => {},
                }
            }
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::builder()
                .with_default_directive(tracing_subscriber::filter::LevelFilter::INFO.into())
                .from_env_lossy(),
        )
        .init();

    let cli = Cli::parse();
    let prefabs = tools::prefabs::Prefabs::load(cli.prefabs)?;

    let mut state = State {
        prefabs,
        selection: Vec::new(),
        ui_visible: false,
        display_selection_info: true,
        compass_visible: false,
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
        compass_text: None,
        last_cpp: Cpp::default(),
        last_cursor: None,
        local_plid: None,
        teleport_on_o: false,
        camera_view: None,
        camera_rotation_steps: 0,
        last_jiggle_deltas: Vec::new(),
        undo_stack: Vec::new(),
    };

    tracing::info!("Waiting for LFS InSim on {}", cli.addr);
    loop {
        let conn = tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                tracing::info!("Shutting down");
                break;
            }
            res = connect(cli.addr) => res,
        };

        match conn {
            Ok(session) => {
                tracing::info!("Connected to {}", cli.addr);
                match run_session(session, &mut state).await {
                    Ok(true) => break,
                    Ok(false) => {},
                    Err(err) => tracing::warn!("Session error: {err}"),
                }
                tracing::info!("Reconnecting to {}...", cli.addr);
            },
            Err(err) => tracing::debug!("Connect attempt failed: {err}"),
        }

        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                tracing::info!("Shutting down");
                break;
            }
            _ = sleep(RECONNECT_DELAY) => {}
        }
    }

    Ok(())
}
