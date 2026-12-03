//! The state every route shares.

use crate::dashboard::Dashboard;
use crate::limiter::RateLimiter;
use crate::metrics::Metrics;
use crate::public_admin::PublicAdmin;
use oxabl_cache_core::Engine;
use oxabl_cache_core::ports::{Clock, IdentityVerifier, MetadataStore, ObjectStore, PackAssembler};
use oxabl_cache_core::usecases::FlushReport;
use oxabl_cache_egress::{Cidr, Target};
use oxabl_cache_store_fs::FsStore;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The ports a deployment wires into the service.
pub trait Backend: Send + Sync + 'static {
    /// The metadata store.
    type Meta: MetadataStore;
    /// The object store.
    type Store: ObjectStore;
    /// The writer of pack bytes for compaction.
    type Assembler: PackAssembler;
    /// The source of time.
    type Clock: Clock;
    /// The verifier of OIDC identity tokens.
    type Verifier: IdentityVerifier;
}

/// The engine of a backend.
pub type AppEngine<B> = Engine<
    <B as Backend>::Meta,
    <B as Backend>::Store,
    <B as Backend>::Assembler,
    <B as Backend>::Clock,
>;

/// Limits for tenants created without explicit ones.
#[derive(Debug, Clone, Copy)]
pub struct TenantDefaults {
    /// Requests per second.
    pub rate: u32,
    /// Burst size.
    pub burst: u32,
}

/// The engine and the node-local state the routes need.
pub struct App<B: Backend> {
    /// The use cases.
    pub engine: AppEngine<B>,
    /// The identity verifier behind `POST /v1/auth/oidc`.
    pub verifier: B::Verifier,
    /// The local-disk store whose objects the object route serves; `None` for S3.
    pub local: Option<FsStore>,
    /// The metrics registry.
    pub metrics: Arc<Metrics>,
    /// Rates for tenants created without explicit ones.
    pub defaults: TenantDefaults,
    /// The web dashboard served under `/app/`, when one is configured.
    pub dashboard: Option<Dashboard>,
    pub(crate) public_admin: Option<PublicAdmin>,
    pub(crate) limiter: RateLimiter,
    webhook_ranges: Vec<Cidr>,
    leader: AtomicBool,
}

impl<B: Backend> App<B> {
    /// Wires the engine and its node-local state.
    pub fn new(
        engine: AppEngine<B>,
        verifier: B::Verifier,
        local: Option<FsStore>,
        metrics: Arc<Metrics>,
        defaults: TenantDefaults,
    ) -> Self {
        Self {
            engine,
            verifier,
            local,
            metrics,
            defaults,
            dashboard: None,
            public_admin: None,
            limiter: RateLimiter::default(),
            webhook_ranges: Vec::new(),
            leader: AtomicBool::new(false),
        }
    }

    /// Serves `dashboard` under `/app/`.
    #[must_use]
    pub fn with_dashboard(mut self, dashboard: Dashboard) -> Self {
        self.dashboard = Some(dashboard);
        self
    }

    /// Serves the operator API to scoped operator tokens on the public listener, and
    /// `/metrics` there when `public` has a metrics token.
    #[must_use]
    pub fn with_public_admin(mut self, public: PublicAdmin) -> Self {
        self.public_admin = Some(public);
        self
    }

    /// Lets webhook URLs name addresses in `ranges`, as the webhook sender may reach them;
    /// every other private or reserved address is refused.
    #[must_use]
    pub fn with_webhook_ranges(mut self, ranges: Vec<Cidr>) -> Self {
        self.webhook_ranges = ranges;
        self
    }

    /// The egress guard's check of a webhook URL: https on port 443, no credentials, and no
    /// address literal outside the allowed ranges. A name is checked when it is resolved.
    pub(crate) fn vet_webhook_url(&self, url: &str) -> Result<(), &'static str> {
        Target::parse(url, &self.webhook_ranges).map(|_| ())
    }

    /// Flushes this node's usage counters to the ledger and counts what the ledger
    /// ignored or dropped.
    pub async fn flush_usage(&self) -> oxabl_cache_core::Result<FlushReport> {
        let report = self.engine.flush_usage().await?;
        if report.ignored {
            self.metrics
                .inc("oxabl_cache_ledger_ignored_flushes_total", &[], 1);
        }
        if report.late_dropped > 0 {
            self.metrics.inc(
                "oxabl_cache_ledger_late_dropped_total",
                &[],
                report.late_dropped,
            );
        }
        Ok(report)
    }

    /// Records whether this node runs the garbage collector.
    pub fn set_gc_leader(&self, leader: bool) {
        self.leader.store(leader, Ordering::Relaxed);
    }

    /// Whether this node runs the garbage collector.
    pub fn gc_leader(&self) -> bool {
        self.leader.load(Ordering::Relaxed)
    }
}
