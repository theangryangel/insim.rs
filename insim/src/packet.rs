//! The [`Packet`] enum and related types.
//!
//! ## Packet roles
//!
//! InSim packets fall into three broad roles. The doc comment on each [`Packet`] variant
//! indicates which role(s) it plays:
//!
//! - **Instruction** - you send this to LFS to make something happen (e.g. show a button,
//!   send a message, control lights).
//! - **Information** - LFS sends this to you unsolicited when something happens (e.g. a
//!   player joins, a lap is completed, a collision occurs). Most require the relevant
//!   [`crate::insim::IsiFlags`] to be set during the handshake before LFS will send them.
//! - **Both** - the same packet type is used in both directions, or can be sent by either
//!   side depending on context (e.g. [`Packet::Axm`], [`Packet::Rip`]).
//!
//! ## Requesting state on demand
//!
//! Several [`crate::insim::TinyType`] and [`crate::insim::SmallType`] values can be sent
//! to request an immediate snapshot from LFS - for example, [`crate::insim::TinyType::Ncn`]
//! requests the current connection list. Set a non-zero [`crate::identifiers::RequestId`]
//! on the outbound packet so you can correlate the replies.

use std::fmt::Debug;

use insim_core::{Decode, Encode};

use crate::insim::*;

/// Helper method to assist in converting the inner part of a [Packet] variant into [Packet] with a
/// request identifier set. Mostly useful for things like [Packet::Tiny].
pub trait WithRequestId
where
    Self: std::fmt::Debug,
{
    /// Convert something into a Packet with a request identifier
    #[must_use]
    fn with_request_id<R: Into<crate::identifiers::RequestId>>(
        self,
        reqi: R,
    ) -> impl Into<crate::Packet> + std::fmt::Debug;
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg(feature = "allow-unknown-packet")]
/// Raw binary capture of an unknown packet.
///
/// - Prevents the decoder from returning an error on unknown packets.
/// - Contains the remaining unconsumed bytes from the stream.
/// - Allows you to create packets that the library does not yet know about.
pub struct Raw {
    /// Packet id / discriminator / identifier
    pub discriminator: u8,
    /// Raw bytes, without the discriminator and without the length prefix
    pub data: bytes::Bytes,
}

