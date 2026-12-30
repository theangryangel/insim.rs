// XXX: `con` is a reserved word on Windows.
// Do not name this file `con.rs`.
use std::time::Duration;

use insim_core::{
    Decode, DecodeContext, Encode, EncodeContext,
    heading::HeadingU8,
    speed::{ClosingSpeed, SpeedU8},
};

use super::CompCarInfo;
use crate::identifiers::{PlayerId, RequestId};

#[derive(Debug, Clone, Default, PartialEq, Copy, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
/// Per-car contact details used in [Con].
pub struct ConInfo {
    /// Player identifier.
    pub plid: PlayerId,

    /// Additional car state flags.
    pub info: CompCarInfo,

    /// Front wheel steering angle in degrees (right positive, left negative).
    pub steer: i8,

    /// Throttle input (0-15).
    pub thr: u8,

    /// Brake input (0-15).
    pub brk: u8,

    /// Clutch input (0-15).
    pub clu: u8,

    /// Handbrake input (0-15).
    pub han: u8,

    /// Gear selector (0-15).
    pub gearsp: u8,

    /// Speed.
    pub speed: SpeedU8,

    /// Direction of motion.
    pub direction: HeadingU8,

    /// Car facing direction.
    pub heading: HeadingU8,

    /// Longitudinal acceleration in m/s² (forward positive, braking negative).
    pub accelf: i8,

    /// Lateral acceleration in m/s² (rightward positive, leftward negative).
    pub accelr: i8,

    /// X position.
    pub x: i16,

    /// Y position.
    pub y: i16,
}

impl Decode for ConInfo {
    fn decode(ctx: &mut DecodeContext) -> Result<Self, insim_core::DecodeError> {
        let plid = ctx.decode::<PlayerId>("plid")?;
        let info = ctx.decode::<CompCarInfo>("info")?;
        // pad 1 bytes
        ctx.pad("sp0", 1)?;
        let steer = ctx.decode::<i8>("steer")?;

        let thrbrk = ctx.decode::<u8>("thrbrk")?;
        let thr: u8 = (thrbrk >> 4) & 0x0F; // upper 4 bits
        let brk: u8 = thrbrk & 0x0F; // lower 4 bits

        let cluhan = ctx.decode::<u8>("cluhan")?;
        let clu: u8 = (cluhan >> 4) & 0x0F; // upper 4 bits
        let han: u8 = cluhan & 0x0F; // lower 4 bits

        let gearsp = ctx.decode::<u8>("gearsp")?;
        let gearsp = (gearsp >> 4) & 0x0F; // gearsp is only first 4 bits

        let speed = ctx.decode::<SpeedU8>("speed")?;

        let direction = ctx.decode::<HeadingU8>("direction")?;
        let heading = ctx.decode::<HeadingU8>("heading")?;

        let accelf = ctx.decode::<i8>("accelf")?;
        let accelr = ctx.decode::<i8>("accelr")?;

        let x = ctx.decode::<i16>("x")?;
        let y = ctx.decode::<i16>("y")?;

        Ok(Self {
            plid,
            info,
            steer,
            thr,
            brk,
            clu,
            han,
            gearsp,
            speed,
            direction,
            heading,
            accelf,
            accelr,
            x,
            y,
        })
    }
}

