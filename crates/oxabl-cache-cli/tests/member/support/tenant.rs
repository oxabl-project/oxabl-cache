//! People of a tenant for the tenant commands: its administrator and a member.

use std::path::PathBuf;

use oxabl_cache_e2e::idp::tokens;
use serde_json::{Value, json};

use super::person::{Person, write_secret};
use crate::approve::Joining;

impl Joining {
    /// The tenant administrator with a `tenant:admin` token, working in the repository.
    pub(crate) fn admin(&self) -> Person {
        let mut admin = Person::new("admin");
        admin.use_repo(self.world.repo.path());
        admin.use_token(&self.world.tenant_admin);
        admin
    }

    /// A member whose token holds `read` on the cache and nothing else.
    pub(crate) async fn reader(&self) -> Person {
        let mut member = Person::new("member");
        member.use_repo(self.world.repo.path());
        member.use_token(&self.world.token("member", &["read"], &self.cache).await);
        member
    }

    /// An ID token of the issuer for `audience`, minted at `age_secs` ago, with `extra` claims
    /// and a `jti` of its own, signed by the issuer's key.
    pub(crate) fn proof(&self, audience: &str, age_secs: i64, extra: Value) -> String {
        let mut claims = tokens::generic(&self.issuer, audience, "admin");
        let object = claims.as_object_mut().expect("object");
        object.insert("iat".into(), json!(tokens::now() - age_secs));
        object.insert("jti".into(), json!(oxabl_cache_e2e::random::hex(16)));
        object.extend(extra.as_object().expect("object").clone());
        tokens::sign(&self.key, &claims)
    }
}

impl Person {
    /// A file of this person's with `text` in it, readable by nobody else.
    pub(crate) fn secret_file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.file(name);
        write_secret(&path, text);
        path
    }
}
