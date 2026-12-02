//! A signed, static description of one available release.
//!
//! The macOS app never talks to the GitHub API: it fetches a small JSON manifest plus a
//! detached Ed25519 signature, then downloads the referenced archive only after the signature
//! and the archive hash match. Linux ships through AppImage and AUR, but the manifest format
//! and its verification are kept here because they are the only part of the update path that
//! can be tested without a server.

/// One downloadable archive.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Download {
    pub url: String,
    pub size: i64,
    pub sha256: String,
}

/// Release notes shown in the update prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Notes {
    pub title: String,
    pub highlights: Vec<String>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct UpdateManifest {
    pub schema: i32,
    pub channel: String,
    pub version: String,
    pub build: i64,
    /// The macOS minimum; parsed and ignored on Linux. Kept so one manifest serves both.
    #[cfg_attr(feature = "serde", serde(default, rename = "minMacOS"))]
    pub min_mac_os: Option<String>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub published_at: Option<String>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub download: Option<Download>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub notes: Option<Notes>,
}

impl UpdateManifest {
    pub fn display_version(&self) -> &str {
        &self.version
    }

    pub fn is_preview(&self) -> bool {
        self.channel == "preview" || self.version.contains('-')
    }

    /// Build number is the comparison key. Version strings are for display and release tags;
    /// comparing "0.9.2-preview" with "0.9.2" as strings would produce the wrong answer.
    pub fn is_newer(&self, current_build: i64) -> bool {
        self.build > current_build
    }

    /// `(major, minor, patch)` parsed from `minMacOS`, if it has at least two components.
    pub fn minimum_system_version(&self) -> Option<(u64, u64, u64)> {
        let parts: Vec<u64> = self
            .min_mac_os
            .as_deref()?
            .split('.')
            .map_while(|part| part.parse().ok())
            .collect();
        if parts.len() < 2 {
            return None;
        }
        Some((parts[0], parts[1], parts.get(2).copied().unwrap_or(0)))
    }

    /// Whether a host running `version` meets the manifest's minimum.
    pub fn supports_system_version(&self, version: (u64, u64, u64)) -> bool {
        let Some(minimum) = self.minimum_system_version() else {
            return true;
        };
        version >= minimum
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateManifestError {
    UnsupportedSchema(i32),
    InvalidBuild,
    MalformedJson,
}

impl std::fmt::Display for UpdateManifestError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedSchema(schema) => {
                write!(formatter, "更新清单版本 {schema} 不受支持。")
            }
            Self::InvalidBuild => write!(formatter, "更新清单缺少有效的 build 号。"),
            Self::MalformedJson => write!(formatter, "更新清单格式不正确。"),
        }
    }
}

impl std::error::Error for UpdateManifestError {}

/// Parses a manifest and enforces the two fields the update path relies on.
#[cfg(feature = "update")]
pub fn decode(data: &[u8]) -> Result<UpdateManifest, UpdateManifestError> {
    let manifest: UpdateManifest =
        serde_json::from_slice(data).map_err(|_| UpdateManifestError::MalformedJson)?;
    if manifest.schema != 1 {
        return Err(UpdateManifestError::UnsupportedSchema(manifest.schema));
    }
    if manifest.build <= 0 {
        return Err(UpdateManifestError::InvalidBuild);
    }
    Ok(manifest)
}

/// Verifies the detached `.sig` published next to each channel manifest.
///
/// The key arrives as standard base64 and unknown characters are ignored, matching what the
/// macOS verifier accepted for hand-copied keys.
#[cfg(feature = "update")]
pub fn verify(manifest_data: &[u8], signature: &[u8], public_key_base64: &str) -> bool {
    use base64::Engine;
    use ed25519_dalek::{Signature, VerifyingKey};

    let engine = base64::engine::general_purpose::STANDARD;
    let key_bytes = match engine.decode(
        public_key_base64
            .chars()
            .filter(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '+' | '/' | '=')
            })
            .collect::<String>(),
    ) {
        Ok(bytes) => bytes,
        Err(_) => return false,
    };
    let Ok(key) = VerifyingKey::from_bytes(&key_bytes.try_into().unwrap_or_default()) else {
        return false;
    };
    let Ok(signature) = Signature::from_slice(signature) else {
        return false;
    };
    key.verify_strict(manifest_data, &signature).is_ok()
}

