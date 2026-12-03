//! Building the application from a configuration.

use crate::assembler::FormatAssembler;
use crate::config::Config;
use crate::keys;
use crate::meta::{self, AnyMeta};
use crate::store::{self, AnyStore};
use oxabl_cache_core::Engine;
use oxabl_cache_http::{
    App, Backend, Dashboard, MeteredMeta, MeteredStore, Metrics, PublicAdmin, TenantDefaults,
};
use oxabl_cache_oidc::OidcVerifier;
use std::sync::Arc;

/// The production wiring: SQLite or Postgres metadata, the configured object store, the system clock.
pub(crate) struct Prod;

impl Backend for Prod {
    type Meta = MeteredMeta<AnyMeta>;
    type Store = MeteredStore<AnyStore>;
    type Assembler = FormatAssembler;
    type Clock = oxabl_cache_core::ports::SystemClock;
    type Verifier = OidcVerifier;
}

/// Opens the stores and wires the engine. `public_url` is the origin object URLs carry.
pub(crate) async fn build(config: &Config, public_url: &str) -> Result<Arc<App<Prod>>, String> {
    let meta = meta::open(&config.metadata).await?;
    let metrics = Arc::new(Metrics::default());
    let (store, local) = store::open(config, public_url).await?;
    let mut core = config.core.clone();
    if let Some(source) = &config.claim_key {
        core.claim_key = Some(keys::read_claim_key(source)?);
    }
    let verifier = OidcVerifier::new(config.oidc.clone())?;
    let engine = Engine::new(
        MeteredMeta::new(meta, Arc::clone(&metrics)),
        MeteredStore::new(store, Arc::clone(&metrics)),
        FormatAssembler,
        oxabl_cache_core::ports::SystemClock,
        core,
    );
    let app = App::new(
        engine,
        verifier,
        local,
        metrics,
        TenantDefaults {
            rate: config.default_rate,
            burst: config.default_burst,
        },
    );
    let app = app.with_webhook_ranges(config.webhooks.allowed_private_ranges.clone());
    let app = match &config.public_admin {
        Some(public) => app.with_public_admin(PublicAdmin::new(
            public.metrics_token.as_ref().map(|token| token.expose()),
        )),
        None => app,
    };
    let app = match &config.dashboard {
        Some(dashboard) => app.with_dashboard(
            Dashboard::load(&dashboard.dir, &dashboard.connect_src)
                .map_err(|error| format!("dashboard: {error}"))?,
        ),
        None => app,
    };
    Ok(Arc::new(app))
}
