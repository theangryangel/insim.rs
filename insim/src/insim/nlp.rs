use bytes::Buf;
use insim_core::{Decode, DecodeContext, Encode, EncodeContext};

use crate::identifiers::{PlayerId, RequestId};

const NLP_MAX_CARS: usize = 48;

#[derive(Debug, Clone, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
/// Node/lap snapshot for a player.
pub struct NodeLapInfo {
    /// Current path node.
    pub node: u16,

    /// Current lap.
    pub lap: u16,

    /// Player identifier.
    pub plid: PlayerId,

    /// Player's race position.
    pub position: u8,
}

impl NodeLapInfo {
    const fn from_wire_bytes(bytes: [u8; 6]) -> Self {
        Self {
            node: u16::from_le_bytes([bytes[0], bytes[1]]),
            lap: u16::from_le_bytes([bytes[2], bytes[3]]),
            plid: PlayerId(bytes[4]),
            position: bytes[5],
        }
    }

    const fn to_wire_bytes(&self) -> [u8; 6] {
        let [n0, n1] = self.node.to_le_bytes();
        let [l0, l1] = self.lap.to_le_bytes();
        [n0, n1, l0, l1, self.plid.0, self.position]
    }
}

impl Decode for NodeLapInfo {
    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, insim_core::DecodeError> {
        if !ctx.trace_enabled()
            && let Some((bytes, _)) = ctx.buf.split_first_chunk::<6>()
        {
            let info = Self::from_wire_bytes(*bytes);
            ctx.buf.advance(6);
            return Ok(info);
        }

        Ok(Self {
            node: ctx.decode::<u16>("node")?,
            lap: ctx.decode::<u16>("lap")?,
            plid: ctx.decode::<PlayerId>("plid")?,
            position: ctx.decode::<u8>("position")?,
        })
    }
}

impl Encode for NodeLapInfo {
    #[inline]
    fn encode(&self, ctx: &mut EncodeContext) -> Result<(), insim_core::EncodeError> {
        if !ctx.trace_enabled() {
            ctx.buf.extend_from_slice(&self.to_wire_bytes());
            return Ok(());
        }

        ctx.encode("node", &self.node)?;
        ctx.encode("lap", &self.lap)?;
        ctx.encode("plid", &self.plid)?;
        ctx.encode("position", &self.position)
    }
}

#[derive(Debug, Clone, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
/// Node/lap updates without positional coordinates.
///
/// - Similar to [Mci](super::Mci) but without coordinates.
/// - May be requested via [`TinyType::Nlp`](crate::insim::TinyType::Nlp).
pub struct Nlp {
    /// Request identifier echoed by replies.
    pub reqi: RequestId,

    /// Node, lap, and position for each player.
    pub info: Vec<NodeLapInfo>,
}

impl Decode for Nlp {
    fn decode(ctx: &mut DecodeContext) -> Result<Self, insim_core::DecodeError> {
        let reqi = ctx.decode::<RequestId>("reqi")?;
        let mut nump = ctx.decode::<u8>("nump")?;
        let mut info = Vec::with_capacity(nump as usize);
        while nump > 0 {
            info.push(ctx.decode::<NodeLapInfo>("info")?);
            nump -= 1;
        }
        Ok(Self { reqi, info })
    }
}

impl Encode for Nlp {
    fn encode(&self, ctx: &mut EncodeContext) -> Result<(), insim_core::EncodeError> {
        ctx.encode("reqi", &self.reqi)?;
        let nump = self.info.len();
        if nump > NLP_MAX_CARS {
            return Err(insim_core::EncodeErrorKind::OutOfRange {
                min: 0,
                max: NLP_MAX_CARS,
                found: nump,
            }
            .context("Nlp::nump"));
        }
        ctx.encode("nump", &(nump as u8))?;
        ctx.buf.reserve(nump * 6);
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
    fn test_nlp() {
        assert_from_to_bytes!(
            Nlp,
            [
                1,  // reqi
                2,  // nump
                26, // info[1] - node (1)
                1,  // info[1] - node (2)
                14, // info[1] - lap (1)
                0,  // info[1] - lap (2)
                5,  // info[1] - plid
                18, // info[1] - position
                35, // info[2] - node (1)
                5,  // info[2] - node (2)
                13, // info[2] - lap (1)
                0,  // info[2] - lap (2)
                6,  // info[2] - plid
                19, // info[2] - position
            ],
            |nlp: Nlp| {
                assert_eq!(nlp.reqi, RequestId(1));
                assert_eq!(nlp.info.len(), 2);
            }
        );
    }
}
