//! Billing: Stripe Checkout and the portal against a fake Stripe, Stripe's signed webhook, and
//! the billing rules on the organization and its tenant against the recorded cache server.

mod checkout;
mod config;
mod rules;
pub mod support;
mod webhook;
