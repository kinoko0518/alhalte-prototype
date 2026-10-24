//! Primitive conversion traits (`From` / `TryFrom`) for `bool`, `String`, `&str`, and `TinId`.

use crate::{
    LABEL_ALHALTE_TIN_ID, LABEL_PRIMITIVE_BOOL, TinError, TinId,
    tin::{TinContent, label::LABEL_PRIMITIVE_STRING},
};

impl From<String> for TinContent {
    fn from(value: String) -> Self {
        Self::new(LABEL_PRIMITIVE_STRING, value.into_bytes())
    }
}

impl From<&str> for TinContent {
    fn from(value: &str) -> Self {
        Self::new(LABEL_PRIMITIVE_STRING, value.as_bytes().to_vec())
    }
}

impl TryFrom<TinContent> for String {
    type Error = TinError;

    fn try_from(value: TinContent) -> Result<Self, Self::Error> {
        if value.label != LABEL_PRIMITIVE_STRING {
            return Err(TinError::LabelMismatch {
                expected: LABEL_PRIMITIVE_STRING,
                actual: value.label,
            });
        }
        String::from_utf8(value.payload).map_err(TinError::InvalidUtf8)
    }
}

impl TryFrom<&TinContent> for String {
    type Error = TinError;

    fn try_from(value: &TinContent) -> Result<Self, Self::Error> {
        if value.label != LABEL_PRIMITIVE_STRING {
            return Err(TinError::LabelMismatch {
                expected: LABEL_PRIMITIVE_STRING,
                actual: value.label,
            });
        }
        String::from_utf8(value.payload.clone()).map_err(TinError::InvalidUtf8)
    }
}

impl<'a> TryFrom<&'a TinContent> for &'a str {
    type Error = TinError;

    fn try_from(value: &'a TinContent) -> Result<Self, Self::Error> {
        if value.label != LABEL_PRIMITIVE_STRING {
            return Err(TinError::LabelMismatch {
                expected: LABEL_PRIMITIVE_STRING,
                actual: value.label,
            });
        }
        std::str::from_utf8(&value.payload)
            .map_err(|_| TinError::from(String::from_utf8(value.payload.clone()).unwrap_err()))
    }
}

impl From<bool> for TinContent {
    fn from(value: bool) -> Self {
        Self::new(LABEL_PRIMITIVE_BOOL, vec![if value { 1 } else { 0 }])
    }
}

impl TryFrom<TinContent> for bool {
    type Error = TinError;

    fn try_from(value: TinContent) -> Result<Self, Self::Error> {
        Self::try_from(&value)
    }
}

impl TryFrom<&TinContent> for bool {
    type Error = TinError;

    fn try_from(value: &TinContent) -> Result<Self, Self::Error> {
        if value.label != LABEL_PRIMITIVE_BOOL {
            return Err(TinError::LabelMismatch {
                expected: LABEL_PRIMITIVE_BOOL,
                actual: value.label,
            });
        }
        if value.payload.len() != 1 {
            return Err(TinError::InvalidPayloadLength {
                expected: 1,
                actual: value.payload.len(),
            });
        }
        match value.payload[0] {
            0 => Ok(false),
            1 => Ok(true),
            b => Err(TinError::InvalidBool(b)),
        }
    }
}

impl From<TinId> for TinContent {
    fn from(value: TinId) -> Self {
        Self::new(LABEL_ALHALTE_TIN_ID, value.0.to_vec())
    }
}

impl From<[u8; 32]> for TinContent {
    fn from(value: [u8; 32]) -> Self {
        Self::from(TinId(value))
    }
}

impl TryFrom<TinContent> for TinId {
    type Error = TinError;

    fn try_from(value: TinContent) -> Result<Self, Self::Error> {
        Self::try_from(&value)
    }
}

impl TryFrom<&TinContent> for TinId {
    type Error = TinError;

    fn try_from(value: &TinContent) -> Result<Self, Self::Error> {
        if value.label != LABEL_ALHALTE_TIN_ID {
            return Err(TinError::LabelMismatch {
                expected: LABEL_ALHALTE_TIN_ID,
                actual: value.label,
            });
        }
        if value.payload.len() != 32 {
            return Err(TinError::InvalidPayloadLength {
                expected: 32,
                actual: value.payload.len(),
            });
        }
        let mut buf = [0u8; 32];
        buf.copy_from_slice(&value.payload);
        Ok(TinId(buf))
    }
}

impl TryFrom<TinContent> for [u8; 32] {
    type Error = TinError;

    fn try_from(value: TinContent) -> Result<Self, Self::Error> {
        TinId::try_from(&value).map(TinId::into_bytes)
    }
}

impl TryFrom<&TinContent> for [u8; 32] {
    type Error = TinError;

    fn try_from(value: &TinContent) -> Result<Self, Self::Error> {
        TinId::try_from(value).map(TinId::into_bytes)
    }
}
