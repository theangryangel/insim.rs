use bytes::{Buf, BufMut};
use insim_core::{Decode, DecodeContext, DecodeErrorKind, Encode, EncodeContext};

use crate::identifiers::{ClickId, ConnectionId, RequestId};

const BTN_TEXT_MAX_LEN: usize = 240;
const BTN_TEXT_ALIGN: usize = 4;

bitflags::bitflags! {
    #[derive(PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Clone, Copy, Default)]
    /// Bitwise flags used within [Btn], [Btc], and [Btt].
    ///
    /// - Mostly internal, but includes user-visible behavior.
    pub struct BtnInst: u8 {
        /// If this bit is set the button is visible in all screens
        const ALWAYSON = (1 << 7);
    }
}
impl_bitflags_serde!(BtnInst);

impl_bitflags_from_to_bytes!(BtnInst, u8);

/// Colour
#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum BtnStyleColour {
    /// NotEditable, defaults to light grey
    #[default]
    NotEditable = 0,
    /// Title, defaults to yellow
    Title = 1,
    /// Unselected text, defaults to black
    UnselectedText = 2,
    /// Selected text, defaults to white
    SelectedText = 3,
    /// Ok, defaults to green
    Ok = 4,
    /// Cancel, defaults to red
    Cancel = 5,
    /// Text string, defaults to pale blue
    TextString = 6,
    /// Unavailable, defaults to grey
    Unavailable = 7,
}

bitflags::bitflags! {
    /// Button style flags for [Btn].
    #[derive(PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Clone, Copy, Default)]
    pub struct BtnStyleFlags: u8 {
        /// Clickable button (sends [Btc]).
        const CLICK = (1 << 3);

        /// Light button
        const LIGHT = (1 << 4);

        /// Dark button
        const DARK = (1 << 5);

        /// Align text left
        const LEFT = (1 << 6);

        /// Align text right
        const RIGHT = (1 << 7);
    }
}
impl_bitflags_serde!(BtnStyleFlags);

#[derive(Debug, Clone, Copy, Default, PartialEq, Hash, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
/// Button style configuration (colour + flags).
pub struct BtnStyle {
    /// Colour selection.
    pub colour: BtnStyleColour,
    /// Behavioral flags (alignment, clickability, light/dark).
    pub flags: BtnStyleFlags,
}

impl BtnStyle {
    const EMPTY: Self = Self {
        colour: BtnStyleColour::NotEditable,
        flags: BtnStyleFlags::empty(),
    };

    /// Light grey / NotEditable
    #[must_use]
    pub const fn light_grey(mut self) -> Self {
        self.colour = BtnStyleColour::NotEditable;
        self
    }

    /// Yellow/ Title
    #[must_use]
    pub const fn yellow(mut self) -> Self {
        self.colour = BtnStyleColour::Title;
        self
    }

    /// Black / UnselectedText
    #[must_use]
    pub const fn black(mut self) -> Self {
        self.colour = BtnStyleColour::UnselectedText;
        self
    }

    /// White / SelectedText
    #[must_use]
    pub const fn white(mut self) -> Self {
        self.colour = BtnStyleColour::SelectedText;
        self
    }

    /// Green / Ok
    #[must_use]
    pub const fn green(mut self) -> Self {
        self.colour = BtnStyleColour::Ok;
        self
    }

    /// Red / Cancel
    #[must_use]
    pub const fn red(mut self) -> Self {
        self.colour = BtnStyleColour::Cancel;
        self
    }

    /// Pale blue / TextString
    #[must_use]
    pub const fn pale_blue(mut self) -> Self {
        self.colour = BtnStyleColour::TextString;
        self
    }

    /// Grey / Unavailable
    #[must_use]
    pub const fn grey(mut self) -> Self {
        self.colour = BtnStyleColour::Unavailable;
        self
    }

    /// Common interactive style: light button with black text.
    #[must_use]
    pub const fn style_interactive() -> Self {
        Self::EMPTY.light().black()
    }

    /// Common active style: light button with white text.
    #[must_use]
    pub const fn style_active() -> Self {
        Self::EMPTY.light().white()
    }

    /// Common read-only style: light button with light-grey text.
    #[must_use]
    pub const fn style_readonly() -> Self {
        Self::EMPTY.light().light_grey()
    }

