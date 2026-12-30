//! Strongly typed Vehicles for both standard and mods
use std::{borrow::Cow, convert::Infallible, str::FromStr};

use crate::{Decode, Encode, license::License};

macro_rules! define_vehicles {
    (
        $(
            $variant:ident, // Enum Variant (e.g., Xfg)
            $code:literal,  // String Code (e.g., "XFG")
            $license:ident  // License Enum (e.g., Demo)
        ),* $(,)?
    ) => {
        /// Vehicle identifier for standard cars and mods.
        ///
        /// - Standard vehicles use 3-character codes (e.g., `XFG`).
        /// - Mods are encoded as 6-character hex ids.
        /// - `license()` reports the required content tier.
        ///
        /// See <https://www.lfs.net/forum/thread/95662-New-InSim-packet-size-byte-and-mod-info>
        #[derive(PartialEq, Eq, Clone, Copy, Hash)]
        #[non_exhaustive]
        #[allow(missing_docs)]
        pub enum Vehicle {
            $($variant,)*

            Mod(u32),

            /// Unknown vehicle. *Probably* a private mod?
            Unknown,
        }

        impl Vehicle {
            /// This is a built-in vehicle?
            pub fn is_builtin(&self) -> bool {
                !matches!(self, Vehicle::Mod(_))
            }

            /// Is this a user modification?
            pub fn is_mod(&self) -> bool {
                matches!(self, Vehicle::Mod(_))
            }

            /// What content tier is required for this vehicle?
            pub fn license(&self) -> License {
                match self {
                    $(Vehicle::$variant => License::$license,)*
                    Vehicle::Mod(_) => License::S3,
                    Vehicle::Unknown => License::S3,
                }
            }

            /// Fixed wire length of a vehicle identifier in InSim packets.
            const WIRE_LEN: usize = 4;

            /// Length of a standard (built-in) vehicle code.
            const BUILTIN_CODE_LEN: usize = 3;

            /// Length of a hex-encoded mod vehicle identifier.
            const MOD_HEX_LEN: usize = 6;

            const fn wire_bytes(code: &str) -> [u8; Self::WIRE_LEN] {
                let b = code.as_bytes();
                assert!(b.len() == Self::BUILTIN_CODE_LEN, "builtin vehicle code must be 3 bytes");
                [b[0], b[1], b[2], 0]
            }

            const fn wire_key(bytes: [u8; Self::WIRE_LEN]) -> u32 {
                u32::from_le_bytes(bytes)
            }

            #[inline]
            fn from_wire_key(key: u32) -> Option<Self> {
                #[allow(non_upper_case_globals)]
                {
                    $(const $variant: u32 = Vehicle::wire_key(Vehicle::wire_bytes($code));)*
                    match key {
                        $($variant => Some(Self::$variant),)*
                        _ => None,
                    }
                }
            }

            #[inline]
            fn to_wire_bytes(self) -> [u8; Self::WIRE_LEN] {
                match self {
                    $(Self::$variant => const { Self::wire_bytes($code) },)*
                    Self::Mod(vehmod) => vehmod.to_le_bytes(),
                    Self::Unknown => [0; Self::WIRE_LEN],
                }
            }

            /// The shortcode for this vehicle.
            fn code(&self) -> Cow<'static, str> {
                match self {
                    $(Vehicle::$variant => Cow::Borrowed($code),)*
                    Vehicle::Mod(vehmod) => {
                        // Determine the mod id. This is only applicable for Insim v9+.
                        Cow::Owned(format!("{:06X}", vehmod))
                    },
                    Vehicle::Unknown => Cow::Borrowed("Unknown"),
                }
            }
        }

        impl Decode for Vehicle {
            const PRIMITIVE: bool = true;

            #[inline]
            fn decode(ctx: &mut crate::DecodeContext) -> Result<Self, crate::DecodeError> {
                if ::bytes::Buf::remaining(ctx.buf) < Self::WIRE_LEN {
                    return Err(crate::DecodeErrorKind::UnexpectedEof.into());
                }
                let raw: [u8; Self::WIRE_LEN] = ctx.buf[..Self::WIRE_LEN]
                    .try_into()
                    .expect("slice length matches WIRE_LEN");
                ::bytes::Buf::advance(ctx.buf, Self::WIRE_LEN);

                let key = Self::wire_key(raw);
                if key == 0 {
                    return Ok(Self::Unknown);
                }
                if let Some(vehicle) = Self::from_wire_key(key) {
                    return Ok(vehicle);
                }

                // Conventionally builtins are 3 ASCII alphanumeric characters followed by \0.
                // Any other non-builtin 4-byte value is a mod ID.
                if raw[Self::BUILTIN_CODE_LEN] == 0
                    && raw[..Self::BUILTIN_CODE_LEN]
                        .iter()
                        .all(u8::is_ascii_alphanumeric)
                {
                    Err(crate::DecodeErrorKind::BadMagic {
                        found: Box::new(raw),
                    }
                    .into())
                } else {
                    Ok(Self::Mod(key))
                }
            }
        }

        impl Encode for Vehicle {
            const PRIMITIVE: bool = true;

            #[inline]
            fn encode(&self, ctx: &mut crate::EncodeContext) -> Result<(), crate::EncodeError> {
                ctx.buf.extend_from_slice(&self.to_wire_bytes());
                Ok(())
            }
        }

        impl std::fmt::Display for Vehicle {
            fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                write!(f, "{}", self.code())
            }
        }

        impl std::fmt::Debug for Vehicle {
            fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                write!(f, "{}", self.code())
            }
        }

        impl FromStr for Vehicle {
            // Unknown vehicles are always Vehicle::Unknown
            type Err = Infallible;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                let bytes = s.as_bytes();
                if bytes.len() == Self::BUILTIN_CODE_LEN {
                    let mut raw = [0u8; Self::WIRE_LEN];
                    raw[..Self::BUILTIN_CODE_LEN].copy_from_slice(bytes);
                    raw[..Self::BUILTIN_CODE_LEN].make_ascii_uppercase();
                    if let Some(vehicle) = Self::from_wire_key(Self::wire_key(raw)) {
                        return Ok(vehicle);
                    }
                } else if bytes.len() == Self::MOD_HEX_LEN
                    && let Ok(i) = u32::from_str_radix(s, 16)
                {
                    return Ok(Vehicle::Mod(i));
                }

                Ok(Vehicle::Unknown)
            }
        }
    };
}

