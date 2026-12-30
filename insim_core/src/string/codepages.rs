//! Utilities for working with 'Codepage strings' from Insim.

use std::{borrow::Cow, vec::Vec};

/// LFS strings are a sequence of u8 bytes, with an optional trailing \0.
/// The bytes are conventionally compromised of characters from multiple code pages, indicated by a `^` and
/// a following code page identifier character. i.e. `^L` indicates Latin1.
///
/// The common practise is to use the function `to_lossy_string` to convert to a standard Rust
/// String.
use super::control::{CONTROL_BYTE, CONTROL_CHAR};

/// An LFS code page. Numeric values correspond to the `LID_x` identifiers.
///
/// Convert from a `u8` identifier or a `char` marker (without the `^` prefix).
/// `^8` is a reset control, rather than a code page, and is handled separately.
#[derive(Debug, Default, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[repr(u8)]
pub enum Codepage {
    /// The `^L` code page.
    #[default]
    Latin = 0,
    /// The `^E` code page.
    European = 1,
    /// The `^T` code page.
    Turkish = 2,
    /// The `^B` code page.
    Baltic = 3,
    /// The `^J` code page.
    Japanese = 4,
    /// The `^C` code page.
    Cyrillic = 5,
    /// The `^G` code page.
    Greek = 6,
    /// The `^H` code page.
    TraditionalChinese = 7,
    /// The `^S` code page.
    SimplifiedChinese = 8,
    /// The `^K` code page.
    Korean = 9,
}

/// An invalid LFS code page identifier or marker.
#[derive(Debug, Clone, Copy, Eq, PartialEq, thiserror::Error)]
pub enum CodepageError {
    /// The numeric value is not a defined `LID_x` identifier.
    #[error("invalid code page identifier: {0}")]
    InvalidIdentifier(u8),
    /// The character is not a code page marker.
    #[error("invalid code page marker: {0}")]
    InvalidMarker(char),
}

impl TryFrom<u8> for Codepage {
    type Error = CodepageError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::Latin),
            1 => Ok(Self::European),
            2 => Ok(Self::Turkish),
            3 => Ok(Self::Baltic),
            4 => Ok(Self::Japanese),
            5 => Ok(Self::Cyrillic),
            6 => Ok(Self::Greek),
            7 => Ok(Self::TraditionalChinese),
            8 => Ok(Self::SimplifiedChinese),
            9 => Ok(Self::Korean),
            _ => Err(CodepageError::InvalidIdentifier(value)),
        }
    }
}

impl TryFrom<char> for Codepage {
    type Error = CodepageError;

    fn try_from(value: char) -> Result<Self, Self::Error> {
        match value {
            'L' => Ok(Self::Latin),
            'E' => Ok(Self::European),
            'T' => Ok(Self::Turkish),
            'B' => Ok(Self::Baltic),
            'J' => Ok(Self::Japanese),
            'C' => Ok(Self::Cyrillic),
            'G' => Ok(Self::Greek),
            'H' => Ok(Self::TraditionalChinese),
            'S' => Ok(Self::SimplifiedChinese),
            'K' => Ok(Self::Korean),
            _ => Err(CodepageError::InvalidMarker(value)),
        }
    }
}

impl From<Codepage> for char {
    fn from(value: Codepage) -> Self {
        match value {
            Codepage::Latin => 'L',
            Codepage::European => 'E',
            Codepage::Turkish => 'T',
            Codepage::Baltic => 'B',
            Codepage::Japanese => 'J',
            Codepage::Cyrillic => 'C',
            Codepage::Greek => 'G',
            Codepage::TraditionalChinese => 'H',
            Codepage::SimplifiedChinese => 'S',
            Codepage::Korean => 'K',
        }
    }
}

impl From<Codepage> for u8 {
    fn from(value: Codepage) -> Self {
        value as Self
    }
}