    /// Common title style: light button with yellow text.
    #[must_use]
    pub const fn style_title() -> Self {
        Self::EMPTY.light().yellow()
    }

    /// Common unavailable style: light button with grey text.
    #[must_use]
    pub const fn style_unavailable() -> Self {
        Self::EMPTY.light().grey()
    }

    /// Set button as clickable
    #[must_use]
    pub const fn clickable(mut self) -> Self {
        self.flags = self.flags.union(BtnStyleFlags::CLICK);
        self
    }

    /// Light button
    #[must_use]
    pub const fn light(mut self) -> Self {
        self.flags = self
            .flags
            .union(BtnStyleFlags::LIGHT)
            .difference(BtnStyleFlags::DARK);
        self
    }

    /// Dark button
    #[must_use]
    pub const fn dark(mut self) -> Self {
        self.flags = self
            .flags
            .union(BtnStyleFlags::DARK)
            .difference(BtnStyleFlags::LIGHT);
        self
    }

    /// Align text left
    #[must_use]
    pub const fn align_left(mut self) -> Self {
        self.flags = self.flags.union(BtnStyleFlags::LEFT);
        self
    }

    /// Align text right
    #[must_use]
    pub const fn align_right(mut self) -> Self {
        self.flags = self.flags.union(BtnStyleFlags::RIGHT);
        self
    }
}

impl Encode for BtnStyle {
    const PRIMITIVE: bool = true;

    #[inline]
    fn encode(&self, ctx: &mut EncodeContext) -> Result<(), insim_core::EncodeError> {
        let colour = match self.colour {
            BtnStyleColour::NotEditable => 0,
            BtnStyleColour::Title => 1,
            BtnStyleColour::UnselectedText => 2,
            BtnStyleColour::SelectedText => 3,
            BtnStyleColour::Ok => 4,
            BtnStyleColour::Cancel => 5,
            BtnStyleColour::TextString => 6,
            BtnStyleColour::Unavailable => 7,
        };
        let flags = self.flags.bits();

        (colour | flags).encode(ctx)
    }
}

impl Decode for BtnStyle {
    const PRIMITIVE: bool = true;

    #[inline]
    fn decode(ctx: &mut DecodeContext) -> Result<Self, insim_core::DecodeError> {
        let val = u8::decode(ctx)?;

        // Lower 3 bits (0x07) select the colour; upper bits are flags.
        let colour = match val & 0x07 {
            1 => BtnStyleColour::Title,
            2 => BtnStyleColour::UnselectedText,
            3 => BtnStyleColour::SelectedText,
            4 => BtnStyleColour::Ok,
            5 => BtnStyleColour::Cancel,
            6 => BtnStyleColour::TextString,
            7 => BtnStyleColour::Unavailable,
            _ => BtnStyleColour::NotEditable,
        };
        let flags = BtnStyleFlags::from_bits_truncate(val);

        Ok(Self { colour, flags })
    }
}

bitflags::bitflags! {
    /// Bitwise flags reported for a button click.
    #[derive(PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Clone, Copy, Default)]
    pub struct BtnClickFlags: u8 {
        /// Left click
        const LMB = (1 << 0);

        /// Right click
        const RMB = (1 << 1);

        /// Ctrl+click
        const CTRL = (1 << 2);

        /// Shift+click
        const SHIFT = (1 << 3);
    }
}
impl_bitflags_serde!(BtnClickFlags);

impl_bitflags_from_to_bytes!(BtnClickFlags, u8);

#[derive(
    Debug, Default, Clone, PartialEq, insim_core::Decode, insim_core::Encode, Copy, Eq, Hash,
)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr(u8)]
#[non_exhaustive]
/// Action type for [Bfn].
pub enum BfnType {
    #[default]
    /// Delete one button or a range of buttons.
    DelBtn = 0,

    /// Clear all buttons.
    Clear = 1,

    /// User cleared all buttons.
    UserClear = 2,

    /// User requested buttons.
    BtnRequest = 3,
}

#[derive(Debug, Clone, Default, PartialEq, insim_core::Decode, insim_core::Encode, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
/// Button management command or notification.
///
/// - Deletes or clears buttons, or reports user button actions.
pub struct Bfn {
    /// Request identifier echoed by replies.
    pub reqi: RequestId,

