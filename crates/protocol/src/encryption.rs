//! Stream encryption: AES-128 in CFB8 mode with the shared secret as both the
//! key and the initialization vector.
//!
//! The whole stream is encrypted, including frame lengths, and the state carries
//! over from one packet to the next.

use aes::Aes128;
use aes::cipher::{Array, BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};

pub struct Encryptor(cfb8::Encryptor<Aes128>);

impl Encryptor {
    pub fn new(secret: &[u8; 16]) -> Self {
        Self(cfb8::Encryptor::new(secret.into(), secret.into()))
    }

    /// Encrypts the next bytes of the stream in place.
    pub fn encrypt(&mut self, data: &mut [u8]) {
        // A block has one byte, so the second part is always empty.
        self.0.encrypt_blocks(Array::slice_as_chunks_mut(data).0);
    }
}

pub struct Decryptor(cfb8::Decryptor<Aes128>);

impl Decryptor {
    pub fn new(secret: &[u8; 16]) -> Self {
        Self(cfb8::Decryptor::new(secret.into(), secret.into()))
    }

    /// Decrypts the next bytes of the stream in place.
    pub fn decrypt(&mut self, data: &mut [u8]) {
        self.0.decrypt_blocks(Array::slice_as_chunks_mut(data).0);
    }
}
