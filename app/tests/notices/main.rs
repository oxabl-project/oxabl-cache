//! Notices of the hosted service: the cache server's events, received at `POST /hooks/cache`,
//! become mails to the people of the organization that owns the tenant, by role and as each person
//! chose. Self-hosted, none of it exists.

mod hook;
mod preferences;
mod recipients;
mod send;
mod support;
