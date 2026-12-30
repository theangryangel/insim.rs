// This bench binary links insim's full dependency set but only exercises
// packet/codec encode and decode paths.
#![allow(
    missing_docs,
    missing_debug_implementations,
    unused_results,
    unused_crate_dependencies
)]

use std::hint::black_box;

use bytes::{Bytes, BytesMut};
use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use insim::{
    Packet,
    identifiers::{ClickId, ConnectionId, PlayerId, RequestId},
    insim::{
        Axm, Btn, BtnInst, BtnStyle, CameraView, CompCar, CompCarInfo, Fuel, Mci, Mso, MsoUserType,
        Nlp, NodeLapInfo, ObjectInfo, PlayerFlags, PlayerType, PmoAction, PmoFlags, RaceInProgress,
        RaceLaps, Set, Sta, StaFlags, Tiny, TinyType, TyreCompound, VehicleSetup,
    },
    net::InsimCodec,
};
use insim_core::{
    Decode, Encode, EncodeContext,
    angvel::AngVelI16,
    coordinate::Coordinate,
    heading::{HeadingU16, ObjectHeading},
    net::{Decoder, Encoder},
    object::{
        ObjectCoordinate,
        cones::{Cone, ConeColour},
        control::{Control, ControlKind},
        insim::{InsimCheckpoint, InsimCheckpointKind},
        tyres::{TyreColour, Tyres},
    },
    speed::SpeedU16,
    track::Track,
    vehicle::Vehicle,
    wind::Wind,
};

fn sample_mci(count: usize) -> Mci {
    let info = (0..count)
        .map(|i| CompCar {
            node: 100 + i as u16,
            lap: 3,
            plid: PlayerId(i as u8 + 1),
            position: i as u8 + 1,
            info: if i == 0 {
                CompCarInfo::FIRST
            } else if i + 1 == count {
                CompCarInfo::LAST
            } else {
                CompCarInfo::empty()
            },
            xyz: Coordinate {
                x: 100_000 + i as i32 * 50_000,
                y: -250_000 + i as i32 * 10_000,
                z: 256_000,
            },
            speed: SpeedU16::from_raw(12_000 + i as u16 * 100),
            direction: HeadingU16::from_raw(32_000),
            heading: HeadingU16::from_raw(32_100),
            angvel: AngVelI16::from_raw(-120),
        })
        .collect();
    Mci {
        reqi: RequestId(0),
        info,
    }
}

fn sample_nlp(count: usize) -> Nlp {
    let info = (0..count)
        .map(|i| NodeLapInfo {
            node: 50 + i as u16,
            lap: 2,
            plid: PlayerId(i as u8 + 1),
            position: i as u8 + 1,
        })
        .collect();
    Nlp {
        reqi: RequestId(0),
        info,
    }
}

fn sample_axm(count: usize) -> Axm {
    let objects = (0..count)
        .map(|i| {
            let xyz = ObjectCoordinate::new(i as i16 * 16, -(i as i16) * 8, 8);
            match i % 4 {
                0 => ObjectInfo::Cone1(Cone {
                    xyz,
                    colour: ConeColour::Orange,
                    heading: ObjectHeading::NORTH,
                    floating: false,
                }),
                1 => ObjectInfo::TyreSingle(Tyres {
                    xyz,
                    colour: TyreColour::Black,
                    heading: ObjectHeading::EAST,
                    floating: false,
                }),
                2 => ObjectInfo::Control(Control {
                    xyz,
                    kind: ControlKind::Start,
                    heading: ObjectHeading::SOUTH,
                    floating: false,
                }),
                _ => ObjectInfo::InsimCheckpoint(InsimCheckpoint {
                    xyz,
                    kind: InsimCheckpointKind::Checkpoint1,
                    heading: ObjectHeading::WEST,
                    floating: true,
                }),
            }
        })
        .collect();
    Axm {
        reqi: RequestId(1),
        ucid: ConnectionId(2),
        flags: PmoFlags::AVOID_CHECK,
        action: PmoAction::AddObjects(objects),
    }
}

fn sample_btn_ascii() -> Btn {
    Btn {
        reqi: RequestId(1),
        ucid: ConnectionId(5),
        clickid: ClickId(42),
        inst: BtnInst::ALWAYSON,
        bstyle: BtnStyle::style_interactive().clickable(),
        typein: None,
        l: 10,
        t: 20,
        w: 60,
        h: 8,
        caption: None,
        text: "^7Pos 1 | ^21:14.382 | ^7Fuel 42.5L".into(),
    }
}

