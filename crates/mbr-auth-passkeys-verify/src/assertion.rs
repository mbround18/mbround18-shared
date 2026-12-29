use serde::{Deserialize, Serialize};
use webauthn_rs_proto::PublicKeyCredential;

/// What the authenticator returned, as received. Serializes to JSON with unpadded base64url
/// strings and the field names browsers use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedAssertion {
    /// The credential that signed.
    #[serde(with = "base64url")]
    pub credential_id: Vec<u8>,
    /// The raw authenticator data.
    #[serde(with = "base64url")]
    pub authenticator_data: Vec<u8>,
    /// The raw client data JSON.
    #[serde(rename = "clientDataJSON", with = "base64url")]
    pub client_data_json: Vec<u8>,
    /// The signature over the authenticator data and the client data's hash.
    #[serde(with = "base64url")]
    pub signature: Vec<u8>,
}

impl From<&PublicKeyCredential> for SignedAssertion {
    fn from(credential: &PublicKeyCredential) -> Self {
        Self {
            credential_id: credential.raw_id.clone(),
            authenticator_data: credential.response.authenticator_data.clone(),
            client_data_json: credential.response.client_data_json.clone(),
            signature: credential.response.signature.clone(),
        }
    }
}

mod base64url {
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use serde::{Deserialize as _, Deserializer, Serializer, de};

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&URL_SAFE_NO_PAD.encode(bytes))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        URL_SAFE_NO_PAD.decode(text).map_err(de::Error::custom)
    }
}
