//! Strongly typed wind strength
use std::fmt;

use crate::{Decode, Encode};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr(u8)]
/// Wind strength levels.
///
/// - Discrete values (not a continuous scale).
/// - Reported in session state packets.
pub enum Wind {
    #[default]
    /// No wind
    None = 0,
    /// Weak wind
    Weak = 1,
    /// Strong wind
    Strong = 2,
}

impl fmt::Display for Wind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("None"),
            Self::Weak => f.write_str("Weak"),
            Self::Strong => f.write_str("Strong"),
        }
    }
}

impl Decode for Wind {
    const PRIMITIVE: bool = true;

    #[inline]
    fn decode(ctx: &mut crate::DecodeContext) -> Result<Self, crate::DecodeError> {
        match u8::decode(ctx)? {
            0 => Ok(Wind::None),
            1 => Ok(Self::Weak),
            2 => Ok(Self::Strong),
            other => Err(crate::DecodeErrorKind::NoVariantMatch {
                found: other as u64,
            }
            .into()),
        }
    }
}

impl Encode for Wind {
    const PRIMITIVE: bool = true;

    #[inline]
    fn encode(&self, ctx: &mut crate::EncodeContext) -> Result<(), crate::EncodeError> {
        (*self as u8).encode(ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wind_display() {
        assert_eq!(Wind::None.to_string(), "None");
        assert_eq!(Wind::Weak.to_string(), "Weak");
        assert_eq!(Wind::Strong.to_string(), "Strong");
    }
}
