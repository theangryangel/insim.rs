use std::{
    fmt,
    ops::{Deref, DerefMut},
};

use bytes::{Buf, BufMut};
use insim_core::{Decode, DecodeContext, Encode, EncodeContext};

/// Request Identifier (ReqI).
///
/// Controls reply correlation. When you send a packet with a non-zero `reqi`, LFS echoes
/// that value back in its reply so you can match the response to your original request.
/// When `reqi` is `0`, LFS may still send a reply but with `reqi = 0`, making it
/// indistinguishable from an unsolicited packet of the same type.
///
/// Use [`crate::WithRequestId`] to attach a request id without constructing the full
/// packet struct by hand:
///
/// ```rust,no_run
/// # #[cfg(feature = "tokio")]
/// # async fn example(connection: &mut insim::Session<insim::net::Tokio>) -> insim::Result<()> {
/// use insim::{WithRequestId, insim::TinyType};
/// connection.write(TinyType::Ncn.with_request_id(1)).await?;
/// # Ok(())
/// # }
/// ```
///
/// The echo value has no special meaning beyond correlation - any non-zero `u8` works.
/// Many applications simply always use `1` when they don't need to track multiple
/// in-flight requests simultaneously.
///
/// (Referred to as `ReqI` in InSim.txt)
#[derive(Debug, Ord, PartialOrd, PartialEq, Eq, Hash, Clone, Copy, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RequestId(pub u8);

impl fmt::Display for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl Deref for RequestId {
    type Target = u8;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for RequestId {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl From<u8> for RequestId {
    fn from(value: u8) -> Self {
        Self(value)
    }
}

impl From<RequestId> for u8 {
    fn from(value: RequestId) -> Self {
        value.0
    }
}

impl Decode for RequestId {
    const PRIMITIVE: bool = true;
    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, insim_core::DecodeError> {
        ctx.buf
            .try_get_u8()
            .map(RequestId)
            .map_err(|_| insim_core::DecodeErrorKind::UnexpectedEof.into())
    }
}

impl Encode for RequestId {
    const PRIMITIVE: bool = true;
    #[inline]
    fn encode(&self, ctx: &mut EncodeContext) -> Result<(), insim_core::EncodeError> {
        ctx.buf.put_u8(self.0);
        Ok(())
    }
}