    /// Action to perform or report.
    pub subt: BfnType,

    /// Target connection (0 = local, 255 = all).
    pub ucid: ConnectionId,

    /// Button id or start of range (for delete actions).
    pub clickid: ClickId,

    /// End of range for delete actions.
    pub clickmax: u8,

    /// Internal button instance flags.
    pub inst: BtnInst,
}

impl_typical_with_request_id!(Bfn);

impl Bfn {
    /// Delete a single button on `ucid` (or everyone with [`ConnectionId::ALL`]).
    #[must_use]
    pub const fn del_btn(ucid: ConnectionId, clickid: ClickId) -> Self {
        Self {
            reqi: RequestId(0),
            subt: BfnType::DelBtn,
            ucid,
            clickid,
            clickmax: 0,
            inst: BtnInst::empty(),
        }
    }

    /// Delete an inclusive range of buttons (`clickid..=clickmax`) on `ucid`
    /// (or everyone with [`ConnectionId::ALL`]).
    #[must_use]
    pub const fn del_range(ucid: ConnectionId, clickid: ClickId, clickmax: ClickId) -> Self {
        Self {
            reqi: RequestId(0),
            subt: BfnType::DelBtn,
            ucid,
            clickid,
            clickmax: clickmax.0,
            inst: BtnInst::empty(),
        }
    }

