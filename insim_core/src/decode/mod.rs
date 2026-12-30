//! Decode trait

mod context;
mod error;

use std::net::Ipv4Addr;

use arrayvec::ArrayVec;
use bytes::{Buf, Bytes};
pub use context::DecodeContext;
pub use error::{DecodeError, DecodeErrorKind};

/// Decode from bytes
pub trait Decode: Sized {
    /// Indicates if this is a primitive / leaf to DecodeContext
    const PRIMITIVE: bool = false;

    /// Decode from a [`DecodeContext`]. Use this directly when you need full control over
    /// the buffer or need to decode from a shared or partially-consumed one.
    fn decode(ctx: &mut DecodeContext) -> Result<Self, DecodeError>;

    /// Convenience shortcut: decode from an existing [`Bytes`] buffer in place; no copy is made.
    /// For full control use [`decode`](Self::decode) with your own [`DecodeContext`] instead.
    #[inline]
    fn decode_bytes(buf: &mut Bytes) -> Result<Self, DecodeError> {
        let start_len = buf.len();
        let mut ctx = DecodeContext::new(buf.as_ref());
        let res = Self::decode(&mut ctx);
        let consumed = start_len - ctx.buf.len();
        buf.advance(consumed);
        res
    }

    /// Convenience shortcut: decode from a byte slice, advancing it past the consumed bytes.
    #[inline]
    fn decode_slice(buf: &mut &[u8]) -> Result<Self, DecodeError> {
        let mut ctx = DecodeContext::new(buf);
        let res = Self::decode(&mut ctx);
        *buf = ctx.buf;
        res
    }
}

// impls

impl Decode for char {
    const PRIMITIVE: bool = true;

    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, DecodeError> {
        ctx.buf
            .try_get_u8()
            .map(char::from)
            .map_err(|_| DecodeErrorKind::UnexpectedEof.into())
    }
}

impl Decode for bool {
    const PRIMITIVE: bool = true;

    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, DecodeError> {
        ctx.buf
            .try_get_u8()
            .map(|b| b > 0)
            .map_err(|_| DecodeErrorKind::UnexpectedEof.into())
    }
}

impl Decode for u8 {
    const PRIMITIVE: bool = true;

    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, DecodeError> {
        ctx.buf
            .try_get_u8()
            .map_err(|_| DecodeErrorKind::UnexpectedEof.into())
    }
}

impl Decode for i8 {
    const PRIMITIVE: bool = true;

    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, DecodeError> {
        ctx.buf
            .try_get_i8()
            .map_err(|_| DecodeErrorKind::UnexpectedEof.into())
    }
}

impl Decode for u16 {
    const PRIMITIVE: bool = true;

    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, DecodeError> {
        ctx.buf
            .try_get_u16_le()
            .map_err(|_| DecodeErrorKind::UnexpectedEof.into())
    }
}

impl Decode for i16 {
    const PRIMITIVE: bool = true;

    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, DecodeError> {
        ctx.buf
            .try_get_i16_le()
            .map_err(|_| DecodeErrorKind::UnexpectedEof.into())
    }
}

impl Decode for u32 {
    const PRIMITIVE: bool = true;

    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, DecodeError> {
        ctx.buf
            .try_get_u32_le()
            .map_err(|_| DecodeErrorKind::UnexpectedEof.into())
    }
}

impl Decode for i32 {
    const PRIMITIVE: bool = true;

    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, DecodeError> {
        ctx.buf
            .try_get_i32_le()
            .map_err(|_| DecodeErrorKind::UnexpectedEof.into())
    }
}

impl Decode for f32 {
    const PRIMITIVE: bool = true;

    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, DecodeError> {
        ctx.buf
            .try_get_f32_le()
            .map_err(|_| DecodeErrorKind::UnexpectedEof.into())
    }
}

impl<T, const N: usize> Decode for [T; N]
where
    T: Decode,
{
    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, DecodeError> {
        // TODO: waiting for `std::array::try_from_fn` to stablise.
        // For now we'll use ArrayVec to reduce the allocation count that the previous
        // implementation using Vec had.
        // This is a choice based on reducing handling higher frequency packets, such as MCI.

        let mut vec = ArrayVec::<T, N>::new();
        for _ in 0..N {
            vec.push(T::decode(ctx)?);
        }
        // expect is safe since we pushed exactly N
        Ok(vec
            .into_inner()
            .ok()
            .expect("size must match N because we looped N times"))
    }
}

impl Decode for Ipv4Addr {
    const PRIMITIVE: bool = true;

    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, DecodeError> {
        Ok(Ipv4Addr::from(u32::decode(ctx)?))
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[repr(u8)]
    enum Status {
        Active = 1,
        Inactive = 2,
    }

    impl Decode for Status {
        fn decode(ctx: &mut DecodeContext) -> Result<Self, DecodeError> {
            match u8::decode(ctx)? {
                1 => Ok(Status::Active),
                2 => Ok(Status::Inactive),
                found => Err(DecodeErrorKind::NoVariantMatch {
                    found: found as u64,
                }
                .into()),
            }
        }
    }

    #[derive(Debug)]
    struct Outer {
        #[allow(unused)]
        status: Status,
    }

    impl Decode for Outer {
        fn decode(ctx: &mut DecodeContext) -> Result<Self, DecodeError> {
            let status = Status::decode(ctx).map_err(|e| e.nested().context("Outer::status"))?;
            Ok(Self { status })
        }
    }

    #[test]
    fn test_nested_error_chain() {
        // Invalid status byte (99 doesn't match any variant)
        let mut ctx = DecodeContext::new(&[99]);
        let result = Outer::decode(&mut ctx);

        let err_msg = result.unwrap_err().to_string();
        assert!(err_msg.contains("Outer::status"));
        assert!(err_msg.contains("no variant match"));
    }
}
