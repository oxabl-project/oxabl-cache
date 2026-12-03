//! The egress guard: which addresses an outbound call may never reach, name resolution done
//! by the server itself, and the one HTTPS client every call to an outside URL goes through.

mod address;
mod cidr;
mod client;
mod dns;
mod target;

pub use address::{is_forbidden, permitted};
pub use cidr::Cidr;
pub use client::{Answer, EgressError, GuardedClient, GuardedClientBuilder};
pub use dns::Resolver;
pub use hyper::Method;
pub use hyper::body::Bytes;
pub use target::Target;
