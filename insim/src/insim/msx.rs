use crate::identifiers::RequestId;

#[derive(Debug, Clone, Default, insim_core::Decode, insim_core::Encode, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
/// Extended message (like [Mst](super::Mst), but longer).
///
/// - For chat text only (not for commands).
pub struct Msx {
    /// Request identifier echoed by replies.
    #[insim(pad_after = 1)]
    pub reqi: RequestId,

    /// Message text.
    #[insim(codepage(length = 96, trailing_nul = true))]
    pub msg: String,
}

impl_typical_with_request_id!(Msx);

impl Msx {
    /// Send `msg` as chat text (up to 95 characters; not for slash commands).
    /// Use [`Mst`](super::Mst) for slash commands.
    #[must_use]
    pub fn new(msg: impl Into<String>) -> Self {
        Self {
            msg: msg.into(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use bytes::{BufMut, BytesMut};
    use insim_core::{Encode, EncodeContext};

    use super::*;

    #[test]
    fn test_msx() {
        let mut data = BytesMut::new();
        data.extend_from_slice(&[
            1, // reqi
            0,
        ]);

        data.extend_from_slice(b"aaaaaa");
        data.put_bytes(0, 96 - 6);

        assert_from_to_bytes!(Msx, data.as_ref(), |msx: Msx| {
            assert_eq!(&msx.msg, "aaaaaa");
        });
    }

    #[test]
    fn test_contextual_error() {
        let msx = Msx {
            msg: ("xK9#mZ2$vL!pQ@nR&wJ*yT(hB)cF+dA-eG=sU/iO\\uX{jY}lN|oP~qS
                xK9#mZ2$vL!pQ@nR&wJ*yT(hB)cF+dA-eG=sU/iO\\uX{jY}lN|oP~qS")
                .to_string(),
            ..Default::default()
        };

        let mut buf = BytesMut::new();
        let res = msx.encode(&mut EncodeContext::new(&mut buf));

        let err = res.unwrap_err();
        assert_eq!(err.context_str(), Some("Msx::msg"));
        assert!(matches!(
            err.kind(),
            insim_core::EncodeErrorKind::Nested { .. }
        ));
    }
}
