use base64::{Engine, engine::general_purpose::STANDARD};
use ring::{
    aead,
    rand::{SecureRandom, SystemRandom},
};

use a4n_error::AppError;

pub const PROVIDER_CREDENTIAL_KEY_ENV: &str = "A4N_PROVIDER_CREDENTIAL_KEY";
const FORMAT_VERSION: u8 = 1;

pub struct CredentialCipher(aead::LessSafeKey);

impl CredentialCipher {
    pub fn from_env() -> Result<Self, AppError> {
        let value = crate::required_non_empty_env_string(PROVIDER_CREDENTIAL_KEY_ENV)?;
        Self::from_base64(&value)
    }

    pub fn from_base64(value: &str) -> Result<Self, AppError> {
        let key = STANDARD.decode(value.trim()).map_err(|_| {
            AppError::ConfigError(format!(
                "{PROVIDER_CREDENTIAL_KEY_ENV} 必须是 32 字节密钥的 Base64"
            ))
        })?;
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, &key).map_err(|_| {
            AppError::ConfigError(format!(
                "{PROVIDER_CREDENTIAL_KEY_ENV} 必须是 32 字节密钥的 Base64"
            ))
        })?;
        Ok(Self(aead::LessSafeKey::new(key)))
    }

    pub fn encrypt(
        &self,
        owner_user_id: Option<i64>,
        connection_id: i64,
        version: i64,
        secret: &str,
    ) -> Result<Vec<u8>, AppError> {
        if secret.trim().is_empty() {
            return Err(AppError::InvalidArgument("API Key 不能为空".into()));
        }
        let aad = identity(owner_user_id, connection_id, version)?;
        let mut nonce = [0; aead::NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| AppError::ConfigError("无法生成凭证加密随机数".into()))?;
        let mut ciphertext = secret.as_bytes().to_vec();
        self.0
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(aad.as_bytes()),
                &mut ciphertext,
            )
            .map_err(|_| AppError::ConfigError("凭证加密失败".into()))?;
        let mut output = Vec::with_capacity(1 + nonce.len() + ciphertext.len());
        output.push(FORMAT_VERSION);
        output.extend_from_slice(&nonce);
        output.extend_from_slice(&ciphertext);
        Ok(output)
    }

    pub fn decrypt(
        &self,
        owner_user_id: Option<i64>,
        connection_id: i64,
        version: i64,
        ciphertext: &[u8],
    ) -> Result<String, AppError> {
        let aad = identity(owner_user_id, connection_id, version)?;
        if ciphertext.first() != Some(&FORMAT_VERSION)
            || ciphertext.len() < 1 + aead::NONCE_LEN + aead::AES_256_GCM.tag_len()
        {
            return Err(AppError::ConfigError("凭证密文格式无效".into()));
        }
        let mut nonce = [0; aead::NONCE_LEN];
        nonce.copy_from_slice(&ciphertext[1..1 + aead::NONCE_LEN]);
        let mut ciphertext = ciphertext[1 + aead::NONCE_LEN..].to_vec();
        let plaintext = self
            .0
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(aad.as_bytes()),
                &mut ciphertext,
            )
            .map_err(|_| AppError::ConfigError("凭证解密失败，请核对主密钥和连接版本".into()))?;
        String::from_utf8(plaintext.to_vec())
            .map_err(|_| AppError::ConfigError("凭证解密结果无效".into()))
    }
}

fn identity(
    owner_user_id: Option<i64>,
    connection_id: i64,
    version: i64,
) -> Result<String, AppError> {
    if owner_user_id.is_some_and(|id| id <= 0) || connection_id <= 0 || version <= 0 {
        return Err(AppError::InvalidArgument("凭证归属、连接或版本无效".into()));
    }
    Ok(format!(
        "a4n:provider:v1:{}:{connection_id}:{version}",
        owner_user_id.unwrap_or(0)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cipher(byte: u8) -> CredentialCipher {
        CredentialCipher::from_base64(&STANDARD.encode([byte; 32])).unwrap()
    }

    #[test]
    fn credentials_are_authenticated_and_bound_to_owner_connection_and_version() {
        let cipher = cipher(7);
        let ciphertext = cipher.encrypt(Some(10), 20, 1, "private-api-key").unwrap();
        assert!(
            !ciphertext
                .windows(15)
                .any(|bytes| bytes == b"private-api-key")
        );
        assert_eq!(
            cipher.decrypt(Some(10), 20, 1, &ciphertext).unwrap(),
            "private-api-key"
        );
        for (owner, connection, version) in [
            (Some(11), 20, 1),
            (None, 20, 1),
            (Some(10), 21, 1),
            (Some(10), 20, 2),
        ] {
            assert!(
                cipher
                    .decrypt(owner, connection, version, &ciphertext)
                    .is_err()
            );
        }
        let mut changed = ciphertext.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(cipher.decrypt(Some(10), 20, 1, &changed).is_err());
        assert!(
            super::tests::cipher(8)
                .decrypt(Some(10), 20, 1, &ciphertext)
                .is_err()
        );
        assert_ne!(
            ciphertext,
            cipher.encrypt(Some(10), 20, 1, "private-api-key").unwrap()
        );
    }

    #[test]
    fn rejects_invalid_keys_ciphertexts_and_identity_without_echoing_input() {
        let error = CredentialCipher::from_base64("secret-invalid-key")
            .err()
            .unwrap()
            .to_string();
        assert!(!error.contains("secret-invalid-key"));
        let cipher = cipher(3);
        for bytes in [vec![], vec![1; 12], vec![2; 64]] {
            assert!(cipher.decrypt(Some(1), 1, 1, &bytes).is_err());
        }
        assert!(cipher.encrypt(Some(0), 1, 1, "secret").is_err());
        assert!(cipher.encrypt(Some(1), 0, 1, "secret").is_err());
        assert!(cipher.encrypt(Some(1), 1, 0, "secret").is_err());
        assert!(cipher.encrypt(Some(1), 1, 1, " ").is_err());
    }
}