#[rustfmt::skip]
define_vehicles!(
    Xfg, "XFG", Demo,
    Xrg, "XRG", Demo,
    Fbm, "FBM", Demo,

    Xrt, "XRT", S1,
    Rb4, "RB4", S1,
    Fxo, "FXO", S1,
    Lx4, "LX4", S1,
    Lx6, "LX6", S1,
    Mrt, "MRT", S1,

    Uf1, "UF1", S2,
    Rac, "RAC", S2,
    Fz5, "FZ5", S2,
    Fox, "FOX", S2,
    Xfr, "XFR", S2,
    Ufr, "UFR", S2,
    Fo8, "FO8", S2,
    Fxr, "FXR", S2,
    Xrr, "XRR", S2,
    Fzr, "FZR", S2,
    Bf1, "BF1", S2,
);

#[allow(clippy::derivable_impls)]
impl Default for Vehicle {
    fn default() -> Self {
        Vehicle::Xfg
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for Vehicle {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::ser::Serializer,
    {
        serializer.collect_str(self)
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for Vehicle {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::de::Deserializer<'de>,
    {
        Ok(String::deserialize(deserializer)?
            .parse()
            .expect("Vehicle::FromStr should be infallible"))
    }
}

#[cfg(test)]
mod tests {
    use bytes::{Bytes, BytesMut};

    use super::*;
    use crate::{Decode, DecodeContext, Encode, EncodeContext};

    #[test]
    fn test_xrt() {
        let v = Vehicle::from_str("XRT").expect("Expected to handle XRT");
        assert_eq!(v, Vehicle::Xrt);
        assert_eq!("XRT", v.to_string());
        assert_eq!(Vehicle::from_str("xrt").unwrap(), Vehicle::Xrt);
        assert_eq!(Vehicle::from_str("Xrt").unwrap(), Vehicle::Xrt);

        let raw = b"XRT\0";
        let mut decode_buf = Bytes::copy_from_slice(raw);
        let decoded = Vehicle::decode(&mut DecodeContext::new(&mut decode_buf))
            .expect("Expected to decode XRT");
        assert_eq!(decoded, Vehicle::Xrt);

        let mut encode_buf = BytesMut::new();
        decoded
            .encode(&mut EncodeContext::new(&mut encode_buf))
            .expect("Expected to encode XRT");
        assert_eq!(encode_buf.as_ref(), raw);
    }

    #[test]
    fn test_fraud_wheeler_e2_rx_manual() {
        let mod_id = 7504921;

        let v = Vehicle::from_str("728419").expect("Expected to parse Fraud Wheeler E2 RX Manual");
        assert_eq!(v, Vehicle::Mod(mod_id));

        let raw = 7_504_921_u32.to_le_bytes();
        let mut decode_buf = Bytes::copy_from_slice(&raw);
        let decoded = Vehicle::decode(&mut DecodeContext::new(&mut decode_buf))
            .expect("Expected to decode Fraud Wheeler E2 RX Manual");
        assert_eq!(decoded, Vehicle::Mod(mod_id));

        let mut encode_buf = bytes::BytesMut::new();
        decoded
            .encode(&mut EncodeContext::new(&mut encode_buf))
            .expect("Expected to encode Fraud Wheeler E2 RX Manual");
        assert_eq!(encode_buf.as_ref(), raw.as_slice());
    }

    #[test]
    fn test_piran_firefly_200() {
        let mod_id = 4301472;
        let v = Vehicle::from_str("41A2A0").expect("Expected to parse Piran Firefly 200");
        assert_eq!(v, Vehicle::Mod(mod_id));

        let raw = 4_301_472_u32.to_le_bytes();
        let mut decode_buf = Bytes::copy_from_slice(&raw);
        let decoded = Vehicle::decode(&mut DecodeContext::new(&mut decode_buf))
            .expect("Expected to decode Piran Firefly 200");
        assert_eq!(decoded, Vehicle::Mod(mod_id));

        let mut encode_buf = BytesMut::new();
        decoded
            .encode(&mut EncodeContext::new(&mut encode_buf))
            .expect("Expected to encode Piran Firefly 200");
        assert_eq!(encode_buf.as_ref(), raw.as_slice());
    }

    #[test]
    fn test_unknown() {
        let v = Vehicle::from_str("").expect("Expected to parse Unknown");
        assert_eq!(v, Vehicle::Unknown);

        let raw = b"\0\0\0\0";
        let mut decode_buf = Bytes::copy_from_slice(raw);
        let decoded = Vehicle::decode(&mut DecodeContext::new(&mut decode_buf))
            .expect("Expected to decode Unknown");
        assert_eq!(decoded, Vehicle::Unknown);

        let mut encode_buf = BytesMut::new();
        decoded
            .encode(&mut EncodeContext::new(&mut encode_buf))
            .expect("Expected to encode Unknown");
        assert_eq!(encode_buf.as_ref(), raw);
    }
}
