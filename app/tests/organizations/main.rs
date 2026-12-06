//! Organizations of the hosted service: making one, its members and their roles, invitations by
//! email, the audit log, and the 404 that someone outside an organization gets. Self-hosted, none
//! of it exists.

mod audit;
mod audit_paging;
mod invitations;
mod modes;
mod organizations;
mod roles;
mod support;
