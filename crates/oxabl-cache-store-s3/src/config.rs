//! What an S3 store needs to know about its bucket.

use std::fmt;
use std::path::PathBuf;
use url::Url;

/// A bucket on an S3-compatible endpoint.
#[derive(Debug, Clone)]
pub struct S3Config {
    /// The service endpoint, `http` or `https`.
    pub endpoint: Url,
    /// The signing region.
    pub region: String,
    /// The bucket name.
    pub bucket: String,
    /// Key prefix inside the bucket; empty for the bucket root.
    pub prefix: String,
    /// Path-style addressing (`endpoint/bucket/key`) instead of virtual-host style.
    pub path_style: bool,
    /// The access key id.
    pub access_key_id: S3Secret,
    /// The secret access key.
    pub secret_access_key: S3Secret,
}

/// A credential: a file read when the store opens, or a value the caller read. A value
/// never prints.
#[derive(Clone)]
pub enum S3Secret {
    /// A file holding the credential, trimmed of surrounding whitespace.
    File(PathBuf),
    /// The credential itself, and where it came from for messages.
    Value {
        /// Names the source in messages, such as `environment variable AWS_SECRET_ACCESS_KEY`.
        source: String,
        /// The credential.
        value: String,
    },
}

impl fmt::Debug for S3Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path) => f.debug_tuple("File").field(path).finish(),
            Self::Value { source, .. } => f
                .debug_struct("Value")
                .field("source", source)
                .field("value", &"[redacted]")
                .finish(),
        }
    }
}