impl Encode for ConInfo {
    fn encode(&self, ctx: &mut EncodeContext) -> Result<(), insim_core::EncodeError> {
        ctx.encode("plid", &self.plid)?;
        ctx.encode("info", &self.info)?;
        ctx.pad("sp0", 1)?; // pad 1 bytes
        ctx.encode("steer", &self.steer)?;

        if self.thr > 15 {
            return Err(insim_core::EncodeErrorKind::OutOfRange {
                min: 0,
                max: 15,
                found: self.thr as usize,
            }
            .context("ConInfo::thr"));
        }

        if self.brk > 15 {
            return Err(insim_core::EncodeErrorKind::OutOfRange {
                min: 0,
                max: 15,
                found: self.brk as usize,
            }
            .context("ConInfo::brk"));
        }

        let thrbrk = (self.thr << 4) | self.brk;
        ctx.encode("thrbrk", &thrbrk)?;

        if self.clu > 15 {
            return Err(insim_core::EncodeErrorKind::OutOfRange {
                min: 0,
                max: 15,
                found: self.clu as usize,
            }
            .context("ConInfo::clu"));
        }

        if self.han > 15 {
            return Err(insim_core::EncodeErrorKind::OutOfRange {
                min: 0,
                max: 15,
                found: self.han as usize,
            }
            .context("ConInfo::han"));
        }

        let cluhan = (self.clu << 4) | self.han;
        ctx.encode("cluhan", &cluhan)?;

        if self.gearsp > 15 {
            return Err(insim_core::EncodeErrorKind::OutOfRange {
                min: 0,
                max: 15,
                found: self.gearsp as usize,
            }
            .context("ConInfo::gearsp"));
        }

        let gearsp = self.gearsp << 4;
        ctx.encode("gearsp", &gearsp)?;

        ctx.encode("speed", &self.speed)?;

        ctx.encode("direction", &self.direction)?;
        ctx.encode("heading", &self.heading)?;

        ctx.encode("accelf", &self.accelf)?;
        ctx.encode("accelr", &self.accelr)?;
        ctx.encode("x", &self.x)?;
        ctx.encode("y", &self.y)?;

        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
/// Vehicle-to-vehicle contact report.
///
/// - Sent when collision reporting is enabled in [IsiFlags](crate::insim::IsiFlags).
pub struct Con {
    /// Request identifier echoed by replies.
    pub reqi: RequestId,

    /// Closing speed at impact.
    pub spclose: ClosingSpeed,

    /// Time since session start, in milliseconds (wraps periodically).
    #[cfg_attr(feature = "serde", serde(with = "crate::duration_serde"))]
    pub time: Duration,

    /// Contact information for vehicle A.
    pub a: ConInfo,

    /// Contact information for vehicle B.
    pub b: ConInfo,
}

impl Decode for Con {
    fn decode(ctx: &mut DecodeContext) -> Result<Self, insim_core::DecodeError> {
        let reqi = ctx.decode::<RequestId>("reqi")?;
        ctx.pad("sp0", 1)?;
        let spclose = ctx.decode::<ClosingSpeed>("spclose")?;
        ctx.pad("spw", 2)?;
        let time = ctx.decode_duration::<u32>("time")?;

        let a = ctx.decode::<ConInfo>("a")?;
        let b = ctx.decode::<ConInfo>("b")?;

        Ok(Self {
            reqi,
            spclose,
            time,
            a,
            b,
        })
    }
}

impl Encode for Con {
    fn encode(&self, ctx: &mut EncodeContext) -> Result<(), insim_core::EncodeError> {
        ctx.encode("reqi", &self.reqi)?;
        ctx.pad("sp0", 1)?;
        ctx.encode("spclose", &self.spclose)?;
        ctx.pad("spw", 2)?;
        ctx.encode_duration::<u32>("time", self.time)?;
        ctx.encode("a", &self.a)?;
        ctx.encode("b", &self.b)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_con() {
        assert_from_to_bytes!(
            Con,
            [
                1,   // reqi
                0,   // sp0
                23,  // spclose (1)
                0,   // spclose (2)
                0,   // spw (1)
                0,   // spw (2)
                106, // time (1)
                19,  // time (2)
                0,   // time (3)
                0,   // time (4)
                // Car A (16 bytes)
                1, 0, 0, 12, 247, 188, 0b11110000, 10, 0, 1, 2, 3, 1, 0, 2, 0,
                // Car B (16 bytes)
                2, 0, 0, 0, 0, 0, 0, 20, 4, 5, 0, 0, 3, 0, 4, 0,
            ],
            |con: Con| {
                assert_eq!(con.reqi, RequestId(1));
                assert_eq!(con.spclose.to_raw(), 23);
                assert_eq!(con.time, Duration::from_millis(4970));
                assert_eq!(con.a.plid, PlayerId(1));
                assert_eq!(con.b.plid, PlayerId(2));
            }
        );
    }

    #[test]
    fn test_coninfo() {
        // ConInfo has some fields which are effectively u4.
        // We need to ensure that we carefully decode them.
        assert_from_to_bytes!(
            ConInfo,
            [
                1, 0,          // CompCarInfoinfo
                0,          // padding
                12,         // steering
                247,        // thrbrk
                188,        // cluhan
                0b11110000, // gearsp
                0,          //speed
                0,          // direction
                1,          // heading
                2,          // accelf
                3,          // accelr
                0, 0, // X
                0, 0, // Y
            ],
            |coninfo: ConInfo| {
                assert_eq!(coninfo.thr, 15);
                assert_eq!(coninfo.brk, 7);

                assert_eq!(coninfo.clu, 11);
                assert_eq!(coninfo.han, 12);

                assert_eq!(coninfo.gearsp, 15);
            }
        );
    }
}