fn sample_btn_unicode_caption() -> Btn {
    Btn {
        reqi: RequestId(1),
        ucid: ConnectionId(5),
        clickid: ClickId(43),
        inst: BtnInst::empty(),
        bstyle: BtnStyle::style_active().clickable(),
        typein: Some(32),
        l: 10,
        t: 30,
        w: 80,
        h: 10,
        caption: Some("^7Enter message (č/š)".into()),
        text: "^7Árvíztűrő tükörfúrógép".into(),
    }
}

fn sample_mso_ascii() -> Mso {
    Mso {
        reqi: RequestId(0),
        ucid: ConnectionId(4),
        plid: PlayerId(7),
        usertype: MsoUserType::User,
        textstart: 15,
        msg: "^7Player 1 ^7: ^8Hello everyone, good luck!".into(),
    }
}

fn sample_mso_mixed() -> Mso {
    // Matches Mso test case with multi-codepage name + message
    Mso {
        reqi: RequestId(0),
        ucid: ConnectionId(2),
        plid: PlayerId(4),
        usertype: MsoUserType::User,
        textstart: 16,
        msg: "^7Player ě ^7: ^8cršč".into(),
    }
}

fn sample_npl() -> insim::insim::Npl {
    insim::insim::Npl {
        reqi: RequestId(0),
        plid: PlayerId(5),
        ucid: ConnectionId(3),
        ptype: PlayerType::REMOTE,
        flags: PlayerFlags::AUTOCLUTCH | PlayerFlags::SHIFTER,
        pname: "^7Fast ^1Driver".into(),
        plate: "LFS 01".into(),
        cname: Vehicle::Xrt,
        sname: "XRT_PRO_SKIN".into(),
        tyres: [
            TyreCompound::R2,
            TyreCompound::R2,
            TyreCompound::R3,
            TyreCompound::R3,
        ],
        h_mass: 10,
        h_tres: 5,
        model: 1,
        pass: Default::default(),
        rwadj: 0,
        fwadj: 0,
        riflags: Default::default(),
        setf: Default::default(),
        nump: 18,
        config: 0,
        fuel: Fuel::Percentage(55),
    }
}

fn sample_sta() -> Sta {
    Sta {
        reqi: RequestId(1),
        replayspeed: 1.0,
        flags: StaFlags::GAME | StaFlags::MULTI | StaFlags::VISIBLE,
        ingamecam: CameraView::Driver,
        viewplid: PlayerId(3),
        nump: 24,
        numconns: 30,
        numfinished: 0,
        raceinprog: RaceInProgress::Racing,
        qualmins: 15,
        racelaps: RaceLaps::Laps(12),
        serverstatus: 1,
        track: Track::Bl1r,
        weather: 1,
        wind: Wind::Weak,
    }
}

fn sample_set() -> Set {
    Set {
        reqi: RequestId(1),
        plid: PlayerId(12),
        cname: Vehicle::Xfg,
        fuelload: 30,
        setup: VehicleSetup {
            brake_strength: 1000.0,
            gear_ratios: [100, 200, 300, 400, 500, 600, 700, 800],
            ..VehicleSetup::default()
        },
    }
}

fn bench_decode_one<T: Decode + Encode>(
    group: &mut criterion::BenchmarkGroup<'_, criterion::measurement::WallTime>,
    name: &str,
    value: &T,
) {
    let encoded: Bytes = value.to_bytes().expect("sample packet must encode");
    group.bench_function(name, |b| {
        b.iter(|| {
            let mut buf = encoded.clone();
            T::decode_bytes(black_box(&mut buf)).expect("decode must succeed")
        })
    });
}

fn bench_encode_one<T: Encode>(
    group: &mut criterion::BenchmarkGroup<'_, criterion::measurement::WallTime>,
    name: &str,
    value: &T,
) {
    let encoded_len = value.to_bytes().expect("sample packet must encode").len();
    group.bench_function(name, |b| {
        let mut buf = BytesMut::with_capacity(encoded_len);
        b.iter(|| {
            buf.clear();
            value
                .encode(&mut EncodeContext::new(black_box(&mut buf)))
                .expect("encode must succeed");
            black_box(buf.len())
        })
    });
}

