//! Minimal `Director` example: cycles infinitely through a list of tracks with
//! practice, qualifying, and a race, a compact top-right status/countdown bar,
//! and admin `!next` / `!rotate` commands.
//!
//! Run with:
//!     cargo run -p kitcar-race-session -- --addr 127.0.0.1:29999 --admin-password hunter2

#![allow(missing_docs)]

use std::time::Duration;

use clap::Parser;
use insim::{
    Session,
    core::track::Track,
    identifiers::{ConnectionId, RequestId},
    insim::{BtnStyle, Isi, RaceLaps},
};
use insim_extra::{
    chat::ChatCommand,
    director::{DirectorCommand, DirectorConfig, DirectorEvent, DirectorPhase, NextStage},
    kitcar::{
        Context, Effects, Host,
        error::HostError,
        input::Started,
        services::router::{Caller, Router},
    },
    ui::{self, Node, Ui},
};

#[derive(Parser, Debug)]
#[command(
    about = "Minimal kitcar Director example (infinite track cycle with practice -> qualifying -> race)"
)]
struct Args {
    /// LFS InSim address (host:port).
    #[arg(long, default_value = "127.0.0.1:29999")]
    addr: String,

    /// InSim admin password, if the host requires one.
    #[arg(long)]
    admin_password: Option<String>,

    /// Practice duration in seconds (0 disables practice).
    #[arg(long, default_value_t = 30)]
    practice_secs: u64,

    /// Qualifying duration in minutes (0 disables qualifying).
    #[arg(long, default_value_t = 2)]
    qual_mins: u8,

    /// Number of race laps.
    #[arg(long, default_value_t = 2)]
    laps: u8,

    /// Number of race rounds per track before rotating.
    #[arg(long, default_value_t = 2)]
    rounds: u32,
}

#[derive(Debug, Clone, ChatCommand)]
enum Cmd {
    /// Skip the current stage (practice -> qualifying -> race -> end).
    #[chat(admin)]
    Next,
    /// Move immediately to the next track in the cycle.
    #[chat(admin)]
    Rotate,
}

struct App {
    configs: Vec<DirectorConfig>,
    current: usize,
}

impl App {
    fn current(&self) -> &DirectorConfig {
        &self.configs[self.current]
    }