impl Codepage {
    fn encoding(self) -> &'static encoding_rs::Encoding {
        // Windows code page equivalents used by LFS.
        match self {
            Self::Latin => encoding_rs::WINDOWS_1252,
            Self::European => encoding_rs::WINDOWS_1250,
            Self::Turkish => encoding_rs::WINDOWS_1254,
            Self::Baltic => encoding_rs::WINDOWS_1257,
            Self::Japanese => encoding_rs::SHIFT_JIS,
            Self::Cyrillic => encoding_rs::WINDOWS_1251,
            Self::Greek => encoding_rs::WINDOWS_1253,
            Self::TraditionalChinese => encoding_rs::BIG5,
            Self::SimplifiedChinese => encoding_rs::GBK,
            Self::Korean => encoding_rs::EUC_KR,
        }
    }

    fn is_multibyte(self) -> bool {
        matches!(
            self,
            Self::Japanese | Self::TraditionalChinese | Self::SimplifiedChinese | Self::Korean
        )
    }

    /// Returns `true` if `byte` starts a 2-byte character in this code page.
    ///
    /// Used when scanning for control markers or applying single-byte LFS overrides so
    /// trail bytes inside valid multi-byte characters (such as `0x5C`, `0x5E`, or `0x80`)
    /// are never misinterpreted. Lead-byte ranges follow
    /// <https://github.com/simbroadcasts/parse-lfs-message/tree/master/src/decoders>.
    fn is_multibyte_lead(self, byte: u8) -> bool {
        match self {
            Self::Japanese => (0x81..=0x9f).contains(&byte) || (0xe0..=0xfc).contains(&byte),
            Self::TraditionalChinese | Self::SimplifiedChinese | Self::Korean => {
                (0x81..=0xfe).contains(&byte)
            },
            _ => false,
        }
    }

    fn has_decode_override_in(self, input: &[u8]) -> bool {
        let marker = char::from(self);
        super::codepages_lut::has_decode_overrides(marker)
            && input
                .iter()
                .any(|&b| super::codepages_lut::decode_override(marker, b).is_some())
    }

    fn decode(self, input: &[u8]) -> Cow<'_, str> {
        if !self.has_decode_override_in(input) {
            if input.is_ascii() {
                return Cow::Borrowed(
                    str::from_utf8(input)
                        .expect("we already checked if this was only ascii characters"),
                );
            }
            let (cow, _) = self.encoding().decode_without_bom_handling(input);
            return cow;
        }

        let mut result = String::with_capacity(input.len());
        self.decode_into(input, &mut result);
        result.into()
    }

    fn decode_into(self, input: &[u8], out: &mut String) {
        let marker = char::from(self);
        let encoding = self.encoding();

        if !self.has_decode_override_in(input) {
            decode_chunk_into(encoding, input, out);
            return;
        }

        let mut chunk_start = 0;
        let mut i = 0;

        while i < input.len() {
            if self.is_multibyte_lead(input[i]) && i + 1 < input.len() {
                i += 2;
                continue;
            }

            if let Some(ch) = super::codepages_lut::decode_override(marker, input[i]) {
                if chunk_start < i {
                    decode_chunk_into(encoding, &input[chunk_start..i], out);
                }
                out.push(ch);
                i += 1;
                chunk_start = i;
            } else {
                i += 1;
            }
        }

        if chunk_start < input.len() {
            decode_chunk_into(encoding, &input[chunk_start..], out);
        }
    }
}

fn decode_chunk_into(encoding: &'static encoding_rs::Encoding, input: &[u8], out: &mut String) {
    if input.is_ascii() {
        out.push_str(
            str::from_utf8(input).expect("we already checked if this was only ascii characters"),
        );
        return;
    }

    let mut decoder = encoding.new_decoder_without_bom_handling();
    let mut src_offset = 0;
    let mut dst = [0u8; SCRATCH_BUF_LEN];

    loop {
        let (res, src_read, dst_written, _) =
            decoder.decode_to_utf8(&input[src_offset..], &mut dst, true);
        out.push_str(
            str::from_utf8(&dst[..dst_written]).expect("encoding_rs always produces valid UTF-8"),
        );
        src_offset += src_read;
        match res {
            encoding_rs::CoderResult::InputEmpty => break,
            encoding_rs::CoderResult::OutputFull => {},
        }
    }
}

fn has_ascii_codepage_switch(input: &[u8]) -> bool {
    let mut i = 0;
    while i + 1 < input.len() {
        if input[i] == CONTROL_BYTE {
            let next = input[i + 1];
            if next == CONTROL_BYTE {
                i += 2;
                continue;
            }
            if Codepage::try_from(char::from(next)).is_ok() {
                return true;
            }
        }
        i += 1;
    }
    false
}

