//! The key pair that protects the shared secret of a connection.

use rsa::PrivateKey;
use rsa::pkcs8::EncodePublicKey;
use sha1::{Digest, Sha1};

/// The size used by vanilla. The key only lives as long as the server process.
const KEY_BITS: usize = 1024;

/// Why the key pair cannot be created.
#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error("cannot generate the encryption key")]
    Generate(#[from] rsa::Error),
    #[error("cannot encode the encryption key")]
    Encode(#[from] rsa::pkcs8::spki::Error),
}

/// The client did not prove that it uses the key of this server.
///
/// Deliberately says nothing more: details would help to attack the key.
#[derive(Debug, thiserror::Error)]
#[error("the client answered the encryption request incorrectly")]
pub struct InvalidAnswer;

/// The key that encrypts a connection. It cannot be printed, so that it never
/// ends up in a log.
pub struct SharedSecret([u8; 16]);

impl SharedSecret {
    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

/// The key pair of the server, new after every start.
pub struct ServerKey {
    private_key: PrivateKey,
    public_key: Vec<u8>,
}

impl ServerKey {
    pub fn generate() -> Result<Self, KeyError> {
        let private_key = PrivateKey::new(&mut getrandom::SysRng, KEY_BITS)?;
        let public_key = private_key.as_public_key().to_public_key_der()?;
        Ok(Self {
            public_key: public_key.into_vec(),
            private_key,
        })
    }

    /// The public key in the X.509 DER format.
    pub fn public_key(&self) -> &[u8] {
        &self.public_key
    }

    /// Decrypts the shared secret chosen by the client.
    ///
    /// `answer` must be the encrypted `challenge`. Takes about a millisecond of
    /// CPU time, so do not call it on an async thread.
    pub fn decrypt_answer(
        &self,
        secret: &[u8],
        answer: &[u8],
        challenge: [u8; 4],
    ) -> Result<SharedSecret, InvalidAnswer> {
        // Invalid padding is not reported, it only gives an unpredictable
        // result. Every failure looks the same to the client.
        let secret = self.private_key.pkcs1v15_decrypt(secret);
        let answer = self.private_key.pkcs1v15_decrypt(answer);
        match (secret.map(<[u8; 16]>::try_from), answer) {
            (Ok(Ok(secret)), Ok(answer)) if answer == challenge => Ok(SharedSecret(secret)),
            _ => Err(InvalidAnswer),
        }
    }

    /// Identifies this connection for the session server.
    pub fn server_hash(&self, secret: &SharedSecret) -> String {
        server_hash(secret, &self.public_key)
    }
}

fn server_hash(secret: &SharedSecret, public_key: &[u8]) -> String {
    // Vanilla starts with the server ID, which is always empty.
    let digest = Sha1::new()
        .chain_update(secret.as_bytes())
        .chain_update(public_key)
        .finalize();
    signed_hex(digest.into())
}

/// Writes a digest like `BigInteger.toString(16)` in Java: as a signed number
/// without leading zeros.
fn signed_hex(mut digest: [u8; 20]) -> String {
    let negative = digest[0] & 0x80 != 0;
    if negative {
        // Two's complement: invert the bits and add one.
        let mut carry = true;
        for byte in digest.iter_mut().rev() {
            (*byte, carry) = (!*byte).overflowing_add(carry.into());
        }
    }
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    let sign = if negative { "-" } else { "" };
    format!("{sign}{}", hex.trim_start_matches('0'))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use rsa::PublicKey;
    use rsa::pkcs8::DecodePublicKey;
    use sha1::{Digest, Sha1};

    use super::*;

    const CHALLENGE: [u8; 4] = [1, 2, 3, 4];

    fn encrypt(key: &ServerKey, data: &[u8]) -> Vec<u8> {
        PublicKey::from_public_key_der(key.public_key())
            .expect("a valid public key")
            .pkcs1v15_encrypt(data)
            .expect("short data")
    }

    #[test]
    fn secret_encrypted_by_the_client_is_decrypted() {
        let key = ServerKey::generate().expect("a key");

        let secret = key.decrypt_answer(
            &encrypt(&key, &[7; 16]),
            &encrypt(&key, &CHALLENGE),
            CHALLENGE,
        );

        assert_eq!(secret.expect("a valid answer").as_bytes(), &[7; 16]);
    }

    #[test]
    fn incorrect_answers_are_rejected() {
        let key = ServerKey::generate().expect("a key");
        let (secret, answer) = (encrypt(&key, &[7; 16]), encrypt(&key, &CHALLENGE));
        let mut damaged = answer.clone();
        damaged[20] ^= 1;

        for (name, secret, answer) in [
            ("wrong challenge", &secret, &encrypt(&key, &[1, 2, 3, 5])),
            ("damaged challenge", &secret, &damaged),
            ("short secret", &encrypt(&key, &[7; 15]), &answer),
            ("long secret", &encrypt(&key, &[7; 17]), &answer),
            ("not encrypted", &vec![7; 16], &answer),
            ("empty", &Vec::new(), &Vec::new()),
        ] {
            assert!(
                key.decrypt_answer(secret, answer, CHALLENGE).is_err(),
                "{name}"
            );
        }
    }

    #[test]
    fn server_hash_matches_vanilla() {
        // Generated together with the hashes by the official 26.3 `Crypt` class.
        let public_key = "30819f300d06092a864886f70d010101050003818d003081890281810090a3822cc8b20bcde020ead6891ebb2be0fead3e284d3ffcd550eb4ab84cc731111c2b70a95b4c1218c3416ac1e72970a2bab118a473a5470b92a08c0532a0f93fa857f3986b0782a9c49a96a7d9fa8666bc59f812f7410cac918753c93b74ad956d03b58efbdeaeb97b509f2576711799f44596160c48abe6500d3a1177adb50203010001";
        let public_key: Vec<u8> = (0..public_key.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&public_key[i..i + 2], 16).expect("hex"))
            .collect();
        for (first, hash) in [
            (0, "2f50e0249d19d3e50293f8afd067040e4d5a54cb"),
            (2, "-2c610ec83a861ea7cb8c0ef8b536a53340142c"),
        ] {
            let secret = SharedSecret([first, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
            assert_eq!(server_hash(&secret, &public_key), hash);
        }
    }

    #[test]
    fn hash_is_written_like_a_signed_java_number() {
        // Examples from the protocol documentation.
        for (text, hash) in [
            ("Notch", "4ed1f46bbe04bc756bcb17c0c7ce3e4632f06a48"),
            ("jeb_", "-7c9d5b0044c130109a5d7b5fb5c317c02b4e28c1"),
            ("simon", "88e16a1019277b15d58faf0541e11910eb756f6"),
        ] {
            assert_eq!(signed_hex(Sha1::digest(text).into()), hash);
        }
    }
}
