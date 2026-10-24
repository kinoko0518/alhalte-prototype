//! Integer conversion traits (`From` / `TryFrom`) for `u8`..`u128` and `i8`..`i128`.

use crate::TinError;
use crate::tin::TinContent;
use crate::tin::label::{
    LABEL_PRIMITIVE_I8, LABEL_PRIMITIVE_I16, LABEL_PRIMITIVE_I32, LABEL_PRIMITIVE_I64,
    LABEL_PRIMITIVE_I128, LABEL_PRIMITIVE_U8, LABEL_PRIMITIVE_U16, LABEL_PRIMITIVE_U32,
    LABEL_PRIMITIVE_U64, LABEL_PRIMITIVE_U128,
};

macro_rules! impl_int_codec {
    ($type:ty, $label:ident, $size:expr) => {
        impl From<$type> for TinContent {
            fn from(val: $type) -> Self {
                Self::new($label, val.to_le_bytes().to_vec())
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

impl_int_codec!(u8, LABEL_PRIMITIVE_U8, 1);
impl_int_codec!(u16, LABEL_PRIMITIVE_U16, 2);
impl_int_codec!(u32, LABEL_PRIMITIVE_U32, 4);
impl_int_codec!(u64, LABEL_PRIMITIVE_U64, 8);
impl_int_codec!(u128, LABEL_PRIMITIVE_U128, 16);

impl_int_codec!(i8, LABEL_PRIMITIVE_I8, 1);
impl_int_codec!(i16, LABEL_PRIMITIVE_I16, 2);
impl_int_codec!(i32, LABEL_PRIMITIVE_I32, 4);
impl_int_codec!(i64, LABEL_PRIMITIVE_I64, 8);
impl_int_codec!(i128, LABEL_PRIMITIVE_I128, 16);
