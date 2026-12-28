use std::borrow::Cow;

// XXX: Box the inner error so `EncodeError` stays pointer-sized (8 bytes).
// Without this, `Result<(), EncodeError>` is ~64 bytes on the stack for every
// primitive field encode on the hot path.
#[derive(Debug, thiserror::Error)]
/// Encoding Error
pub struct EncodeError(Box<EncodeErrorInner>);

#[derive(Debug)]
struct EncodeErrorInner {
    context: Option<Cow<'static, str>>,
    kind: EncodeErrorKind,
}

impl EncodeError {
    /// Return the underlying kind of encode error.
    pub fn kind(&self) -> &EncodeErrorKind {
        &self.0.kind
    }

    /// Return the optional contextual label attached to this error.
    pub fn context_str(&self) -> Option<&str> {
        self.0.context.as_deref()
    }

    /// Add context to this error
    pub fn context(mut self, ctx: impl Into<Cow<'static, str>>) -> Self {
        self.0.context = Some(ctx.into());
        self
    }

    /// Create a nested error quickly
    pub fn nested(self) -> Self {
        Self(Box::new(EncodeErrorInner {
            context: None,
            kind: EncodeErrorKind::Nested {
                source: Box::new(self),
            },
        }))
    }
}

impl std::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut current: Option<&EncodeError> = Some(self);
        let mut first = true;

        while let Some(err) = current {
            if let Some(ctx) = &err.0.context {
                if !first {
                    f.write_str(" > ")?;
                }
                f.write_str(ctx)?;
                first = false;
            }

            match &err.0.kind {
                EncodeErrorKind::Nested { source } => current = Some(source),
                kind => {
                    if !first {
                        f.write_str(" > ")?;
                    }
                    write!(f, "{kind}")?;
                    break;
                },
            }
        }
        Ok(())
    }
}

impl From<EncodeErrorKind> for EncodeError {
    fn from(value: EncodeErrorKind) -> Self {
        Self(Box::new(EncodeErrorInner {
            context: None,
            kind: value,
        }))
    }
}

#[non_exhaustive]
#[derive(thiserror::Error, Debug)]
/// Kind of EncodeError
pub enum EncodeErrorKind {
    #[error("No variant match: {:?}", found)]
    /// No Variant
    NoVariantMatch {
        /// found
        found: u64,
    },

    /// String is not completely Ascii
    #[error("Not an ascii string")]
    NotAsciiString,

    /// Cannot convert
    #[error("Not an ascii char: {:?}", found)]
    NotAsciiChar {
        /// Found character
        found: char,
    },

    /// Value too large or small for field
    #[error("Out of valid range: min: {min}, max: {max}, found: {found}")]
    OutOfRange {
        /// Minimum valid size
        min: usize,
        /// Maximum valid size
        max: usize,
        /// found
        found: usize,
    },

    /// Nested error - designed to preserve the full chain of errors
    #[error("{source}")]
    Nested {
        /// Source
        #[source]
        source: Box<EncodeError>,
    },
}

impl EncodeErrorKind {
    /// Add context to this error
    pub fn context(self, ctx: impl Into<Cow<'static, str>>) -> EncodeError {
        EncodeError(Box::new(EncodeErrorInner {
            kind: self,
            context: Some(ctx.into()),
        }))
    }
}
