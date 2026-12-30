use bitflags::bitflags;
use insim_core::{
    Decode, DecodeContext, Encode, EncodeContext, angvel::AngVelI16, coordinate::Coordinate,
    heading::HeadingU16, speed::SpeedU16,
};

use crate::identifiers::{PlayerId, RequestId};

bitflags! {
    #[derive(PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Clone, Copy, Default)]
    /// Additional state for a car in [Mci].
    pub struct CompCarInfo: u8 {
        /// This car is in the way of a driver who is a lap ahead
        const BLUE = (1 << 0);

        /// This car is slow or stopped and in a dangerous place
        const YELLOW = (1 << 1);

        /// This car is outside the path
        const OOB = (1 << 2);

        /// This car has been retired
        const RETIRED = (1 << 3);

        /// This car is lagging (missing or delayed position packets)
        const LAG = (1 << 5);

        /// This is the first compcar in this set of MCI packets
        const FIRST = (1 << 6);

        /// This is the last compcar in this set of MCI packets
        const LAST = (1 << 7);
    }
}
impl_bitflags_serde!(CompCarInfo);

generate_bitflag_helpers! {
    CompCarInfo,

    pub has_blue_flag => BLUE,
    pub has_yellow_flag => YELLOW,
    pub is_lagging => LAG,
    pub is_first => FIRST,
    pub is_last => LAST,
    pub out_of_bounds => OOB,
    pub has_retired => RETIRED
}

impl_bitflags_from_to_bytes!(CompCarInfo, u8);

#[derive(Debug, Clone, Default, PartialEq, Copy, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
/// Per-car telemetry entry used by [Mci].
pub struct CompCar {
    /// Index of the last node the player passed.
    pub node: u16,

    /// Current lap number.
    pub lap: u16,

    /// Player identifier.
    pub plid: PlayerId,

    /// Race position.
    pub position: u8,

    /// Additional state flags.
    pub info: CompCarInfo,

    /// World position in metres.
    pub xyz: Coordinate,

    /// Speed.
    pub speed: SpeedU16,

    /// Direction of motion (heading of velocity).
    pub direction: HeadingU16,

    /// Car facing direction.
    pub heading: HeadingU16,

    /// Angular velocity of the car.
    pub angvel: AngVelI16,
}

impl CompCar {
    /// This is the first compcar in this set of MCI packets
    pub const fn is_first(&self) -> bool {
        self.info.is_first()
    }

    /// This is the last compcar in this set of MCI packets
    pub const fn is_last(&self) -> bool {
        self.info.is_last()
    }

    const fn from_wire_bytes(bytes: [u8; 28]) -> Self {
        Self {
            node: u16::from_le_bytes([bytes[0], bytes[1]]),
            lap: u16::from_le_bytes([bytes[2], bytes[3]]),
            plid: PlayerId(bytes[4]),
            position: bytes[5],
            info: CompCarInfo::from_bits_truncate(bytes[6]),
            // bytes[7] is sp3 padding
            xyz: Coordinate {
                x: i32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
                y: i32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
                z: i32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]),
            },
            speed: SpeedU16::from_raw(u16::from_le_bytes([bytes[20], bytes[21]])),
            direction: HeadingU16::from_raw(u16::from_le_bytes([bytes[22], bytes[23]])),
            heading: HeadingU16::from_raw(u16::from_le_bytes([bytes[24], bytes[25]])),
            angvel: AngVelI16::from_raw(i16::from_le_bytes([bytes[26], bytes[27]])),
        }
    }

    const fn to_wire_bytes(self) -> [u8; 28] {
        let [n0, n1] = self.node.to_le_bytes();
        let [l0, l1] = self.lap.to_le_bytes();
        let [x0, x1, x2, x3] = self.xyz.x.to_le_bytes();
        let [y0, y1, y2, y3] = self.xyz.y.to_le_bytes();
        let [z0, z1, z2, z3] = self.xyz.z.to_le_bytes();
        let [s0, s1] = self.speed.to_raw().to_le_bytes();
        let [d0, d1] = self.direction.to_raw().to_le_bytes();
        let [h0, h1] = self.heading.to_raw().to_le_bytes();
        let [a0, a1] = self.angvel.to_raw().to_le_bytes();
        [
            n0,
            n1,
            l0,
            l1,
            self.plid.0,
            self.position,
            self.info.bits(),
            0,
            x0,
            x1,
            x2,
            x3,
            y0,
            y1,
            y2,
            y3,
            z0,
            z1,
            z2,
            z3,
            s0,
            s1,
            d0,
            d1,
            h0,
            h1,
            a0,
            a1,
        ]
    }
}

impl Decode for CompCar {
    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, insim_core::DecodeError> {
        if !ctx.trace_enabled()
            && let Some((bytes, rest)) = ctx.buf.split_first_chunk::<28>()
        {
            ctx.buf = rest;
            return Ok(Self::from_wire_bytes(*bytes));
        }

        let node = ctx.decode::<u16>("node")?;
        let lap = ctx.decode::<u16>("lap")?;
        let plid = ctx.decode::<PlayerId>("plid")?;
        let position = ctx.decode::<u8>("position")?;
        let info = ctx.decode::<CompCarInfo>("info")?;
        ctx.pad("sp3", 1)?;

        let xyz = ctx.decode::<Coordinate>("xyz")?;

        let speed = ctx.decode::<SpeedU16>("speed")?;

        let direction = ctx.decode::<HeadingU16>("direction")?;
        let heading = ctx.decode::<HeadingU16>("heading")?;

        let angvel = ctx.decode::<AngVelI16>("angvel")?;
        Ok(Self {
            node,
            lap,
            plid,
            position,
            info,
            xyz,
            speed,
            direction,
            heading,
            angvel,
        })
    }
}