fn bench_packets(c: &mut Criterion) {
    let mci = sample_mci(16);
    let nlp = sample_nlp(32);
    let axm = sample_axm(40);
    let btn_ascii = sample_btn_ascii();
    let btn_unicode = sample_btn_unicode_caption();
    let mso_ascii = sample_mso_ascii();
    let mso_mixed = sample_mso_mixed();
    let npl = sample_npl();
    let sta = sample_sta();
    let set = sample_set();

    let mut decode_group = c.benchmark_group("packet_decode");
    bench_decode_one(&mut decode_group, "mci_16", &mci);
    bench_decode_one(&mut decode_group, "nlp_32", &nlp);
    bench_decode_one(&mut decode_group, "axm_40", &axm);
    bench_decode_one(&mut decode_group, "btn_ascii", &btn_ascii);
    bench_decode_one(&mut decode_group, "btn_unicode_caption", &btn_unicode);
    bench_decode_one(&mut decode_group, "mso_ascii", &mso_ascii);
    bench_decode_one(&mut decode_group, "mso_mixed", &mso_mixed);
    bench_decode_one(&mut decode_group, "npl", &npl);
    bench_decode_one(&mut decode_group, "sta", &sta);
    bench_decode_one(&mut decode_group, "set", &set);
    decode_group.finish();

    let mut encode_group = c.benchmark_group("packet_encode");
    bench_encode_one(&mut encode_group, "mci_16", &mci);
    bench_encode_one(&mut encode_group, "nlp_32", &nlp);
    bench_encode_one(&mut encode_group, "axm_40", &axm);
    bench_encode_one(&mut encode_group, "btn_ascii", &btn_ascii);
    bench_encode_one(&mut encode_group, "btn_unicode_caption", &btn_unicode);
    bench_encode_one(&mut encode_group, "mso_ascii", &mso_ascii);
    bench_encode_one(&mut encode_group, "mso_mixed", &mso_mixed);
    bench_encode_one(&mut encode_group, "npl", &npl);
    bench_encode_one(&mut encode_group, "sta", &sta);
    bench_encode_one(&mut encode_group, "set", &set);
    encode_group.finish();
}

fn bench_insim_codec(c: &mut Criterion) {
    let mut group = c.benchmark_group("insim_codec");
    let codec = InsimCodec;

    let batch: Vec<Packet> = vec![
        Packet::Mci(sample_mci(16)),
        Packet::Mci(sample_mci(16)),
        Packet::Mso(sample_mso_ascii()),
        Packet::Btn(sample_btn_ascii()),
        Packet::Btn(sample_btn_unicode_caption()),
        Packet::Sta(sample_sta()),
        Packet::Tiny(Tiny {
            reqi: RequestId(0),
            subt: TinyType::None,
        }),
        Packet::Tiny(Tiny {
            reqi: RequestId(1),
            subt: TinyType::Ping,
        }),
    ];

    let mut wire = BytesMut::new();
    for pkt in &batch {
        codec.encode(pkt, &mut wire).expect("batch encode");
    }
    let wire_slice: Vec<u8> = wire.to_vec();

    // Draining a coalesced TCP/UDP buffer exercises framing + BytesMut split_to/advance.
    group.bench_function("decode_coalesced_batch", |b| {
        let mut decoder = InsimCodec;
        b.iter_batched(
            || BytesMut::from(wire_slice.as_slice()),
            |mut input| {
                let mut count = 0usize;
                while let Some(pkt) = decoder.decode(&mut input).expect("decode") {
                    black_box(pkt);
                    count += 1;
                }
                count
            },
            BatchSize::SmallInput,
        )
    });

    // Encoding a batch into a reusable output buffer (Transport::outgoing pattern).
    group.bench_function("encode_batch_reused_buf", |b| {
        let mut out = BytesMut::with_capacity(wire_slice.len());
        b.iter(|| {
            out.clear();
            for pkt in &batch {
                codec.encode(black_box(pkt), &mut out).expect("encode");
            }
            black_box(out.len())
        })
    });

    // Encoding into a fresh BytesMut exercises Packet::size_hint() reservation accuracy.
    let btn_pkt = Packet::Btn(sample_btn_ascii());
    group.bench_function("encode_btn_fresh_buf", |b| {
        b.iter(|| {
            let mut out = BytesMut::new();
            codec.encode(black_box(&btn_pkt), &mut out).expect("encode");
            out
        })
    });

    let set_pkt = Packet::Set(sample_set());
    group.bench_function("encode_set_fresh_buf", |b| {
        b.iter(|| {
            let mut out = BytesMut::new();
            codec.encode(black_box(&set_pkt), &mut out).expect("encode");
            out
        })
    });

    group.finish();
}

criterion_group!(benches, bench_packets, bench_insim_codec);
criterion_main!(benches);
