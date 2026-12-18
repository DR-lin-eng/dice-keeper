use base64::{engine::general_purpose::STANDARD, Engine};
use chacha20poly1305::{
    aead::{rand_core::RngCore, Aead, KeyInit, OsRng},
    XChaCha20Poly1305, XNonce,
};
use dice_application::AppError;

#[derive(Clone)]
pub struct SecretCipher(XChaCha20Poly1305);

impl SecretCipher {
    pub fn from_base64_key(encoded: &str) -> Result<Self, AppError> {
        let key = STANDARD
            .decode(encoded)
            .map_err(|_| AppError::Validation("DICE_MASTER_KEY is not valid base64".into()))?;
        if key.len() != 32 {
            return Err(AppError::Validation(
                "DICE_MASTER_KEY must decode to 32 bytes".into(),
            ));
        }
        Ok(Self(XChaCha20Poly1305::new_from_slice(&key).map_err(
            |_| AppError::Internal("invalid master key".into()),
        )?))
    }

    pub fn encrypt(&self, plaintext: &[u8]) -> Result<String, AppError> {
        let mut nonce = [0u8; 24];
        OsRng.fill_bytes(&mut nonce);
        let ciphertext = self
            .0
            .encrypt(XNonce::from_slice(&nonce), plaintext)
            .map_err(|_| AppError::Internal("secret encryption failed".into()))?;
        let mut payload = nonce.to_vec();
        payload.extend(ciphertext);
        Ok(STANDARD.encode(payload))
    }

    pub fn decrypt(&self, encoded: &str) -> Result<Vec<u8>, AppError> {
        let payload = STANDARD
            .decode(encoded)
            .map_err(|_| AppError::Validation("invalid encrypted secret".into()))?;
        if payload.len() < 25 {
            return Err(AppError::Validation("invalid encrypted secret".into()));
        }
        self.0
            .decrypt(XNonce::from_slice(&payload[..24]), &payload[24..])
            .map_err(|_| AppError::Forbidden)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypted_secrets_round_trip_without_plaintext_leakage() {
        let cipher =
            SecretCipher::from_base64_key("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=").unwrap();
        let encrypted = cipher.encrypt(b"provider-secret").unwrap();
        assert!(!encrypted.contains("provider-secret"));
        assert_eq!(cipher.decrypt(&encrypted).unwrap(), b"provider-secret");
    }
}
