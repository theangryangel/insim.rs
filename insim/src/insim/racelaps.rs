use std::convert::From;

use bytes::{Buf, BufMut};
use insim_core::{Decode, DecodeContext, Encode, EncodeContext};

/// Handles the rules around how RaceLaps are described within Insim automatically for you.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum RaceLaps {
    /// This is an untimed session
    Untimed,
    /// This is a practise session
    #[default]
    Practice,
    /// This is a fixed number of laps
    Laps(usize),
    /// This is a time-based event.
    ///
    /// Valid values are `1..=48`. Values outside that range are clamped when encoding.
    Hours(usize),
}

impl From<u8> for RaceLaps {
    fn from(value: u8) -> Self {
        let value = value as usize;
        match value {
            255 => RaceLaps::Untimed,
            0 => RaceLaps::Practice,
            1..=99 => RaceLaps::Laps(value),
            100..=190 => RaceLaps::Laps((value - 100) * 10 + 100),
            191..=238 => RaceLaps::Hours(value - 190),
            _ => RaceLaps::Practice,
        }
    }
}

impl RaceLaps {
    /// The host command that sets this race length, such as `/laps 5`.
    pub fn to_command(&self) -> String {
        match self {
            Self::Untimed => "/laps no".to_string(),
            Self::Practice => "/laps 0".to_string(),
            Self::Laps(laps) => format!("/laps {laps}"),
            Self::Hours(hours) => format!("/hours {hours}"),
        }
    }
}

impl From<RaceLaps> for u8 {
    fn from(item: RaceLaps) -> u8 {
        let data = match item {
            RaceLaps::Untimed => 255,
            RaceLaps::Practice => 0,
            RaceLaps::Laps(data) => {
                match data {
                    1..=99 => data,
                    100..=1000 => ((data - 100) / 10) + 100,
                    _ => 0, // if it's an invalid structure we're going to push it into practice
                }
            },
            RaceLaps::Hours(data) => data.clamp(1, 48) + 190,
        };

        data as u8
    }
}

impl Decode for RaceLaps {
    const PRIMITIVE: bool = true;
    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, insim_core::DecodeError> {
        let val = ctx
            .buf
            .try_get_u8()
            .map_err(|_| insim_core::DecodeErrorKind::UnexpectedEof)?;
        Ok(val.into())
    }
}

impl Encode for RaceLaps {
    const PRIMITIVE: bool = true;
    #[inline]
    fn encode(&self, ctx: &mut EncodeContext) -> Result<(), insim_core::EncodeError> {
        let val = u8::from(*self);
        ctx.buf.put_u8(val);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u8_wire_roundtrip() {
        for (laps, wire) in [
            (RaceLaps::Practice, 0),
            (RaceLaps::Laps(1), 1),
            (RaceLaps::Laps(99), 99),
            (RaceLaps::Laps(190), 109),
            (RaceLaps::Hours(1), 191),
            (RaceLaps::Untimed, 255),
        ] {
            assert_eq!(u8::from(laps), wire);
            assert_eq!(RaceLaps::from(wire), laps);
        }
        // Compressed laps round down to the nearest multiple of 10 on the wire.
        assert_eq!(u8::from(RaceLaps::Laps(199)), 109);
    }

    #[test]
    fn to_command_uses_the_count_a_person_would_type() {
        assert_eq!(RaceLaps::Untimed.to_command(), "/laps no");
        assert_eq!(RaceLaps::Practice.to_command(), "/laps 0");
        assert_eq!(RaceLaps::Laps(5).to_command(), "/laps 5");
        // Not the compressed wire encoding (150 laps is sent as 105).
        assert_eq!(RaceLaps::Laps(150).to_command(), "/laps 150");
        assert_eq!(RaceLaps::Hours(2).to_command(), "/hours 2");
    }
}
