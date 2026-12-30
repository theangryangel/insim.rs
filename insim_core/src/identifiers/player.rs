use std::{
    fmt,
    ops::{Deref, DerefMut},
};

use bytes::{Buf, BufMut};

use crate::{DecodeContext, EncodeContext};

/// Unique Player Identifier, commonly referred to as PLID in Insim.txt
#[derive(Debug, Ord, PartialOrd, PartialEq, Eq, Hash, Clone, Copy, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerId(pub u8);

impl fmt::Display for PlayerId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl Deref for PlayerId {
    type Target = u8;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for PlayerId {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl From<u8> for PlayerId {
    fn from(value: u8) -> Self {
        Self(value)
    }
}

impl From<PlayerId> for u8 {
    fn from(value: PlayerId) -> Self {
        value.0
    }
}

impl crate::Decode for PlayerId {
    const PRIMITIVE: bool = true;
    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, crate::DecodeError> {
        ctx.buf
            .try_get_u8()
            .map(Self)
            .map_err(|_| crate::DecodeErrorKind::UnexpectedEof.into())
    }
}

impl crate::Encode for PlayerId {
    const PRIMITIVE: bool = true;
    #[inline]
    fn encode(&self, ctx: &mut EncodeContext) -> Result<(), crate::EncodeError> {
        ctx.buf.put_u8(self.0);
        Ok(())
    }
}