const DEFAULT_CODEPAGE: Codepage = Codepage::Latin;

/// Stack scratch buffer size for streaming `encoding_rs` encode/decode calls.
/// Large enough to cover the biggest InSim string field (`BTN`, 240 bytes) in a
/// single pass while still streaming arbitrarily larger inputs cleanly.
const SCRATCH_BUF_LEN: usize = 256;

/// Convert from a String, with potential lossy conversion to an Insim Codepage String
/// Assumes you will escape any characters ahead of time, it will do not this for you.
/// See <https://github.com/theangryangel/insim.rs/issues/92> for further details.
pub fn to_lossy_bytes(input: &'_ str) -> Cow<'_, [u8]> {
    to_lossy_bytes_with_codepage(input, DEFAULT_CODEPAGE)
}

/// Encode text using `codepage` as the initial encoding and the target of `^8` resets.
/// Explicit code page markers are preserved and change the active encoding.
pub fn to_lossy_bytes_with_codepage(input: &str, codepage: Codepage) -> Cow<'_, [u8]> {
    if input.is_ascii()
        && (!input
            .bytes()
            .any(super::codepages_lut::is_any_encode_disallowed_byte)
            || (!super::codepages_lut::has_encode_disallowed(char::from(codepage))
                && !input.as_bytes().contains(&CONTROL_BYTE)))
    {
        return input.as_bytes().into();
    }
    let mut output = Vec::with_capacity(input.len());
    write_lossy_bytes_with_codepage(input, codepage, &mut output);
    output.into()
}

/// Encode text directly into `output` using the default Latin code page.
#[inline]
pub fn to_lossy_bytes_into(input: &str, output: &mut bytes::BytesMut) {
    to_lossy_bytes_with_codepage_into(input, DEFAULT_CODEPAGE, output);
}

/// Encode text directly into `output` using `codepage` as the initial encoding and the
/// target of `^8` resets.
#[inline]
pub fn to_lossy_bytes_with_codepage_into(
    input: &str,
    codepage: Codepage,
    output: &mut bytes::BytesMut,
) {
    if input.is_ascii()
        && (!input
            .bytes()
            .any(super::codepages_lut::is_any_encode_disallowed_byte)
            || (!super::codepages_lut::has_encode_disallowed(char::from(codepage))
                && !input.as_bytes().contains(&CONTROL_BYTE)))
    {
        output.extend_from_slice(input.as_bytes());
        return;
    }
    write_lossy_bytes_with_codepage_bytes_mut(input, codepage, output);
}

fn write_lossy_bytes_with_codepage_bytes_mut(
    input: &str,
    codepage: Codepage,
    output: &mut bytes::BytesMut,
) {
    write_lossy_bytes_with_codepage(input, codepage, output);
}

fn write_lossy_bytes_with_codepage<B: bytes::BufMut>(
    input: &str,
    codepage: Codepage,
    output: &mut B,
) {
    let mut active = codepage;
    let mut start = 0;
    let mut i = 0;
    let bytes = input.as_bytes();
    while i + 1 < bytes.len() {
        if bytes[i] != b'^' {
            i += 1;
            continue;
        }
        if bytes[i + 1] == b'^' {
            i += 2;
            continue;
        }
        let next = if bytes[i + 1] == b'8' {
            Some(codepage)
        } else {
            Codepage::try_from(char::from(bytes[i + 1])).ok()
        };
        if let Some(next) = next {
            encode_segment_into(&input[start..i], active, output);
            output.put_slice(&bytes[i..i + 2]);
            active = next;
            i += 2;
            start = i;
        } else {
            i += 1;
        }
    }
    encode_segment_into(&input[start..], active, output);
}

