//! The typed client of the cache server, the `.oxabl/cache.toml` it leads to, and the pages and
//! sign-in that call it, against answers recorded from a real server.

mod billing;
mod cache_page;
mod cache_quota;
mod cache_toml;
mod caches_page;
mod client;
mod first_cache;
mod hosted;
mod identity_provider;
mod operator;
mod org_sessions;
mod owner_routes;
mod pages;
mod recorded;
mod sign_in;
mod sign_in_settings;
mod sign_out;
mod teardown;
#[path = "../shared/two_factor.rs"]
mod two_factor;
mod usage;