    fn next_track(&mut self) -> Effects<()> {
        self.current = (self.current + 1) % self.configs.len();
        let next = self.current().clone();
        Effects::new()
            .message(format!("^3Next track: ^7{}", next.track), ConnectionId::ALL)
            .director(DirectorCommand::apply(next))
    }
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn started(app: &mut App, _: &Started, _: &Context<'_>) -> Effects<()> {
    Effects::new().director(DirectorCommand::apply(app.current().clone()))
}

fn on_director(app: &mut App, event: &DirectorEvent, _: &Context<'_>) -> Effects<()> {
    match event {
        DirectorEvent::Ready(ready) => {
            let action = match ready.next {
                NextStage::Practice => "warm up",
                NextStage::Qualifying => "qualify",
                NextStage::Race => "race",
            };
            Effects::new().message(
                format!("^2Ready - type ^3/ready^2 to {action}!"),
                ConnectionId::ALL,
            )
        },
        DirectorEvent::PracticeStarted(started) => Effects::new().message(
            format!(
                "^3Practice started ({}s) - !next to skip",
                started.duration.as_secs()
            ),
            ConnectionId::ALL,
        ),
        DirectorEvent::QualifyingStarted(started) => Effects::new().message(
            format!(
                "^3Qualifying started ({}m) - !next to skip",
                started.duration.as_secs() / 60
            ),
            ConnectionId::ALL,
        ),
        DirectorEvent::RaceStarted(_) => {
            Effects::new().message("^2Race started!", ConnectionId::ALL)
        },
        DirectorEvent::GraceStarted(_) => {
            Effects::new().message("^3Race finishing soon...", ConnectionId::ALL)
        },
        DirectorEvent::GraceShortened(_) => {
            Effects::new().message("^3All drivers finished - ending in 10s", ConnectionId::ALL)
        },
        DirectorEvent::RaceEnded(ended) if ended.is_final() => app.next_track(),
        _ => Effects::none(),
    }
}

#[allow(clippy::needless_pass_by_value)]
fn on_command(app: &mut App, caller: Caller, cmd: Cmd, _: &Context<'_>) -> Effects<()> {
    match cmd {
        Cmd::Next => caller
            .reply("^3Advancing to next stage")
            .director(DirectorCommand::Advance),
        Cmd::Rotate => caller.reply("^3Rotating track").and(app.next_track()),
    }
}

fn view(app: &App, _ucid: ConnectionId, ui: &mut Ui<'_, ()>, cx: &Context<'_>) -> Option<Node<()>> {
    let track = app.current().track;
    let status = match cx.director().phase {
        DirectorPhase::SettingUp => "^3Setting up...".to_owned(),
        DirectorPhase::Ready { next } => match next {
            NextStage::Practice => "^2/ready (practice)".to_owned(),
            NextStage::Qualifying => "^2/ready (qualifying)".to_owned(),
            NextStage::Race => "^2/ready (race)".to_owned(),
        },
        DirectorPhase::Practice { ends_at } => format!("^3Practice {}s", ui.countdown(ends_at)),
        DirectorPhase::Qualifying { ends_at } => format!("^3Qual {}s", ui.countdown(ends_at)),
        DirectorPhase::Racing {
            grace_until: Some(at),
        } => {
            let label = if cx
                .director()
                .rounds
                .is_some_and(|(done, total)| done + 1 >= total)
            {
                "Ending"
            } else {
                "Restart"
            };
            format!("^3{label} {}s", ui.countdown(at))
        },
        DirectorPhase::Racing { grace_until: None } => match cx.director().rounds {
            Some((done, total)) => format!("^2Race {}/{total}", done + 1),
            None => "^2Racing".to_owned(),
        },
        DirectorPhase::StartingQualifying | DirectorPhase::StartingRace => {
            "^3Starting...".to_owned()
        },
        DirectorPhase::Idle => "^8Waiting...".to_owned(),
    };

    let style = BtnStyle::default().dark().white();
    Some(
        ui::text(format!("^7{track} ^8| {status}"), style)
            .position_fixed()
            .top(0)
            .right(2)
            .w(36)
            .h(5),
    )
}

#[tokio::main]
async fn main() -> Result<(), HostError> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let args = Args::parse();

    let stream = tokio::time::timeout(
        Duration::from_secs(10),
        tokio::net::TcpStream::connect(args.addr.as_str()),
    )
    .await
    .map_err(insim::Error::from)?
    .map_err(insim::Error::from)?;
    stream.set_nodelay(true).map_err(insim::Error::from)?;

    let isi = Isi {
        reqi: RequestId(1),
        iname: "race-session".into(),
        prefix: '!',
        admin: args.admin_password.unwrap_or_default(),
        ..Isi::default()
    };
    let session = Session::tcp(stream)?.handshake(isi).await?;
    let mut host = Host::spawn(session);

    let tracks: [Track; 4] = [
        "FE1".parse().unwrap(),
        "KY1".parse().unwrap(),
        "SO1".parse().unwrap(),
        "BL3".parse().unwrap(),
    ];
    let configs: Vec<DirectorConfig> = tracks
        .into_iter()
        .map(|track| {
            DirectorConfig::untimed(track)
                .laps(RaceLaps::Laps(args.laps.into()))
                .practice(Duration::from_secs(args.practice_secs))
                .qual_mins(args.qual_mins)
                .rounds(args.rounds)
                .auto_end(Duration::from_secs(30), Some(Duration::from_secs(10)))
        })
        .collect();

    let router = Router::new(App {
        configs,
        current: 0,
    })
    .on(started)
    .on(on_director)
    .commands(on_command)
    .view(view);
    let _app = host.start(router).await?;

    host.closed().await
}
