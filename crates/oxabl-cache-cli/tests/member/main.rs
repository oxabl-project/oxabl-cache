//! The `oxabl-cache` member command line, driven as a binary against the real server, with the
//! operator's `oxabl-cache-admin` for setup and the client library as oxabl uses it.

mod support;

mod approve;
mod audience;
mod cache_toml;
mod dictionary;
mod entries;
mod environment;
mod error_log;
mod flow;
mod flow_clients;
mod invite;
mod join_requests;
mod keyring;
mod login;
mod onboard;
mod owners;
mod roster_guards;
mod secrets;
mod tenant_access_policy;
mod tenant_cache_quota;
mod tenant_issuer;
mod tenant_reads;
mod tenant_session;
mod tenant_sign_in;
mod verify_sample;
mod webhook;
