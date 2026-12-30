//! General purpose Vector

use bytes::Buf;

use crate::{Decode, Encode};

/// 3D vector used for motion and forces.
///
/// - Units depend on context (velocity, acceleration, direction).
/// - Use the optional `glam` conversions when enabled.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Vector(pub f32, pub f32, pub f32);

impl Vector {
    #[cfg(feature = "glam")]
    /// Convert to glam Vec3
    pub fn to_vec3(self) -> glam::Vec3 {
        glam::Vec3::new(self.0, self.1, self.2)
    }

    const fn from_wire_bytes(bytes: [u8; 12]) -> Self {
        Self(
            f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            f32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            f32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
        )
    }

    const fn to_wire_bytes(self) -> [u8; 12] {
        let [x0, x1, x2, x3] = self.0.to_le_bytes();
        let [y0, y1, y2, y3] = self.1.to_le_bytes();
        let [z0, z1, z2, z3] = self.2.to_le_bytes();
        [x0, x1, x2, x3, y0, y1, y2, y3, z0, z1, z2, z3]
    }
}

#[cfg(feature = "glam")]
impl From<Vector> for glam::Vec3 {
    fn from(vector: Vector) -> Self {
        glam::Vec3::new(vector.0, vector.1, vector.2)
    }
}

impl Decode for Vector {
    #[inline]
    fn decode(ctx: &mut crate::DecodeContext) -> Result<Self, crate::DecodeError> {
        if !ctx.trace_enabled()
            && let Some((bytes, _)) = ctx.buf.split_first_chunk::<12>()
        {
            let vec = Self::from_wire_bytes(*bytes);
            ctx.buf.advance(12);
            return Ok(vec);
        }

        Ok(Self(
            ctx.decode::<f32>("0")?,
            ctx.decode::<f32>("1")?,
            ctx.decode::<f32>("2")?,
        ))
    }
}

impl Encode for Vector {
    #[inline]
    fn encode(&self, ctx: &mut crate::EncodeContext) -> Result<(), crate::EncodeError> {
        if !ctx.trace_enabled() {
            ctx.buf.extend_from_slice(&self.to_wire_bytes());
            return Ok(());
        }

        ctx.encode("0", &self.0)?;
        ctx.encode("1", &self.1)?;
        ctx.encode("2", &self.2)
    }
}