impl Encode for CompCar {
    #[inline]
    fn encode(&self, ctx: &mut EncodeContext) -> Result<(), insim_core::EncodeError> {
        if !ctx.trace_enabled() {
            ctx.buf.extend_from_slice(&self.to_wire_bytes());
            return Ok(());
        }

        ctx.encode("node", &self.node)?;
        ctx.encode("lap", &self.lap)?;
        ctx.encode("plid", &self.plid)?;
        ctx.encode("position", &self.position)?;
        ctx.encode("info", &self.info)?;
        ctx.pad("sp3", 1)?;
        ctx.encode("xyz", &self.xyz)?;
        ctx.encode("speed", &self.speed)?;

        ctx.encode("direction", &self.direction)?;
        ctx.encode("heading", &self.heading)?;

        ctx.encode("angvel", &self.angvel)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
/// Multi-car telemetry updates.
///
/// - Contains position, speed, and heading for a subset of players.
/// - Large grids are sent across multiple packets.
pub struct Mci {
    /// Request identifier echoed by replies.
    pub reqi: RequestId,

    /// Telemetry entries for a subset of players.
    pub info: Vec<CompCar>,
}

impl Mci {
    /// Is this the first MCI packet in this set of MCI packets?
    pub fn is_first(&self) -> bool {
        self.info.iter().any(|i| i.is_first())
    }

    /// Is this the last MCI packet in this set of MCI packets?
    pub fn is_last(&self) -> bool {
        self.info.iter().any(|i| i.is_last())
    }
}

impl Decode for Mci {
    fn decode(ctx: &mut DecodeContext) -> Result<Self, insim_core::DecodeError> {
        let reqi = ctx.decode::<RequestId>("reqi")?;
        let mut numc = ctx.decode::<u8>("numc")?;
        let mut info = Vec::with_capacity(numc as usize);
        while numc > 0 {
            info.push(ctx.decode::<CompCar>("info")?);
            numc -= 1;
        }
        Ok(Self { reqi, info })
    }
}

impl Encode for Mci {
    fn encode(&self, ctx: &mut EncodeContext) -> Result<(), insim_core::EncodeError> {
        ctx.encode("reqi", &self.reqi)?;
        let numc = self.info.len();
        if numc > 255 {
            return Err(insim_core::EncodeErrorKind::OutOfRange {
                min: 0,
                max: 255,
                found: numc,
            }
            .context("Mci::numc too many infos"));
        }
        ctx.encode("numc", &(numc as u8))?;
        ctx.buf.reserve(numc * 28);
        for i in self.info.iter() {
            ctx.encode("info", i)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn test_mci() {
        assert_from_to_bytes!(
            Mci,
            [
                0,   // reqi
                2,   // numc
                57,  // info[0] - node (1)
                0,   // info[0] - node (2)
                1,   // info[0] - lap (1)
                0,   // info[0] - lap (1)
                17,  // info[0] - plid
                1,   // info[0] - position
                64,  // info[0] - info
                0,   // info[0] - sp3
                107, // info[0] - x (1)
                112, // info[0] - x (2)
                252, // info[0] - x (3)
                0,   // info[0] - x (4)
                142, // info[0] - y (1)
                220, // info[0] - y (2)
                71,  // info[0] - y (3)
                0,   // info[0] - y (4)
                18,  // info[0] - z (1)
                223, // info[0] - z (2)
                3,   // info[0] - z (3)
                0,   // info[0] - z (4)
                147, // info[0] - speed (1)
                14,  // info[0] - speed (2)
                254, // info[0] - direction (1)
                222, // info[0] - direction (2)
                16,  // info[0] - heading (1)
                223, // info[0] - heading (2)
                192, // info[0] - angvel (1)
                255, // info[0] - angvel (2)
                60,  // info[1] - node (1)
                0,   // info[1] - node (2)
                1,   // info[1] - lap (1)
                0,   // info[1] - lap (1)
                18,  // info[1] - plid
                2,   // info[1] - position
                128, // info[1] - info
                0,   // info[1] - sp3
                193, // info[1] - x (1)
                48,  // info[1] - x (2)
                14,  // info[1] - x (3)
                1,   // info[1] - x (4)
                237, // info[1] - y (1)
                94,  // info[1] - y (2)
                81,  // info[1] - y (3)
                0,   // info[1] - y (4)
                211, // info[1] - z (1)
                131, // info[1] - z (2)
                3,   // info[1] - z (3)
                0,   // info[1] - z (4)
                224, // info[1] - speed (1)
                17,  // info[1] - speed (2)
                36,  // info[1] - direction (1)
                220, // info[1] - direction (2)
                250, // info[1] - heading (1)
                219, // info[1] - heading (2)
                71,  // info[1] - angvel (1)
                0,   // info[1] - angvel (2)
            ],
            |mci: Mci| {
                assert_eq!(mci.reqi, RequestId(0));
                assert_eq!(mci.info.len(), 2);
            }
        );
    }
}