/// Decodes the base64 text of a detached signature file.
#[cfg(feature = "update")]
pub fn decode_signature(data: &[u8]) -> Option<Vec<u8>> {
    use base64::Engine;

    let text = std::str::from_utf8(data).ok()?;
    base64::engine::general_purpose::STANDARD
        .decode(text.trim())
        .ok()
}

#[cfg(test)]
#[cfg(feature = "update")]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn decode_or_panic(text: &str) -> UpdateManifest {
        decode(text.as_bytes()).unwrap()
    }

    #[test]
    fn build_number_is_the_comparison_key() {
        let manifest = decode_or_panic(
            r#"{
              "schema": 1,
              "channel": "preview",
              "version": "0.9.2",
              "build": 31,
              "minMacOS": "14.0"
            }"#,
        );
        assert!(manifest.is_newer(29));
        assert!(!manifest.is_newer(31));
        assert!(!manifest.is_newer(32));
        assert!(manifest.supports_system_version((14, 0, 0)));
        assert!(!manifest.supports_system_version((13, 6, 0)));
    }

    #[test]
    fn preview_version_still_compares_by_build() {
        let manifest = decode_or_panic(
            r#"{"schema":1,"channel":"preview","version":"0.9.2-preview","build":31}"#,
        );
        assert!(manifest.is_preview());
        assert!(manifest.is_newer(29));
        assert_eq!(manifest.display_version(), "0.9.2-preview");
    }

    #[test]
    fn bad_schema_and_malformed_json_are_rejected() {
        assert_eq!(
            decode(br#"{"schema":2,"channel":"preview","version":"1","build":2}"#),
            Err(UpdateManifestError::UnsupportedSchema(2))
        );
        assert_eq!(decode(b"not json"), Err(UpdateManifestError::MalformedJson));
        assert_eq!(
            decode(br#"{"schema":1,"channel":"preview","version":"1","build":0}"#),
            Err(UpdateManifestError::InvalidBuild)
        );
    }

    #[test]
    fn optional_fields_may_be_absent() {
        let manifest =
            decode_or_panic(r#"{"schema":1,"channel":"stable","version":"1.0.0","build":1}"#);
        assert_eq!(manifest.download, None);
        assert_eq!(manifest.notes, None);
        assert_eq!(manifest.minimum_system_version(), None);
        assert!(manifest.supports_system_version((1, 0, 0)));
        assert!(!manifest.is_preview());
    }

    #[test]
    fn ed25519_signature_verification() {
        let key = SigningKey::from_bytes(&[7u8; 32]);
        let manifest = br#"{"schema":1,"channel":"preview","version":"0.9.2","build":31}"#;
        let signature = key.sign(manifest);
        let public_key = {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD.encode(key.verifying_key().to_bytes())
        };

        assert!(verify(manifest, &signature.to_bytes(), &public_key));

        let mut tampered = manifest.to_vec();
        tampered.push(0);
        assert!(!verify(&tampered, &signature.to_bytes(), &public_key));
        assert!(!verify(manifest, &signature.to_bytes(), "not base64"));
        assert!(!verify(manifest, &[0u8; 63], &public_key));
    }

    #[test]
    fn signature_files_are_base64_text() {
        use base64::Engine;

        let raw = vec![1u8, 2, 3, 4];
        let encoded = base64::engine::general_purpose::STANDARD.encode(&raw);
        assert_eq!(
            decode_signature(format!("{encoded}\n").as_bytes()),
            Some(raw)
        );
        assert_eq!(decode_signature(b"%%%"), None);
        assert_eq!(decode_signature(&[0xff, 0xfe]), None);
    }
}