macro_rules! define_packet {
    (
        $(
            $(#[$variant_attr:meta])*
            $variant:ident = $disc:expr
        ),* $(,)?
    ) => {
        /// Enum representing all possible packets receivable via an Insim connection.
        /// Each variant may either be instructional (tell LFS to do something), informational (you are
        /// told something about LFS), or both.
        #[derive(Debug, Clone, PartialEq, from_variants::FromVariants)]
        #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
        #[cfg_attr(feature = "serde", serde(tag = "type"))]
        #[non_exhaustive]
        pub enum Packet {
            $(
                $(#[$variant_attr])*
                $variant($variant),
            )*
            /// OutGauge telemetry received from an attached UDP listener.
            #[cfg(feature = "outgauge")]
            #[cfg_attr(docsrs, doc(cfg(feature = "outgauge")))]
            Outgauge(outgauge::Outgauge),
            /// Original-format OutSim telemetry received from an attached UDP listener.
            #[cfg(feature = "outsim")]
            #[cfg_attr(docsrs, doc(cfg(feature = "outsim")))]
            Outsim(outsim::OutsimPack),
            /// Extended OutSim telemetry received from an attached UDP listener.
            #[cfg(feature = "outsim")]
            #[cfg_attr(docsrs, doc(cfg(feature = "outsim")))]
            Outsim2(Box<outsim::outsimpack2::OutsimPack2>),
            #[cfg(feature = "allow-unknown-packet")]
            /// Raw binary capture of an unknown packet.
            Unknown(Raw)
        }

        impl WithRequestId for Packet {
            fn with_request_id<R: Into<crate::identifiers::RequestId>>(
                mut self,
                reqi: R,
            ) -> impl Into<crate::Packet> + std::fmt::Debug {
                let reqi = reqi.into();
                match &mut self {
                    $(
                        Self::$variant(inner) => inner.reqi = reqi,
                    )*
                    #[cfg(feature = "outgauge")]
                    Self::Outgauge(_) => {},
                    #[cfg(feature = "outsim")]
                    Self::Outsim(_) | Self::Outsim2(_) => {},
                    #[cfg(feature = "allow-unknown-packet")]
                    Self::Unknown(_) => {},
                }
                self
            }
        }

        impl Packet {
            /// The request identifier, or `None` for telemetry and unknown packets.
            pub const fn request_id(&self) -> Option<crate::identifiers::RequestId> {
                match self {
                    $(
                        Self::$variant(inner) => Some(inner.reqi),
                    )*
                    #[cfg(feature = "outgauge")]
                    Self::Outgauge(_) => None,
                    #[cfg(feature = "outsim")]
                    Self::Outsim(_) | Self::Outsim2(_) => None,
                    #[cfg(feature = "allow-unknown-packet")]
                    Self::Unknown(_) => None,
                }
            }
        }

        impl Decode for Packet {
            fn decode(ctx: &mut insim_core::DecodeContext) -> Result<Self, insim_core::DecodeError> {
                let discriminator = ctx.decode::<u8>("discriminator")?;
                match discriminator {
                    $(
                        $disc => Ok(Self::$variant(<$variant>::decode(ctx)?)),
                    )*
                    i => {
                        #[cfg(feature = "allow-unknown-packet")]
                        {
                            let data = bytes::Bytes::copy_from_slice(ctx.buf);
                            ctx.buf = &[];
                            Ok(Self::Unknown(
                                Raw {
                                    discriminator: i,
                                    data,
                                }
                            ))
                        }
                        #[cfg(not(feature = "allow-unknown-packet"))]
                        {
                            Err(
                                insim_core::DecodeErrorKind::NoVariantMatch { found: i.into() }
                                    .context("Unknown packet identifier"),
                            )
                        }
                    },
                }
            }
        }

        impl Encode for Packet {
            fn encode(&self, ctx: &mut insim_core::EncodeContext) -> Result<(), insim_core::EncodeError> {
                match self {
                    $(
                        Self::$variant(inner) => {
                            ctx.encode("discriminator", &($disc as u8))?;
                            inner.encode(ctx)?;
                        },
                    )*
                    #[cfg(feature = "outgauge")]
                    Self::Outgauge(_) => {
                        return Err(insim_core::EncodeErrorKind::NoVariantMatch { found: 0 }
                            .context("telemetry cannot be sent as an InSim packet"));
                    },
                    #[cfg(feature = "outsim")]
                    Self::Outsim(_) | Self::Outsim2(_) => {
                        return Err(insim_core::EncodeErrorKind::NoVariantMatch { found: 0 }
                            .context("telemetry cannot be sent as an InSim packet"));
                    },
                    #[cfg(feature = "allow-unknown-packet")]
                    Self::Unknown(Raw { discriminator, data }) => {
                        ctx.encode("discriminator", discriminator)?;
                        ctx.buf.extend_from_slice(&data);
                    },
                }
                Ok(())
            }
        }

        // Variant-extraction conversions: pair with `From<Variant> for Packet`
        // (emitted by `from_variants`) for full conversion symmetry.
        $(
            impl<'a> TryFrom<&'a Packet> for &'a $variant {
                type Error = ();
                fn try_from(p: &'a Packet) -> Result<Self, Self::Error> {
                    if let Packet::$variant(inner) = p { Ok(inner) } else { Err(()) }
                }
            }

            impl TryFrom<Packet> for $variant {
                type Error = Packet;
                fn try_from(p: Packet) -> Result<Self, Self::Error> {
                    if let Packet::$variant(inner) = p { Ok(inner) } else { Err(p) }
                }
            }
        )*
    };
}

define_packet!(
    /// Instruction - handshake or init
    Isi = 1,
    /// Information - version info
    Ver = 2,
    /// Both - multi-purpose
    Tiny = 3,
    /// Both - multi-purpose
    Small = 4,
    /// Information - State info
    Sta = 5,
    /// Instruction - Single character
    Sch = 6,
    /// Instruction - State Flags Pack
    Sfp = 7,
    /// Both - Set Car Cam
    Scc = 8,
    /// Both - Camera position pack
    Cpp = 9,
    /// Information - Start multiplayer
    Ism = 10,
    /// Information - Message out
    Mso = 11,
    /// Information - Hidden /i message
    Iii = 12,
    /// Instruction - Type a message or /command
    Mst = 13,
    /// Instruction - Message to connection
    Mtc = 14,
    /// Instruction - set screen mode
    Mod = 15,
    /// Information - Vote notification
    Vtn = 16,
    /// Information - Race start
    Rst = 17,
    /// Information - New connection
    Ncn = 18,
    /// Information - Connection left
    Cnl = 19,
    /// Information - Connection renamed
    Cpr = 20,
    /// Information - New player (player joined)
    Npl = 21,
    /// Information - Player telepits
    Plp = 22,
    /// Information - Player left
    Pll = 23,
    /// Information - Lap time
    Lap = 24,
    /// Information - Split time
    Spx = 25,
    /// Information - Pit stop start
    Pit = 26,
    /// Information - Pit stop finish
    Psf = 27,
    /// Information - Player entered pit lane
    Pla = 28,
    /// Information - Camera changed
    Cch = 29,
    /// Information - Penalty
    Pen = 30,
    /// Information - Take over
    Toc = 31,
    /// Information - Flag
    Flg = 32,
    /// Information - Player flags
    Pfl = 33,
    /// Information - Finished race - unverified result
    Fin = 34,
    /// Information - Verified finish result
    Res = 35,
    /// Both - Player reorder
    Reo = 36,
    /// Information - Node and lap
    Nlp = 37,
    /// Information - Multi-car info
    Mci = 38,
    /// Instruction - Type a message
    Msx = 39,
    /// Instruction - Message to local computer
    Msl = 40,
    /// Information - Car reset
    Crs = 41,
    /// Both - Delete or receive buttons
    Bfn = 42,
    /// Information - AutoX layout info
    Axi = 43,
    /// Information - Player hit an AutoX object
    Axo = 44,
    /// Instruction - Show a button
    Btn = 45,
    /// Information - Button clicked
    Btc = 46,
    /// Information - Button was typed into
    Btt = 47,
    /// Both - Replay information
    Rip = 48,
    /// Both - screenshot
    Ssh = 49,
    /// Information - contact between vehicles
    Con = 50,
    /// Information - Object hit
    Obh = 51,
    /// Information - Hot lap validity violation
    Hlv = 52,
    /// Instruction - Restrict player vehicles
    Plc = 53,
    /// Both - AutoX - multiple object
    Axm = 54,
    /// Information - Admin command report
    Acr = 55,
    /// Instruction - Handicap
    Hcp = 56,
    /// Information - New connection information
    Nci = 57,
    /// Instruction - Join reply response
    Jrr = 58,
    /// Information - report insim checkpoint/circle
    Uco = 59,
    /// Instruction - Object control
    Oco = 60,
    /// Instruction - Multi-purpose, target to connection
    Ttc = 61,
    /// Information - Player selected vehicle
    Slc = 62,
    /// Information - Vehicle changed state
    Csc = 63,
    /// Information - Connection interface mode
    Cim = 64,
    /// Both - Set mods a player is allowed
    Mal = 65,
    /// Both - Set/receive player handicap
    Plh = 66,
    /// Both - Set/receive player bans
    Ipb = 67,
    /// Instruction - Set AI control value
    Aic = 68,
    /// Information - AI information
    Aii = 69,
    /// Information - Player sent setup to host
    Set = 70
);

#[cfg(feature = "outsim")]
impl From<outsim::outsimpack2::OutsimPack2> for Packet {
    fn from(packet: outsim::outsimpack2::OutsimPack2) -> Self {
        Self::Outsim2(Box::new(packet))
    }
}

impl Default for Packet {
    /// A Tiny with Type of None was selected as the default as it's a non-damaging packet
    /// (keepalive)
    fn default() -> Self {
        TinyType::None.into()
    }
}

impl Packet {
    /// Hint at the possible *minimum* size of a packet, so that when we encode it, it can pre-allocate a
    /// ballpark buffer.
    /// It must not be trusted. An incorrect implementation of size_hint() should not lead to memory safety violations.
    pub fn size_hint(&self) -> usize {
        match self {
            Packet::Isi(_) => 44,
            Packet::Ver(_) => 20,
            Packet::Small(_) => 8,
            Packet::Sta(_) => 28,
            Packet::Sch(_) => 8,
            Packet::Sfp(_) => 8,
            Packet::Scc(_) => 8,
            Packet::Cpp(_) => 32,
            Packet::Ism(_) => 40,
            Packet::Mso(m) => 8 + (m.msg.len() + 1).next_multiple_of(4).min(128),
            Packet::Iii(i) => 8 + (i.msg.len() + 1).next_multiple_of(4).min(64),
            Packet::Mst(_) => 68,
            Packet::Mtc(m) => 8 + (m.text.len() + 1).next_multiple_of(4).min(128),
            Packet::Mod(_) => 20,
            Packet::Vtn(_) => 8,
            Packet::Rst(_) => 28,
            Packet::Ncn(_) => 56,
            Packet::Cnl(_) => 8,
            Packet::Cpr(_) => 36,
            Packet::Npl(_) => 76,
            Packet::Lap(_) => 20,
            Packet::Spx(_) => 16,
            Packet::Pit(_) => 24,
            Packet::Psf(_) => 12,
            Packet::Pla(_) => 8,
            Packet::Cch(_) => 8,
            Packet::Pen(_) => 8,
            Packet::Toc(_) => 8,
            Packet::Flg(_) => 8,
            Packet::Pfl(_) => 8,
            Packet::Fin(_) => 20,
            Packet::Res(_) => 84,
            Packet::Reo(_) => 52,
            Packet::Nlp(n) => {
                let count = n.info.len();
                4 + (count * 6)
            },
            Packet::Mci(m) => 4 + (m.info.len() * 28),
            Packet::Msx(_) => 100,
            Packet::Msl(_) => 132,
            Packet::Bfn(_) => 8,
            Packet::Axi(_) => 40,
            Packet::Btn(b) => {
                let text_len = match &b.caption {
                    Some(caption) => (2 + caption.len() + b.text.len()).next_multiple_of(4),
                    None => b.text.len().next_multiple_of(4),
                };
                12 + text_len.min(240)
            },
            Packet::Btc(_) => 8,
            Packet::Btt(_) => 104,
            Packet::Rip(_) => 80,
            Packet::Ssh(_) => 40,
            Packet::Con(_) => 44,
            Packet::Obh(_) => 28,
            Packet::Hlv(_) => 20,
            Packet::Plc(_) => 8,
            Packet::Axm(a) => {
                use crate::insim::PmoAction;
                let numo = match &a.action {
                    PmoAction::LoadingFile(info)
                    | PmoAction::AddObjects(info)
                    | PmoAction::DelObjects(info)
                    | PmoAction::TinyAxm(info)
                    | PmoAction::TtcSel(info)
                    | PmoAction::Selection(info) => info.len(),
                    PmoAction::GetZ(entries) => entries.len(),
                    PmoAction::Position { .. } => 1,
                    PmoAction::ClearAll => 0,
                };
                8 + (numo * 8)
            },
            Packet::Acr(a) => 8 + (a.text.len() + 1).next_multiple_of(4).min(64),
            Packet::Hcp(_) => 68,
            Packet::Nci(_) => 16,
            Packet::Jrr(_) => 16,
            Packet::Uco(_) => 28,
            Packet::Oco(_) => 8,
            Packet::Ttc(_) => 8,
            Packet::Slc(_) => 8,
            Packet::Csc(_) => 20,
            Packet::Cim(_) => 8,
            Packet::Mal(m) => 8 + (m.len() * 4),
            Packet::Plh(p) => 4 + (p.hcaps.len() * 4),
            Packet::Ipb(i) => 8 + (i.len() * 4),
            Packet::Aic(i) => 4 + (i.inputs.len() * 4),
            Packet::Aii(_) => 96,
            Packet::Set(_) => 136,
            #[cfg(feature = "allow-unknown-packet")]
            Packet::Unknown(raw) => 2 + raw.data.len(),
            _ => 4, // a sensible default for everything else
        }
    }
}

#[cfg(test)]
mod test {
    use insim_core::{Decode, DecodeContext};

    use super::Packet;

    fn assert_send<T: Send>() {}

    #[test]
    fn ensure_packet_is_send() {
        assert_send::<Packet>();
    }

    #[cfg(feature = "allow-unknown-packet")]
    #[test]
    fn test_unknown_packet() {
        use super::Raw;

        let mut ctx = DecodeContext::new(&[255, 1]);
        let res = Packet::decode(&mut ctx)
            .expect("Expected to handle unknown packet with allow-unknown-packet feature enabled`");
        assert!(matches!(
            res,
            Packet::Unknown(Raw {
                discriminator: 255,
                ..
            })
        ));
    }

    #[cfg(not(feature = "allow-unknown-packet"))]
    #[test]
    fn test_unknown_packet() {
        let mut ctx = DecodeContext::new(&[255, 1]);
        let res = Packet::decode(&mut ctx);
        assert!(res.is_err());
    }
}
