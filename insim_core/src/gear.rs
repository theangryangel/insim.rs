//! Gear

#[derive(Debug, Copy, Clone, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
/// Gear
pub enum Gear {
    /// Reverse
    Reverse,
    /// Neutral
    #[default]
    Neutral,
    /// Gear
    Gear(u8),
}

impl crate::Decode for Gear {
    const PRIMITIVE: bool = true;

    #[inline]
    fn decode(ctx: &mut crate::DecodeContext) -> Result<Self, crate::DecodeError> {
        let discrim = <u8 as crate::Decode>::decode(ctx)?;
        match discrim {
            0 => Ok(Self::Reverse),
            1 => Ok(Self::Neutral),
            _ => Ok(Self::Gear(discrim - 1)),
        }
    }
}

impl crate::Encode for Gear {
    const PRIMITIVE: bool = true;

    #[inline]
    fn encode(&self, ctx: &mut crate::EncodeContext) -> Result<(), crate::EncodeError> {
        let val: u8 = match self {
            Self::Reverse => 0,
            Self::Neutral => 1,
            Self::Gear(g) => g.saturating_add(1),
        };

        <u8 as crate::Encode>::encode(&val, ctx)
    }
}
