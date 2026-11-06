//! Serde helpers for `SecretString`, which `secrecy` deliberately does not implement for `str`.
//! Used only where a secret must be persisted (pending logins, sessions).

use secrecy::{ExposeSecret as _, SecretString};
use serde::{Deserialize as _, Deserializer, Serialize as _, Serializer};

pub(crate) fn serialize<S: Serializer>(s: &SecretString, ser: S) -> Result<S::Ok, S::Error> {
    s.expose_secret().serialize(ser)
}

pub(crate) fn deserialize<'de, D: Deserializer<'de>>(de: D) -> Result<SecretString, D::Error> {
    String::deserialize(de).map(SecretString::from)
}

pub(crate) mod opt {
    use secrecy::{ExposeSecret, SecretString};
    use serde::{Deserialize as _, Deserializer, Serialize as _, Serializer};

    #[allow(clippy::ref_option, reason = "serde `with` requires `&Option<T>`")]
    pub(crate) fn serialize<S: Serializer>(
        s: &Option<SecretString>,
        ser: S,
    ) -> Result<S::Ok, S::Error> {
        s.as_ref().map(ExposeSecret::expose_secret).serialize(ser)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        de: D,
    ) -> Result<Option<SecretString>, D::Error> {
        Option::<String>::deserialize(de).map(|o| o.map(SecretString::from))
    }
}