    /// Clear all buttons created by this InSim program on `ucid`
    /// (or everyone with [`ConnectionId::ALL`]).
    #[must_use]
    pub const fn clear(ucid: ConnectionId) -> Self {
        Self {
            reqi: RequestId(0),
            subt: BfnType::Clear,
            ucid,
            clickid: ClickId(0),
            clickmax: 0,
            inst: BtnInst::empty(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Hash, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
/// Create or update a button.
///
/// - Buttons can include optional captions and input fields.
/// - Position and size are specified in screen-relative units.
pub struct Btn {
    /// Request identifier echoed by replies.
    pub reqi: RequestId,

    /// Connection to display the button (0 = local, 255 = all).
    pub ucid: ConnectionId,

    /// Button id (0 to 239).
    pub clickid: ClickId,

    /// Internal button instance flags.
    pub inst: BtnInst,

    /// Button style.
    pub bstyle: BtnStyle,

    /// Max chars permitted for a button with input.
    pub typein: Option<u8>,

    /// Position: left (0-200).
    pub l: u8,

    /// Position: top (0-200).
    pub t: u8,

    /// Position: width (1-200).
    pub w: u8,

    /// Position: height (1-200).
    pub h: u8,

    /// Optional caption displayed before the main text.
    pub caption: Option<String>,

    /// Button text.
    pub text: String,
}

impl Decode for Btn {
    fn decode(ctx: &mut DecodeContext) -> Result<Self, insim_core::DecodeError> {
        let reqi = ctx.decode::<RequestId>("reqi")?;
        let ucid = ctx.decode::<ConnectionId>("ucid")?;
        let clickid = ctx.decode::<ClickId>("clickid")?;
        let inst = ctx.decode::<BtnInst>("inst")?;
        let bstyle = ctx.decode::<BtnStyle>("bstyle")?;
        let typein = ctx.decode::<u8>("typein")?;
        let typein = if typein > 0 { Some(typein) } else { None };
        let l = ctx.decode::<u8>("l")?;
        let t = ctx.decode::<u8>("t")?;
        let w = ctx.decode::<u8>("w")?;
        let h = ctx.decode::<u8>("h")?;

        let (caption, text) = if let Some(&0_u8) = ctx.buf.first() {
            // text with caption has a leading \0
            ctx.buf.advance(1);

            // find the caption ending
            let split = ctx.buf.iter().position(|c| c == &0_u8).ok_or_else(|| {
                DecodeErrorKind::ExpectedNull
                    .context("Btn: Expected caption but found no \0 in text field")
            })?;

            let caption =
                insim_core::string::codepages::to_lossy_string(&ctx.buf[..split]).into_owned();

            ctx.buf.advance(split + 1);

            let text = insim_core::string::codepages::to_lossy_string(
                insim_core::string::strip_trailing_nul(ctx.buf),
            )
            .into_owned();

            // ensure that we don't leave anything unconsumed, so that the codec doesnt raise an
            // incomplete parse error
            let remaining = ctx.buf.remaining();
            ctx.buf.advance(remaining);

            (Some(caption), text)
        } else {
            // just text
            let remaining = ctx.buf.remaining();
            (None, ctx.decode_codepage("text", remaining)?)
        };

        Ok(Self {
            reqi,
            ucid,
            clickid,
            inst,
            bstyle,
            typein,
            l,
            t,
            w,
            h,
            caption,
            text,
        })
    }
}

impl Encode for Btn {
    fn encode(&self, ctx: &mut EncodeContext) -> Result<(), insim_core::EncodeError> {
        if self.l > 200 {
            return Err(insim_core::EncodeErrorKind::OutOfRange {
                min: 0,
                max: 200,
                found: self.l as usize,
            }
            .context("Btn::l"));
        }

        if self.t > 200 {
            return Err(insim_core::EncodeErrorKind::OutOfRange {
                min: 0,
                max: 200,
                found: self.t as usize,
            }
            .context("Btn::t"));
        }

        if self.w < 1 || self.w > 200 {
            return Err(insim_core::EncodeErrorKind::OutOfRange {
                min: 1,
                max: 200,
                found: self.w as usize,
            }
            .context("Btn::w"));
        }

        if self.h < 1 || self.h > 200 {
            return Err(insim_core::EncodeErrorKind::OutOfRange {
                min: 1,
                max: 200,
                found: self.h as usize,
            }
            .context("Btn::h"));
        }

        ctx.encode("reqi", &self.reqi)?;
        ctx.encode("ucid", &self.ucid)?;
        ctx.encode("clickid", &self.clickid)?;
        ctx.encode("inst", &self.inst)?;
        ctx.encode("bstyle", &self.bstyle)?;
        if let Some(typein) = self.typein {
            ctx.encode("typein", &typein)?;
        } else {
            ctx.encode("typein", &0_u8)?;
        }
        ctx.encode("l", &self.l)?;
        ctx.encode("t", &self.t)?;
        ctx.encode("w", &self.w)?;
        ctx.encode("h", &self.h)?;

        if let Some(caption) = &self.caption {
            let start = ctx.buf.len();
            ctx.buf.put_u8(0);
            insim_core::string::codepages::to_lossy_bytes_into(caption, ctx.buf);
            ctx.buf.put_u8(0);
            insim_core::string::codepages::to_lossy_bytes_into(&self.text, ctx.buf);

            let written = ctx.buf.len() - start;
            if written > BTN_TEXT_MAX_LEN {
                ctx.buf.truncate(start);
                return Err(insim_core::EncodeErrorKind::OutOfRange {
                    min: 0,
                    max: BTN_TEXT_MAX_LEN - 2,
                    found: written - 2,
                }
                .context("Btn: Caption + text too large"));
            }

            if written < BTN_TEXT_MAX_LEN {
                let align_to = BTN_TEXT_ALIGN - 1;
                let round_to = ((written + align_to) & !align_to).min(BTN_TEXT_MAX_LEN);
                if round_to > written {
                    ctx.buf.put_bytes(0, round_to - written);
                }
            }
        } else {
            ctx.encode_codepage("text", &self.text, 240, Some(4), false)?;
        }

        Ok(())
    }
}

impl_typical_with_request_id!(Btn);

#[derive(Debug, Clone, Default, PartialEq, insim_core::Decode, insim_core::Encode, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
/// Sent when a user clicks a button.
///
/// - Reports the button id and click modifiers.
pub struct Btc {
    /// Request identifier echoed by replies.
    pub reqi: RequestId,
    /// Connection that clicked the button (0 = local).
    pub ucid: ConnectionId,
    /// Button id that was clicked.
    pub clickid: ClickId,

    /// Internal button instance flags.
    pub inst: BtnInst,

    /// Click modifiers (left/right/ctrl/shift).
    #[insim(pad_after = 1)]
    pub cflags: BtnClickFlags,
}

#[derive(Debug, Clone, PartialEq, Default, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
/// Sent when a user types into a text entry button.
///
/// - Includes the input text and the original `typein` limit.
pub struct Btt {
    /// Request identifier echoed by replies.
    pub reqi: RequestId,
    /// Connection that typed into the button (0 = local).
    pub ucid: ConnectionId,

    /// Button id that received input.
    pub clickid: ClickId,

    /// Internal button instance flags.
    pub inst: BtnInst,

    /// Original input limit from [Btn].
    pub typein: Option<u8>,

    /// Entered text.
    pub text: String,
}

impl Decode for Btt {
    fn decode(ctx: &mut DecodeContext) -> Result<Self, insim_core::DecodeError> {
        let reqi = ctx.decode::<RequestId>("reqi")?;
        let ucid = ctx.decode::<ConnectionId>("ucid")?;
        let clickid = ctx.decode::<ClickId>("clickid")?;
        let inst = ctx.decode::<BtnInst>("inst")?;
        let typein = ctx.decode::<u8>("typein")?;
        if typein > 96 {
            return Err(insim_core::DecodeErrorKind::OutOfRange {
                min: 0,
                max: 96,
                found: typein as usize,
            }
            .context("Btn::typein"));
        }
        let typein = if typein > 0 { Some(typein) } else { None };
        ctx.pad("pad", 1)?;
        let text = ctx.decode_codepage("text", 96)?;
        Ok(Self {
            reqi,
            ucid,
            clickid,
            inst,
            typein,
            text,
        })
    }
}

impl Encode for Btt {
    fn encode(&self, ctx: &mut EncodeContext) -> Result<(), insim_core::EncodeError> {
        ctx.encode("reqi", &self.reqi)?;
        ctx.encode("ucid", &self.ucid)?;
        ctx.encode("clickid", &self.clickid)?;
        ctx.encode("inst", &self.inst)?;
        let typein = self.typein.unwrap_or(0_u8);
        if typein > 96 {
            return Err(insim_core::EncodeErrorKind::OutOfRange {
                min: 0,
                max: 96,
                found: typein as usize,
            }
            .context("Btn::typein"));
        }
        ctx.encode("typein", &typein)?;
        ctx.pad("pad", 1)?;
        ctx.encode_codepage("text", &self.text, 96, None, false)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use bytes::{BufMut, BytesMut};
    use insim_core::EncodeContext;

    use super::*;

    #[test]
    fn test_btnstyle() {
        let mut bstyle = BtnStyle::default();
        bstyle.flags.set(BtnStyleFlags::CLICK, true);
        bstyle.colour = BtnStyleColour::Title;

        let mut buf = BytesMut::new();
        bstyle.encode(&mut EncodeContext::new(&mut buf)).unwrap();

        assert_eq!(buf.as_ref(), [9]);
    }

    #[test]
    fn test_bfn() {
        assert_from_to_bytes!(
            Bfn,
            [
                0,   // reqi
                3,   // subt
                4,   // ucid
                45,  // clickid
                48,  // clickmax
                128, // inst
            ],
            |parsed: Bfn| {
                assert_eq!(parsed.ucid, ConnectionId(4));
                assert!(matches!(parsed.subt, BfnType::BtnRequest));
                assert_eq!(parsed.clickid, ClickId(45));
                assert_eq!(parsed.clickmax, 48);
                assert!(parsed.inst.contains(BtnInst::ALWAYSON));
            }
        );
    }

    #[test]
    fn test_btn_without_caption() {
        let mut data = BytesMut::new();
        data.extend_from_slice(&[
            0,   // reqi
            4,   // ucid
            45,  // clickid
            128, // inst
            9,   // bstyle
            3,   // typein
            20,  // l
            30,  // t
            40,  // w
            50,  // h
        ]);
        data.extend_from_slice(b"123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789 123456789$");

        assert_from_to_bytes!(Btn, data.as_ref(), |parsed: Btn| {
            assert_eq!(parsed.ucid, ConnectionId(4));
            assert_eq!(parsed.clickid, ClickId(45));
            assert!(matches!(parsed.typein, Some(3)));
            assert_eq!(parsed.l, 20);
            assert_eq!(parsed.t, 30);
            assert_eq!(parsed.w, 40);
            assert_eq!(parsed.h, 50);
        });
    }

    #[test]
    fn test_btn_with_caption() {
        let mut data = BytesMut::new();
        data.extend_from_slice(&[
            0,   // reqi
            4,   // ucid
            45,  // clickid
            128, // inst
            9,   // bstyle
            3,   // typein
            20,  // l
            30,  // t
            40,  // w
            50,  // h
        ]);
        data.put_u8(0);
        data.extend_from_slice(b"1234");
        data.put_u8(0);
        data.extend_from_slice(b"abcdefg");
        data.put_bytes(0, 3);

        assert_from_to_bytes!(Btn, data.as_ref(), |parsed: Btn| {
            assert_eq!(parsed.ucid, ConnectionId(4));
            assert_eq!(parsed.clickid, ClickId(45));
            assert!(matches!(parsed.typein, Some(3)));
            assert_eq!(parsed.l, 20);
            assert_eq!(parsed.t, 30);
            assert_eq!(parsed.w, 40);
            assert_eq!(parsed.h, 50);
            assert_eq!(&parsed.caption.unwrap(), "1234");
            assert_eq!(&parsed.text, "abcdefg");
        });
    }

    #[test]
    fn test_btn_with_zero_typein_is_none() {
        let mut data = BytesMut::new();
        data.extend_from_slice(&[
            0,   // reqi
            4,   // ucid
            45,  // clickid
            128, // inst
            9,   // bstyle
            0,   // typein
            20,  // l
            30,  // t
            40,  // w
            50,  // h
        ]);
        data.put_u8(0);
        data.extend_from_slice(b"1234");
        data.put_u8(0);
        data.extend_from_slice(b"abcdefg");
        data.put_bytes(0, 3);

        assert_from_to_bytes!(Btn, data.as_ref(), |parsed: Btn| {
            assert!(parsed.typein.is_none());
        });
    }

    #[test]
    fn test_btc() {
        assert_from_to_bytes!(
            Btc,
            [
                1,   // reqi
                2,   // ucid
                3,   // clickid
                128, // inst
                2,   // cflags
                0,
            ],
            |parsed: Btc| {
                assert_eq!(parsed.ucid, ConnectionId(2));
                assert_eq!(parsed.clickid, ClickId(3));
                assert!(parsed.inst.contains(BtnInst::ALWAYSON));
                assert!(parsed.cflags.contains(BtnClickFlags::RMB));
            }
        );
    }

    #[test]
    fn test_btt() {
        let mut data = BytesMut::new();
        data.extend_from_slice(&[
            1,   // reqi
            2,   // ucid
            3,   // clickid
            128, // inst
            7,   // typein
            0,   // sp3
        ]);
        data.extend_from_slice(b"123456|^$");
        data.put_bytes(0, 87);

        assert_from_to_bytes!(Btt, data.as_ref(), |parsed: Btt| {
            assert_eq!(parsed.ucid, ConnectionId(2));
            assert_eq!(parsed.clickid, ClickId(3));
            assert!(parsed.inst.contains(BtnInst::ALWAYSON));
            assert!(matches!(parsed.typein, Some(7)));
            assert_eq!(parsed.text, "123456|^$");
        });
    }

    #[test]
    fn test_contextual_error() {
        let btn = Btn {
            ..Default::default()
        };

        let mut buf = BytesMut::new();
        let res = btn.encode(&mut EncodeContext::new(&mut buf));

        let err = res.unwrap_err();
        assert_eq!(err.context_str(), Some("Btn::w"));
        assert!(matches!(
            err.kind(),
            insim_core::encode::EncodeErrorKind::OutOfRange {
                min: 1,
                max: 200,
                found: 0
            }
        ));

        let btn_bad_h = Btn {
            t: 10,
            w: 20,
            h: 250,
            ..Default::default()
        };
        let mut buf = BytesMut::new();
        let err = btn_bad_h
            .encode(&mut EncodeContext::new(&mut buf))
            .unwrap_err();
        assert_eq!(err.context_str(), Some("Btn::h"));
        assert!(matches!(
            err.kind(),
            insim_core::encode::EncodeErrorKind::OutOfRange {
                min: 1,
                max: 200,
                found: 250
            }
        ));
    }
}
