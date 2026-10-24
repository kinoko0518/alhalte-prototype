//! Compression and decompression routines.

use std::io::{Read, Write};

use crate::{
    Encrypter, Tin, TinId,
    error::TinError,
    tin::opener::{
        Compression, ConvergentKey, Encryption, Opener, RoomKey, ZERO_NONCE,
        derive_convergent_id_and_key, encrypt_aes_256_gcm_siv,
    },
};

/// Intermediate representation of compressed tin content before encryption.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompressedTinContent {
    /// Compression algorithm used to produce `bin`.
    pub compression: Compression,
    /// Compressed bytes.
    pub bin: Vec<u8>,
}

/// Compresses `data` using the specified compression algorithm into a [`CompressedTinContent`].
pub fn compress(
    data: impl AsRef<[u8]>,
    compression: Compression,
) -> Result<CompressedTinContent, TinError> {
    let slice = data.as_ref();
    let bin = match compression {
        Compression::None => Ok(slice.to_vec()),
        Compression::Zstd => {
            zstd::encode_all(slice, 19).map_err(|e| TinError::Compression(e.to_string()))
        }
        Compression::Lz4 => Ok(lz4_flex::block::compress_prepend_size(slice)),
        Compression::Brotli => {
            let mut writer = brotli::CompressorWriter::new(Vec::new(), 4096, 11, 22);
            writer
                .write_all(slice)
                .and_then(|()| writer.flush())
                .map_err(|e| TinError::Compression(e.to_string()))?;
            Ok(writer.into_inner())
        }
    }?;
    Ok(CompressedTinContent { compression, bin })
}

/// Decompresses `data` using the specified compression algorithm.
pub fn decompress(data: &[u8], compression: Compression) -> Result<Vec<u8>, TinError> {
    match compression {
        Compression::None => Ok(data.to_vec()),
        Compression::Zstd => {
            zstd::decode_all(data).map_err(|e| TinError::Decompression(e.to_string()))
        }
        Compression::Lz4 => lz4_flex::block::decompress_size_prepended(data)
            .map_err(|e| TinError::Decompression(e.to_string())),
        Compression::Brotli => {
            let mut decompressor = brotli::Decompressor::new(data, 4096);
            let mut decompressed = Vec::new();
            decompressor
                .read_to_end(&mut decompressed)
                .map_err(|e| TinError::Decompression(e.to_string()))?;
            Ok(decompressed)
        }
    }
}

impl CompressedTinContent {
    /// Decompresses this `CompressedTinContent` back into uncompressed bytes.
    pub fn decompress(self) -> Result<Vec<u8>, TinError> {
        match self.compression {
            Compression::None => Ok(self.bin),
            other => decompress(&self.bin, other),
        }
    }

    /// Packages this compressed content into an unencrypted (`Plaintext`) [`Tin`].
    pub fn into_plaintext_tin(self) -> Tin {
        let opener = Opener::new(Encryption::Plaintext, self.compression);
        let mut wire_bytes = Vec::with_capacity(1 + self.bin.len());
        wire_bytes.push(opener.to_byte());
        wire_bytes.extend_from_slice(&self.bin);

        let tin_id = TinId(*blake3::hash(&wire_bytes).as_bytes());
        Tin::from_parts(tin_id, wire_bytes, self.compression, Encrypter::Plain)
    }

    /// Encrypts this compressed content using convergent encryption (`0001`).
    ///
    /// If the compression is `Compression::None`, the `TinId` and `ConvergentKey` are derived
    /// directly from `self.bin`. Otherwise, the content is decompressed to derive the
    /// convergent key from the original uncompressed plaintext.
    pub fn encrypt_convergently(self) -> Result<Tin, TinError> {
        let (tin_id, convergent_key) = match self.compression {
            Compression::None => derive_convergent_id_and_key(&self.bin),
            other => {
                let plaintext = decompress(&self.bin, other)?;
                derive_convergent_id_and_key(&plaintext)
            }
        };
        self.encrypt_convergently_with_derived(tin_id, convergent_key)
    }

    /// Encrypts this compressed content using pre-derived convergent `TinId` and `ConvergentKey`.
    pub fn encrypt_convergently_with_derived(
        self,
        tin_id: TinId,
        convergent_key: ConvergentKey,
    ) -> Result<Tin, TinError> {
        let opener = Opener::new(Encryption::Convergent, self.compression);
        let encrypted = encrypt_aes_256_gcm_siv(&convergent_key, &ZERO_NONCE, &self.bin)?;

        let mut wire_bytes = Vec::with_capacity(1 + encrypted.len());
        wire_bytes.push(opener.to_byte());
        wire_bytes.extend_from_slice(&encrypted);

        Ok(Tin::from_parts(
            tin_id,
            wire_bytes,
            self.compression,
            Encrypter::Convergent { convergent_key },
        ))
    }

    /// Encrypts this compressed content using room key encryption (`0010`) with the given key and nonce.
    pub fn encrypt_with_room_key(
        self,
        room_key: impl Into<RoomKey>,
        nonce: [u8; 12],
    ) -> Result<Tin, TinError> {
        let room_key = room_key.into();
        let opener = Opener::new(Encryption::RoomKey(nonce), self.compression);
        let encrypted = encrypt_aes_256_gcm_siv(&room_key, &nonce, &self.bin)?;

        let mut wire_bytes = Vec::with_capacity(1 + 12 + encrypted.len());
        wire_bytes.push(opener.to_byte());
        wire_bytes.extend_from_slice(&nonce);
        wire_bytes.extend_from_slice(&encrypted);

        let tin_id = TinId(*blake3::hash(&wire_bytes).as_bytes());
        Ok(Tin::from_parts(
            tin_id,
            wire_bytes,
            self.compression,
            Encrypter::RoomId { nonce, room_key },
        ))
    }
}