fn encode_segment_into<B: bytes::BufMut>(input: &str, codepage: Codepage, output: &mut B) {
    let initial_marker = char::from(codepage);
    if input.is_ascii()
        && (!super::codepages_lut::has_encode_disallowed(initial_marker)
            || !input
                .chars()
                .any(|c| super::codepages_lut::is_encode_disallowed(initial_marker, c)))
    {
        // All codepages share ASCII values except where LFS overrides a single byte
        // (e.g. 0x5C in Japanese/Korean).
        output.put_slice(input.as_bytes());
        return;
    }

    let mut current_control = initial_marker;
    let mut encoder = codepage.encoding().new_encoder();

    let mut src_offset = 0;
    let mut dst = [0u8; SCRATCH_BUF_LEN];

    while src_offset < input.len() {
        let remaining = &input[src_offset..];
        let special_offset = if super::codepages_lut::has_encode_overrides(current_control) {
            remaining.char_indices().find_map(|(idx, c)| {
                (super::codepages_lut::encode_override(current_control, c).is_some()
                    || super::codepages_lut::is_encode_disallowed(current_control, c))
                .then_some(idx)
            })
        } else {
            None
        };

        if special_offset == Some(0) {
            let c = remaining.chars().next().expect("remaining is non-empty");
            src_offset += c.len_utf8();

            if let Some(byte) = super::codepages_lut::encode_override(current_control, c) {
                output.put_u8(byte);
                continue;
            }

            switch_and_encode_char(c, output, &mut current_control, &mut encoder);
            continue;
        }

        let chunk = match special_offset {
            Some(end) => &remaining[..end],
            None => remaining,
        };

        let (res, src_read, dst_written) = encoder.encode_from_utf8_without_replacement(
            chunk, &mut dst, true, // we always have the full chunk
        );

        // push whatever was successfully encoded
        output.put_slice(&dst[..dst_written]);
        src_offset += src_read;

        match res {
            encoding_rs::EncoderResult::InputEmpty | encoding_rs::EncoderResult::OutputFull => {},
            encoding_rs::EncoderResult::Unmappable(c) => {
                switch_and_encode_char(c, output, &mut current_control, &mut encoder);
            },
        }
    }
}

fn switch_and_encode_char<B: bytes::BufMut>(
    c: char,
    output: &mut B,
    current_control: &mut char,
    encoder: &mut encoding_rs::Encoder,
) {
    let Some(&candidate_control) = super::codepages_lut::lookup(c)
        .iter()
        .find(|&&candidate| candidate != *current_control)
    else {
        // We found nothing, post the fallback character
        output.put_u8(b'?');
        return;
    };

    let candidate_encoding = Codepage::try_from(candidate_control)
        .expect("lookup table contains only code page markers")
        .encoding();
    let mut next_encoder = candidate_encoding.new_encoder();

    if let Some(byte) = super::codepages_lut::encode_override(candidate_control, c) {
        output.put_u8(CONTROL_BYTE);
        output.put_u8(candidate_control as u8);
        output.put_u8(byte);
    } else {
        let mut utf8_buf = [0u8; 4];
        let mut encoded = [0u8; 4];
        let char_as_bytes = c.encode_utf8(&mut utf8_buf);
        let (res, _, written) =
            next_encoder.encode_from_utf8_without_replacement(char_as_bytes, &mut encoded, true);

        // Lookup table guarantees this, but be defensive in case of drift.
        if !matches!(res, encoding_rs::EncoderResult::InputEmpty) {
            output.put_u8(b'?');
            return;
        }

        output.put_u8(CONTROL_BYTE);
        output.put_u8(candidate_control as u8);
        output.put_slice(&encoded[..written]);
    }

    // switch the encoder to the new codepage for the remainder
    *current_control = candidate_control;
    *encoder = next_encoder;
}

/// Convert a InsimString into a native rust String, with potential lossy conversion from codepages
/// Assumes any \0 characters have been stripped ahead of time
///
/// This decodes codepage markers only. It does not unescape LFS escape sequences.
pub fn to_lossy_string(input: &'_ [u8]) -> Cow<'_, str> {
    to_lossy_string_with_codepage(input, DEFAULT_CODEPAGE)
}

/// Decode text using `codepage` for unmarked text and `^8` resets.
/// Explicit code page markers override it; `^8` is preserved for its colour meaning.
pub fn to_lossy_string_with_codepage(input: &[u8], codepage: Codepage) -> Cow<'_, str> {
    if input.is_empty() {
        return Cow::Borrowed("");
    }

    // Fast path: no `^` control byte anywhere in the input.
    if !input.contains(&CONTROL_BYTE) {
        return codepage.decode(input);
    }

    let mut result = String::new();
    let (seg_start, _) = decode_segments_into(input, codepage, codepage, &mut result);

    // If no code page marker appeared (e.g. only colour codes or `^^`), decode the
    // full input directly so ASCII strings stay zero-copy (`Cow::Borrowed`).
    if seg_start == 0 && result.is_empty() {
        return codepage.decode(input);
    }

    Cow::Owned(result)
}

