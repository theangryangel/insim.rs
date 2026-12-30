use bytes::Buf;

use crate::hex::HexDisplay;

/// DecodeContext
// XXX: Intentionally a slice, not `Bytes`. Using `Bytes` forces codecs to `split_to().freeze()`
// per packet, which promotes the incoming `BytesMut` to an Arc and adds atomic refcount traffic
// on every frame - even though decoded packets own their fields anyway. Same split as prost /
// bincode: `BytesMut` for framing and encoding, `&[u8]` for decoding.
#[derive(Debug)]
pub struct DecodeContext<'a> {
    /// The underlying slice being decoded
    pub buf: &'a [u8],
    trace_enabled: bool,
}

impl<'a> DecodeContext<'a> {
    /// New
    #[inline]
    pub fn new(buf: &'a [u8]) -> Self {
        Self {
            buf,
            trace_enabled: tracing::enabled!(tracing::Level::TRACE),
        }
    }

    /// Returns whether `TRACE`-level tracing was enabled when this context was created.
    #[inline]
    pub fn trace_enabled(&self) -> bool {
        self.trace_enabled
    }

    #[cold]
    fn wrap_err(err: super::DecodeError, name: &'static str) -> super::DecodeError {
        err.nested().context(name)
    }

    #[cold]
    fn op_traced<T, F>(
        &mut self,
        name: &'static str,
        is_prim: bool,
        f: F,
    ) -> Result<T, super::DecodeError>
    where
        F: FnOnce(&mut Self) -> Result<T, super::DecodeError>,
    {
        // Enter a span. Tracing will handle the "Parent > Child" indentation automatically.
        let span = if is_prim {
            tracing::Span::none()
        } else {
            tracing::trace_span!("decode", field = name)
        };
        let _entered = span.entered();

        // Snapshot the buffer state for the HexDump
        let start_buf = self.buf;

        // Execute the actual decode logic
        let result = f(self).map_err(|e| Self::wrap_err(e, name))?;

        // Log the consumed bytes
        let consumed = start_buf.len() - self.buf.len();
        if consumed > 0 {
            let slice = &start_buf[..consumed];
            let display_bytes = HexDisplay(slice);
            if is_prim {
                tracing::trace!(field = name, bytes = %display_bytes, "read");
            } else {
                tracing::trace!(bytes = %display_bytes);
            }
        }

        Ok(result)
    }

    /// The core execution wrapper. Handles:
    /// Naming the field in a tracing span.
    /// Capturing bytes for a tracing dump
    /// Mapping errors with breadcrumbs
    #[inline]
    fn op<T, F>(&mut self, name: &'static str, is_prim: bool, f: F) -> Result<T, super::DecodeError>
    where
        F: FnOnce(&mut Self) -> Result<T, super::DecodeError>,
    {
        if self.trace_enabled {
            return self.op_traced(name, is_prim, f);
        }

        f(self).map_err(|e| Self::wrap_err(e, name))
    }

    /// Read any type that implements our basic Decode trait
    #[inline]
    pub fn decode<T: super::Decode>(
        &mut self,
        name: &'static str,
    ) -> Result<T, super::DecodeError> {
        self.op(name, T::PRIMITIVE, |reader| T::decode(reader))
    }

    /// Paddding
    #[inline]
    pub fn pad(&mut self, name: &'static str, len: usize) -> Result<(), super::DecodeError> {
        self.op(name, true, |reader| {
            if reader.buf.remaining() < len {
                return Err(super::DecodeErrorKind::UnexpectedEof.into());
            }
            reader.buf.advance(len);
            Ok(())
        })
    }

    /// Read a primitive integer and convert it to a [std::time::Duration] in milliseconds.
    #[inline]
    pub fn decode_duration<T>(
        &mut self,
        name: &'static str,
    ) -> Result<std::time::Duration, super::DecodeError>
    where
        T: super::Decode + num_traits::ToPrimitive,
    {
        self.op(name, true, |ctx| {
            let raw = T::decode(ctx)?;
            raw.to_u64()
                .map(std::time::Duration::from_millis)
                .ok_or_else(|| {
                    super::DecodeErrorKind::OutOfRange {
                        min: 0,
                        max: u64::MAX as usize,
                        found: raw.to_usize().unwrap_or(usize::MAX),
                    }
                    .into()
                })
        })
    }

    /// Decode a codepage string of up to `len` bytes, consuming however many bytes remain up to
    /// `len`. For fixed-length fields the buffer will have exactly `len` bytes; for
    /// alignment-padded fields it may have fewer.
    pub fn decode_codepage(
        &mut self,
        name: &'static str,
        len: usize,
    ) -> Result<String, super::DecodeError> {
        self.decode_codepage_with_codepage(name, len, crate::string::codepages::Codepage::Latin)
    }

    /// Decode a string with an explicit initial/reset code page.
    pub fn decode_codepage_with_codepage(
        &mut self,
        name: &'static str,
        len: usize,
        codepage: crate::string::codepages::Codepage,
    ) -> Result<String, super::DecodeError> {
        self.op(name, true, |reader| {
            let take = reader.buf.remaining().min(len);
            let decoded = crate::string::codepages::to_lossy_string_with_codepage(
                crate::string::strip_trailing_nul(&reader.buf[..take]),
                codepage,
            )
            .into_owned();
            reader.buf.advance(take);
            Ok(decoded)
        })
    }

    /// Decode a string with an explicit initial/reset code page while also translating a wire
    /// byte offset `split` into the corresponding UTF-8 byte offset in the decoded string.
    pub fn decode_codepage_with_split(
        &mut self,
        name: &'static str,
        len: usize,
        split: usize,
        codepage: crate::string::codepages::Codepage,
    ) -> Result<(String, usize), super::DecodeError> {
        self.op(name, true, |reader| {
            let take = reader.buf.remaining().min(len);
            let stripped = crate::string::strip_trailing_nul(&reader.buf[..take]);
            let (decoded, utf8_split) = crate::string::codepages::to_lossy_string_with_split(
                stripped,
                split.min(stripped.len()),
                codepage,
            );
            let decoded = decoded.into_owned();
            reader.buf.advance(take);
            Ok((decoded, utf8_split))
        })
    }

    /// Decode an optional codepage string of up to `len` bytes. Returns `None` if all bytes are
    /// zero (field absent), otherwise behaves identically to `decode_codepage`.
    pub fn decode_optional_codepage(
        &mut self,
        name: &'static str,
        len: usize,
    ) -> Result<Option<String>, super::DecodeError> {
        self.op(name, true, |reader| {
            let take = reader.buf.remaining().min(len);
            let chunk = &reader.buf[..take];
            let decoded = if chunk.iter().all(|&b| b == 0) {
                None
            } else {
                Some(
                    crate::string::codepages::to_lossy_string(crate::string::strip_trailing_nul(
                        chunk,
                    ))
                    .into_owned(),
                )
            };
            reader.buf.advance(take);
            Ok(decoded)
        })
    }

    /// Special case: fixed length ascii string
    pub fn decode_ascii(
        &mut self,
        name: &'static str,
        len: usize,
    ) -> Result<String, super::DecodeError> {
        self.op(name, true, |reader| {
            if reader.buf.remaining() < len {
                return Err(super::DecodeErrorKind::UnexpectedEof.into());
            }
            let bytes = crate::string::strip_trailing_nul(&reader.buf[..len]);
            let decoded = String::from_utf8_lossy(bytes).into_owned();
            reader.buf.advance(len);
            Ok(decoded)
        })
    }
}
