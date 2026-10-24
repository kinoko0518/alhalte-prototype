//! Floating-point conversion traits (`From` / `TryFrom`) for `f16`, `f32`, and `f64`.

use half::f16;

use crate::TinError;
use crate::tin::TinContent;
use crate::tin::label::{LABEL_PRIMITIVE_F16, LABEL_PRIMITIVE_F32, LABEL_PRIMITIVE_F64};

macro_rules! impl_float_codec {
    ($type:ty, $label:ident, $size:expr) => {
        impl From<$type> for TinContent {
            fn from(value: $type) -> Self {
                Self::new($label, value.to_le_bytes().to_vec())
            }
        }

        impl TryFrom<TinContent> for $type {
            type Error = TinError;

            fn try_from(value: TinContent) -> Result<Self, Self::Error> {
                Self::try_from(&value)
            }
        }

        impl TryFrom<&TinContent> for $type {
            type Error = TinError;

            fn try_from(value: &TinContent) -> Result<Self, Self::Error> {
                if value.label != $label {
                    return Err(TinError::LabelMismatch {
                        expected: $label,
                        actual: value.label,
                    });
                }
                if value.payload.len() != $size {
                    return Err(TinError::InvalidPayloadLength {
                        expected: $size,
                        actual: value.payload.len(),
                    });
                }
                let mut buf = [0u8; $size];
                buf.copy_from_slice(&value.payload);
                Ok(<$type>::from_le_bytes(buf))
            }
        }
    };
}

impl_float_codec!(f16, LABEL_PRIMITIVE_F16, 2);
impl_float_codec!(f32, LABEL_PRIMITIVE_F32, 4);
impl_float_codec!(f64, LABEL_PRIMITIVE_F64, 8);