/// Decode text like [`to_lossy_string_with_codepage`] while also translating a wire byte
/// offset `split` into the corresponding UTF-8 byte offset in the decoded string, in a
/// single pass.
///
/// Code page switches before `split` carry across into the remainder of the string.
pub fn to_lossy_string_with_split(
    input: &[u8],
    split: usize,
    codepage: Codepage,
) -> (Cow<'_, str>, usize) {
    let split = split.min(input.len());
    if split == 0 {
        return (to_lossy_string_with_codepage(input, codepage), 0);
    }

    // Fast path: pure ASCII with no code page switches and no per-codepage byte overrides
    // maps 1:1 to UTF-8 (colour codes and `^8` stay verbatim), so both the string and the
    // split offset require no allocation or copy.
    if input.is_ascii()
        && !codepage.has_decode_override_in(input)
        && !has_ascii_codepage_switch(&input[..split])
        && !has_ascii_codepage_switch(&input[split..])
    {
        return (
            Cow::Borrowed(str::from_utf8(input).expect("checked is_ascii")),
            split,
        );
    }

    let mut result = String::with_capacity(input.len());
    let (_, active) = decode_segments_into(&input[..split], codepage, codepage, &mut result);
    let utf8_split = result.len();
    let _ = decode_segments_into(&input[split..], codepage, active, &mut result);

    (Cow::Owned(result), utf8_split)
}

/// Decode `input` into `result`, starting in `active` and resetting to `reset_codepage`
/// on `^8`. Returns `(last_segment_start, final_active_codepage)`.
///
/// When `result` is empty and no code page marker was encountered, `result` is left
/// untouched and `last_segment_start` is `0` so callers can take a zero-copy fast path
/// (or decode the whole slice directly when `result` already has capacity).
fn decode_segments_into(
    input: &[u8],
    reset_codepage: Codepage,
    mut active: Codepage,
    result: &mut String,
) -> (usize, Codepage) {
    let mut active_is_multibyte = active.is_multibyte();
    let mut seg_start = 0;
    let mut i = 0;

    while i < input.len() {
        // Skip 2-byte CJK lead/trail pairs so a 0x5E ('^') trail byte is never
        // mistaken for an LFS control marker.
        if active_is_multibyte && active.is_multibyte_lead(input[i]) && i + 1 < input.len() {
            i += 2;
            continue;
        }

        if input[i] != CONTROL_BYTE || i + 1 >= input.len() {
            i += 1;
            continue;
        }

        let next = input[i + 1];
        if next == CONTROL_BYTE {
            // Escaped literal `^^`: skip both bytes so the second `^` is not
            // interpreted as the start of a code page marker.
            i += 2;
            continue;
        }

        let next_codepage = if next == b'8' {
            if active == reset_codepage {
                // `^8` is kept verbatim and does not change the active code page.
                i += 2;
                continue;
            }
            Some(reset_codepage)
        } else {
            Codepage::try_from(char::from(next)).ok()
        };

        let Some(next_codepage) = next_codepage else {
            // Colour or escape marker (e.g. `^1`, `^v`): keep in the current segment.
            i += 1;
            continue;
        };

        if result.capacity() == 0 {
            result.reserve(input.len());
        }
        if seg_start < i {
            active.decode_into(&input[seg_start..i], result);
        }
        if next == b'8' {
            // `^8` resets both code page and colour, so preserve it in the output.
            result.push(CONTROL_CHAR);
            result.push('8');
        }

        active = next_codepage;
        active_is_multibyte = active.is_multibyte();
        i += 2;
        seg_start = i;
    }

    if seg_start == 0 && result.capacity() == 0 {
        return (0, active);
    }

    if seg_start < input.len() {
        active.decode_into(&input[seg_start..], result);
    }

    (seg_start, active)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_codepage_byte_mappings() {
        // Fixed wire bytes distinguish the Windows encodings from the former ISO
        // substitutes and the three formerly transposed Asian encodings.
        let cases: [(Codepage, &str, &[u8]); 10] = [
            (Codepage::Latin, "é", b"\xe9"),
            (Codepage::European, "š", b"\x9a"),
            (Codepage::Turkish, "ı", b"\xfd"),
            (Codepage::Baltic, "Ą", b"\xc0"),
            (Codepage::Japanese, "あ", b"\x82\xa0"),
            (Codepage::Cyrillic, "я", b"\xff"),
            (Codepage::Greek, "€", b"\x80"),
            (Codepage::TraditionalChinese, "中", b"\xa4\xa4"),
            (Codepage::SimplifiedChinese, "中", b"\xd6\xd0"),
            (Codepage::Korean, "한", b"\xc7\xd1"),
        ];
        for (codepage, text, wire) in cases {
            assert_eq!(to_lossy_bytes_with_codepage(text, codepage).as_ref(), wire);
            assert_eq!(to_lossy_string_with_codepage(wire, codepage), text);
            let marked = [vec![b'^', char::from(codepage) as u8], wire.to_vec()].concat();
            assert_eq!(to_lossy_string(&marked), text);
        }
    }

    #[test]
    fn context_helpers_use_configured_codepage_and_preserve_padding() {
        let mut buf = bytes::BytesMut::new();
        crate::EncodeContext::new(&mut buf)
            .encode_codepage_with_codepage("msg", "ě^8č", 12, Some(4), true, Codepage::European)
            .unwrap();
        assert_eq!(buf.as_ref(), b"\xec^8\xe8\0\0\0\0");
        let mut buf = buf.freeze();
        let decoded = crate::DecodeContext::new(&mut buf)
            .decode_codepage_with_codepage("msg", 12, Codepage::European)
            .unwrap();
        assert_eq!(decoded, "ě^8č");
        assert!(buf.is_empty());
    }

    #[test]
    fn configurable_default_and_reset() {
        assert_eq!(
            to_lossy_string_with_codepage(b"\xec^L\xff^8\xe8", Codepage::European),
            "ěÿ^8č"
        );
        assert_eq!(
            to_lossy_string_with_codepage(b"^1\xec", Codepage::European),
            "^1ě"
        );
        assert_eq!(
            to_lossy_bytes_with_codepage("ěč", Codepage::European).as_ref(),
            b"\xec\xe8"
        );
    }

    #[test]
    fn encoder_tracks_explicit_markers_and_resets() {
        for default in [Codepage::Latin, Codepage::European, Codepage::Cyrillic] {
            for text in ["ě^8ÿ", "^Cя^8ě", "^^Cě^8ÿ", "ě^Lÿ", "ě^8č"] {
                let bytes = to_lossy_bytes_with_codepage(text, default);
                let expected = text.replace("^C", "").replace("^L", "");
                // Escaped markers remain literal.
                let expected = if text.starts_with("^^") {
                    text.to_string()
                } else {
                    expected
                };
                assert_eq!(to_lossy_string_with_codepage(&bytes, default), expected);
            }
        }
    }

    #[test]
    fn codepage_conversions() {
        let markers = ['L', 'E', 'T', 'B', 'J', 'C', 'G', 'H', 'S', 'K'];
        for (id, marker) in (0_u8..).zip(markers) {
            let codepage = Codepage::try_from(id).unwrap();
            assert_eq!(u8::from(codepage), id);
            assert_eq!(char::from(codepage), marker);
            assert_eq!(Codepage::try_from(marker), Ok(codepage));
        }
        for id in 10..=u8::MAX {
            assert_eq!(
                Codepage::try_from(id),
                Err(CodepageError::InvalidIdentifier(id))
            );
        }
        for marker in ['8', 'l', '^', '0', 'é'] {
            assert_eq!(
                Codepage::try_from(marker),
                Err(CodepageError::InvalidMarker(marker))
            );
        }
        assert_eq!(Codepage::default(), Codepage::Latin);
    }

    #[test]
    fn reset_restores_latin_and_preserves_colour_control() {
        assert_eq!(to_lossy_string(b"^C\xff^8\xff"), "я^8ÿ");
    }

    #[test]
    fn test_codepage_hello_world() {
        let output = to_lossy_bytes("Hello");

        assert_eq!(output, "Hello".as_bytes(),);
    }

    #[test]
    fn test_keep_ascii() {
        let raw = " ! \" # $ % & ' ( ) * + , - . / 0 1 2 3 4 5 6 7 8 9 : ; < = > ? @ A B C D E F G H I J K L M N O P Q R S T U V W X Y Z [ \\ ] ^ _ ` a b c d e f g h i j k l m n o p q r s t u v w x y z { | } ~";
        let output = to_lossy_bytes(raw);

        assert_eq!(output, raw.as_bytes(),);
    }

    #[test]
    fn test_all_codepages() {
        let raw = [
            // (expected codepage, input utf-8)
            // Each item should include some ascii characters AND codepage required items to ensure
            // that we dont start adding extra Latin-1 encodings when not necessary.
            // This is because all codepages share ascii
            ('E', "ěš 9 "),
            ('C', "шю 10 "),
            ('L', "ýþ 12 "),
            ('G', "ώλ 13 "),
            ('T', "ış 14 "),
            ('B', "ūņ 15 "),
            ('J', "ﾏ美 16"),
        ];

        let input = raw.iter().map(|e| e.1).collect::<String>();

        let generated_output = to_lossy_bytes(&input);

        let mut expected_output: Vec<u8> = Vec::new();
        raw.iter().for_each(|x| {
            // Not using fold to avoid the copying of the accumulator
            let cp = Codepage::try_from(x.0).unwrap().encoding();
            let (cow, _, error) = cp.encode(x.1);
            assert!(!error);
            expected_output.push(b'^');
            expected_output.push(x.0 as u8);
            expected_output.extend_from_slice(&cow);
        });

        // did the generated output match what we think it should be?
        assert_eq!(generated_output, expected_output);

        // when we convert both the generated and expected output back, do they match the original
        // input?
        assert_eq!(input, to_lossy_string(&generated_output));
        assert_eq!(input, to_lossy_string(&expected_output));
    }

    // sample utf-8 strings from https://www.cl.cam.ac.uk/~mgk25/ucs/examples/quickbrown.txt

    #[test]
    fn test_codepage_to_hungarian() {
        // flood-proof mirror-drilling machine
        let as_bytes = to_lossy_bytes("Árvíztűrő tükörfúrógép");

        assert_eq!(to_lossy_string(&as_bytes), "Árvíztűrő tükörfúrógép",);
    }

    #[test]
    fn test_codepage_to_mixed() {
        // flood-proof mirror-drilling machine
        let as_bytes = to_lossy_bytes("TEST Árvíztűrő tükörfúrógép");

        assert_eq!(to_lossy_string(&as_bytes), "TEST Árvíztűrő tükörfúrógép",);
    }

    #[test]
    fn test_propagate_eight() {
        // flood-proof mirror-drilling machine
        let as_bytes = to_lossy_bytes("^8TEST");

        assert_eq!(to_lossy_string(&as_bytes), "^8TEST",);
    }

    #[test]
    fn test_retain_colours() {
        let raw = "^1abc ^2efg";
        let as_bytes = to_lossy_bytes(raw);

        assert_eq!(as_bytes, raw.as_bytes());
    }

    #[test]
    fn test_retain_escaping() {
        let raw = "^^";
        let as_bytes = to_lossy_bytes(raw);
        assert_eq!(as_bytes, raw.as_bytes());
        assert_eq!(raw, to_lossy_string(&as_bytes));
    }

    #[test]
    fn test_escaped_codepage_does_not_convert() {
        for codepage in ['L', 'G', 'C', 'E', 'T', 'B', 'J', 'H', 'S', 'K', '8'] {
            let raw = format!("^^{}1", codepage);
            let as_string = to_lossy_string(raw.as_bytes());
            assert_eq!(as_string, raw);
        }
    }

    #[test]
    fn test_does_not_escape() {
        let raw = "| test | * : \\ / ? \" < > # ^";
        assert_eq!(to_lossy_bytes(raw), raw.as_bytes());
    }

    #[test]
    fn single_byte_lfs_overrides_decode_and_encode() {
        // Standalone single-byte overrides (including ASCII 0x5C in Japanese/Korean).
        let cases: [(Codepage, &[u8], &str); 6] = [
            (Codepage::Japanese, b"100\\", "100¥"),
            (Codepage::Japanese, b"\x80", "€"),
            (Codepage::Korean, b"100\\", "100₩"),
            (Codepage::Korean, b"\x80", "€"),
            (Codepage::TraditionalChinese, b"\x80", "€"),
            (Codepage::Latin, b"100\\", "100\\"),
        ];

        for (codepage, wire, text) in cases {
            assert_eq!(to_lossy_string_with_codepage(wire, codepage), text);
            assert_eq!(to_lossy_bytes_with_codepage(text, codepage).as_ref(), wire);
            let marked = [vec![b'^', char::from(codepage) as u8], wire.to_vec()].concat();
            assert_eq!(to_lossy_string(&marked), text);
        }
    }

    #[test]
    fn shift_jis_trail_bytes_0x5c_and_0x80_are_not_overridden() {
        // 0x81 0x5C = '―', 0x8C 0x5C = '圭', 0x81 0x80 = '÷', followed by standalone 0x5C ('¥') and 0x80 ('€').
        let wire = b"\x81\x5c\x8c\x5c\x81\x80\x5c\x80";
        assert_eq!(
            to_lossy_string_with_codepage(wire, Codepage::Japanese),
            "―圭÷¥€"
        );
        assert_eq!(
            to_lossy_bytes_with_codepage("―圭÷¥€", Codepage::Japanese).as_ref(),
            wire
        );
    }

    #[test]
    fn won_sign_and_backslash_round_trip_across_codepages() {
        // Won sign is only representable via Korean's 0x5C override.
        let won = to_lossy_bytes("₩");
        assert_eq!(won.as_ref(), b"^K\x5c");
        assert_eq!(to_lossy_string(&won), "₩");

        // Literal backslash in Japanese/Korean must switch codepage so LFS does not render ¥/₩.
        for codepage in [Codepage::Japanese, Codepage::Korean] {
            let encoded = to_lossy_bytes_with_codepage("a\\b", codepage);
            assert_eq!(encoded.as_ref(), b"a^L\\b");
            assert_eq!(to_lossy_string_with_codepage(&encoded, codepage), "a\\b");
        }

        // Explicit ^J/^K marker followed by backslash in an otherwise ASCII string.
        let marked = to_lossy_bytes("^J\\");
        assert_eq!(marked.as_ref(), b"^J^L\\");
        assert_eq!(to_lossy_string(&marked), "\\");

        // Auto-switching into Japanese and then encoding a backslash.
        let mixed = to_lossy_bytes("あ\\");
        assert_eq!(mixed.as_ref(), b"^J\x82\xa0^L\\");
        assert_eq!(to_lossy_string(&mixed), "あ\\");
    }

    #[test]
    fn bom_like_prefixes_are_not_stripped() {
        assert_eq!(to_lossy_string(b"\xff\xfe"), "ÿþ");
        assert_eq!(to_lossy_string(b"\xfe\xff"), "þÿ");
        assert_eq!(to_lossy_string(b"\xef\xbb\xbf"), "ï»¿");
    }

    #[test]
    fn cjk_0x5e_trail_byte_is_not_treated_as_control_marker() {
        // Shift-JIS 0x81 0x5E = '／'; followed by 'L' it must not be parsed as `^L`.
        let wire = to_lossy_bytes("／L");
        assert_eq!(wire.as_ref(), b"^J\x81\x5eL");
        assert_eq!(to_lossy_string(&wire), "／L");
    }

    #[test]
    fn coloured_ascii_stays_borrowed() {
        assert!(matches!(
            to_lossy_bytes("^1Hello ^2World"),
            Cow::Borrowed(_)
        ));
        assert!(matches!(
            to_lossy_string(b"^1Hello ^2World"),
            Cow::Borrowed(_)
        ));
    }

    #[test]
    fn long_strings_exceeding_scratch_buffer_round_trip() {
        // Exceeds SCRATCH_BUF_LEN on both encode and decode to exercise multiple
        // streaming OutputFull iterations across single-byte, CJK, and override chars.
        let chunk = "Árvíztűrő Привет こんにちは 100¥ 500₩ 20€ ";
        let long = chunk.repeat(20);
        assert!(long.len() > SCRATCH_BUF_LEN * 4);

        let encoded = to_lossy_bytes(&long);
        assert!(encoded.len() > SCRATCH_BUF_LEN * 2);
        assert_eq!(to_lossy_string(&encoded), long);
    }
}
