//! Background work of a node: heartbeat, flushes of usage and access days, and, while the
//! node leads, the GC jobs, the delivery of events to the sink and of webhook deliveries.

use crate::config::Gc;
use crate::meta::Election;
use crate::sink::{Failure, Sink};
use crate::webhook::Hooks;
use crate::wiring::Prod;
use oxabl_cache_core::Error;
use oxabl_cache_core::domain::webhook::DueWebhook;
use oxabl_cache_core::ids::WebhookId;
use oxabl_cache_core::ports::{Clock, MetadataStore};
use oxabl_cache_http::App;
use oxabl_cache_http::log::{Level, emit};
use serde_json::Value;
use std::collections::HashSet;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{MissedTickBehavior, interval, interval_at};

const HEARTBEAT: Duration = Duration::from_secs(10);
const ACCESS_FLUSH: Duration = Duration::from_secs(10);
const USAGE_FLUSH: Duration = Duration::from_secs(60);
const ELECTION: Duration = Duration::from_secs(1);
const NOTIFY: Duration = Duration::from_secs(5);
/// Batches one notify tick posts at most; the rest waits for the next tick.
const NOTIFY_BATCHES: usize = 10;
/// Webhooks posted to at once, each by its own task.
const WEBHOOKS_IN_FLIGHT: usize = 32;

async fn job<T>(
    app: &App<Prod>,
    name: &str,
    work: impl Future<Output = oxabl_cache_core::Result<T>>,
) -> Option<T> {
    match work.await {
        Ok(done) => Some(done),
        Err(Error::Fenced) => {
            resign(app);
            app.metrics.inc("oxabl_cache_gc_fenced_total", &[], 1);
            emit(Level::Warn, "gc_fenced", vec![("job", Value::from(name))]);
            None
        }
        Err(error) => {
            emit(
                Level::Warn,
                "background_job_failed",
                vec![
                    ("job", Value::from(name)),
                    ("error", Value::from(error.to_string())),
                ],
            );
            None
        }
    }
}

fn resign(app: &App<Prod>) {
    app.engine.resign_gc_leadership();
    app.set_gc_leader(false);
    app.metrics.set("oxabl_cache_gc_leader", &[], 0.0);
}

/// Flushes access days and usage counters; used on a timer and once more at shutdown.
pub(crate) async fn flush_counters(app: &App<Prod>) {
    job(app, "access_flush", app.engine.flush_access_days()).await;
    job(app, "usage_flush", app.flush_usage()).await;
}

async fn flush_loop(app: Arc<App<Prod>>, mut stop: watch::Receiver<bool>) {
    let mut heartbeat = interval(HEARTBEAT);
    let mut access = interval(ACCESS_FLUSH);
    let mut usage = interval(USAGE_FLUSH);
    for ticker in [&mut heartbeat, &mut access, &mut usage] {
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    }
    loop {
        tokio::select! {
            _ = heartbeat.tick() => { job(&app, "heartbeat", app.engine.heartbeat()).await; }
            _ = access.tick() => { job(&app, "access_flush", app.engine.flush_access_days()).await; }
            _ = usage.tick() => { job(&app, "usage_flush", app.flush_usage()).await; }
            _ = stop.changed() => return,
        }
    }
}

async fn pack_totals(app: &App<Prod>) -> oxabl_cache_core::Result<(u64, u64, u64, u64)> {
    app.engine
        .metadata()
        .transact(|tx| {
            let mut sums = (0, 0, 0, 0);
            for cache in tx.all_caches()? {
                let totals = tx.pack_totals(&cache.id)?;
                sums.0 += totals.live_bytes;
                sums.1 += totals.pending_bytes;
                sums.2 += totals.reclaimable_bytes;
                sums.3 += totals.stored_bytes;
            }
            Ok(sums)
        })
        .await
}

async fn publish_pack_bytes(app: &App<Prod>) {
    if let Some((live, pending, reclaimable, stored)) =
        job(app, "pack_totals", pack_totals(app)).await
    {
        for (state, bytes) in [
            ("live", live),
            ("pending", pending),
            ("reclaimable", reclaimable),
            ("stored", stored),
        ] {
            app.metrics
                .set("oxabl_cache_pack_bytes", &[("state", state)], bytes as f64);
        }
    }
}

/// Awaits a GC job and ends the tick when the job found this node fenced.
macro_rules! step {
    ($app:expr, $name:literal, $work:expr) => {{
        let done = job($app, $name, $work).await;
        if !$app.gc_leader() {
            return;
        }
        done
    }};
}

async fn gc_tick(app: &App<Prod>) {
    let retired = step!(app, "retention", app.engine.gc_retention());
    let evicted = step!(app, "eviction", app.engine.gc_eviction());
    step!(app, "mark", app.engine.gc_mark());
    let compacted = step!(app, "compaction", app.engine.gc_compaction());
    let swept = step!(app, "sweep", app.engine.gc_sweep());
    let torn_down = step!(app, "teardown", app.engine.gc_teardown());
    step!(app, "queued_scrubs", app.engine.run_queued_scrubs());
    step!(app, "close_ledger_days", app.engine.close_ledger_days());
    step!(
        app,
        "snapshot_stored_bytes",
        app.engine.snapshot_stored_bytes()
    );
    step!(app, "event_thresholds", app.engine.scan_event_thresholds());
    step!(app, "purge_events", app.engine.purge_events());

    if let Some(packs) = swept {
        app.metrics
            .inc("oxabl_cache_gc_swept_packs_total", &[], packs);
    }
    if let Some(report) = compacted {
        app.metrics
            .inc("oxabl_cache_gc_compacted_bytes_total", &[], report.bytes);
    }
    let now = app.engine.clock().now();
    app.metrics
        .set("oxabl_cache_gc_last_run_timestamp", &[], now as f64);
    publish_pack_bytes(app).await;
    let removed = torn_down.map_or(0, |report| report.caches + report.tenants);
    let changed = [
        retired.unwrap_or(0),
        evicted.unwrap_or(0),
        swept.unwrap_or(0),
        compacted.map_or(0, |report| report.packs),
        removed,
    ];
    if changed.iter().any(|count| *count > 0) {
        emit(
            Level::Info,
            "gc",
            vec![
                ("retired_entries", Value::from(changed[0])),
                ("evicted_entries", Value::from(changed[1])),
                ("swept_packs", Value::from(changed[2])),
                ("compacted_packs", Value::from(changed[3])),
                ("removed_tenants_and_caches", Value::from(changed[4])),
            ],
        );
    }
}

async fn weekly(app: &App<Prod>) {
    step!(app, "orphan_scan", app.engine.gc_orphans());
    let caches = job(app, "list_caches", async {
        app.engine
            .metadata()
            .transact(|tx| {
                Ok(tx
                    .all_caches()?
                    .into_iter()
                    .map(|cache| cache.id)
                    .collect::<Vec<_>>())
            })
            .await
    })
    .await;
    for cache in caches.unwrap_or_default() {
        step!(app, "scrub", app.engine.gc_scrub_cache(cache));
    }
}

async fn lead(app: &App<Prod>, election: &mut Election) -> bool {
    let was = app.gc_leader();
    let polled = match election.poll().await {
        Ok(leads) => leads,
        Err(error) => {
            emit(
                Level::Warn,
                "leader_election_failed",
                vec![("error", Value::from(error))],
            );
            false
        }
    };
    let leads = if polled && !was {
        match app.engine.assume_gc_leadership().await {
            Ok(_) => true,
            Err(error) => {
                emit(
                    Level::Warn,
                    "leader_takeover_failed",
                    vec![("error", Value::from(error.to_string()))],
                );
                false
            }
        }
    } else {
        polled
    };
    if leads != was {
        emit(
            Level::Info,
            if leads {
                "gc_leader_acquired"
            } else {
                "gc_leader_lost"
            },
            Vec::new(),
        );
    }
    if leads {
        app.set_gc_leader(true);
        app.metrics.set("oxabl_cache_gc_leader", &[], 1.0);
    } else {
        resign(app);
    }
    leads
}

async fn gc_loop(
    app: Arc<App<Prod>>,
    gc: Gc,
    mut election: Election,
    mut stop: watch::Receiver<bool>,
) {
    let mut election_tick = interval(ELECTION);
    election_tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut ticker = interval_at(tokio::time::Instant::now() + gc.interval, gc.interval);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut last_weekly = Instant::now();
    election_tick.tick().await;
    loop {
        tokio::select! {
            _ = election_tick.tick() => {
                let was = app.gc_leader();
                if lead(&app, &mut election).await && !was {
                    ticker.reset();
                    last_weekly = Instant::now();
                }
            }
            _ = ticker.tick() => {
                if !app.gc_leader() || !lead(&app, &mut election).await {
                    continue;
                }
                gc_tick(&app).await;
                if app.gc_leader() && last_weekly.elapsed() >= gc.orphan_scan {
                    weekly(&app).await;
                    last_weekly = Instant::now();
                }
            }
            _ = stop.changed() => break,
        }
    }
    resign(&app);
}

/// Posts due events in batches until none is due, a post fails or the tick's batches are
/// spent, then publishes the number still undelivered.
async fn deliver(app: &App<Prod>, sink: &Sink) {
    for _ in 0..NOTIFY_BATCHES {
        let Some(due) = job(app, "events_due", app.engine.due_events()).await else {
            return;
        };
        if due.is_empty() {
            break;
        }
        let count = due.len() as u64;
        match sink.post(&due, app.engine.clock().now()).await {
            Ok(()) => {
                for pending in &due {
                    let kind = pending.event.kind.name();
                    app.metrics
                        .inc("oxabl_cache_events_delivered_total", &[("kind", kind)], 1);
                }
                let ids = due.into_iter().map(|pending| pending.event.id).collect();
                job(app, "events_delivered", app.engine.events_delivered(ids)).await;
            }
            Err(failure) => {
                let reason = failure.reason();
                app.metrics.inc(
                    "oxabl_cache_events_failed_total",
                    &[("reason", reason)],
                    count,
                );
                let mut fields = vec![
                    ("events", Value::from(count)),
                    ("reason", Value::from(reason)),
                ];
                if let Failure::Status(status) = failure {
                    fields.push(("status", Value::from(status)));
                }
                emit(Level::Warn, "event_delivery_failed", fields);
                let dropped = job(app, "events_failed", app.engine.events_failed(due)).await;
                for event in dropped.unwrap_or_default() {
                    app.metrics.inc(
                        "oxabl_cache_events_dropped_total",
                        &[("kind", event.kind.name())],
                        1,
                    );
                    emit(
                        Level::Warn,
                        "event_dropped",
                        vec![
                            ("event", Value::from(event.id.to_string())),
                            ("kind", Value::from(event.kind.name())),
                        ],
                    );
                }
                break;
            }
        }
    }
    if let Some(pending) = job(app, "events_pending", app.engine.undelivered_events()).await {
        app.metrics
            .set("oxabl_cache_events_pending", &[], pending as f64);
    }
}

async fn notify_loop(app: Arc<App<Prod>>, sink: Sink, mut stop: watch::Receiver<bool>) {
    let mut ticker = interval(NOTIFY);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                if app.gc_leader() {
                    deliver(&app, &sink).await;
                }
            }
            _ = stop.changed() => return,
        }
    }
}

/// The webhooks a task is posting to now; a webhook leaves when its task ends, even by a
/// panic.
#[derive(Default)]
struct Busy(Mutex<HashSet<WebhookId>>);

impl Busy {
    /// The webhooks tasks hold now.
    fn held(&self) -> HashSet<WebhookId> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Claims `id` unless a task holds it or [`WEBHOOKS_IN_FLIGHT`] tasks run.
    fn claim(self: &Arc<Self>, id: WebhookId) -> Option<Claim> {
        let mut busy = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if busy.len() >= WEBHOOKS_IN_FLIGHT || !busy.insert(id) {
            return None;
        }
        Some(Claim(Arc::clone(self), id))
    }
}

struct Claim(Arc<Busy>, WebhookId);

impl Drop for Claim {
    fn drop(&mut self) {
        let mut busy = (self.0)
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        busy.remove(&self.1);
    }
}

fn count_delivery(app: &App<Prod>, outcome: &str) {
    app.metrics.inc(
        "oxabl_cache_webhook_deliveries_total",
        &[("outcome", outcome)],
        1,
    );
}

/// The fields of a webhook's log lines: never its URL or its secret.
fn hook_fields(hook: &DueWebhook, reason: &'static str) -> Vec<(&'static str, Value)> {
    vec![
        ("webhook", Value::from(hook.id.to_string())),
        ("cache", Value::from(hook.cache.to_string())),
        ("reason", Value::from(reason)),
    ]
}

/// Posts one webhook's due deliveries in order, and stops at its first failure: the
/// webhook then waits out its backoff. Only this webhook waits on its receiver.
async fn deliver_to(app: Arc<App<Prod>>, hooks: Arc<Hooks>, mut hook: DueWebhook, _claim: Claim) {
    for delivery in std::mem::take(&mut hook.deliveries) {
        if !app.gc_leader() {
            return;
        }
        let now = app.engine.clock().now();
        let failure = match hooks.post(&hook.url, &hook.secret, &delivery, now).await {
            Ok(()) => {
                count_delivery(&app, "delivered");
                let done = app.engine.webhook_delivered(hook.id, delivery.event.id);
                job(&app, "webhook_delivered", done).await;
                continue;
            }
            Err(failure) => failure,
        };
        let reason = failure.reason();
        count_delivery(&app, reason);
        let mut line = hook_fields(&hook, reason);
        if let Failure::Status(status) = failure {
            line.push(("status", Value::from(status)));
        }
        emit(Level::Warn, "webhook_delivery_failed", line);
        let failed = app
            .engine
            .webhook_failed(hook.id, delivery.clone(), reason.to_owned());
        let outcome = job(&app, "webhook_failed", failed)
            .await
            .unwrap_or_default();
        if outcome.dropped {
            app.metrics
                .inc("oxabl_cache_webhook_deliveries_dropped_total", &[], 1);
            let mut line = hook_fields(&hook, reason);
            line.push(("delivery", Value::from(delivery.event.id.to_string())));
            emit(Level::Warn, "webhook_delivery_dropped", line);
        }
        if outcome.disabled {
            app.metrics
                .inc("oxabl_cache_webhooks_disabled_total", &[], 1);
            emit(Level::Warn, "webhook_disabled", hook_fields(&hook, reason));
        }
        return;
    }
}

/// Starts a task for each webhook with due deliveries that no task held when they were read,
/// then publishes the number of webhook deliveries still undelivered. A task that ends
/// meanwhile may have delivered what was read, so its webhook waits for the next tick.
async fn deliver_webhooks(app: &Arc<App<Prod>>, hooks: &Arc<Hooks>, busy: &Arc<Busy>) {
    let held = busy.held();
    let Some(due) = job(app, "webhooks_due", app.engine.due_webhooks()).await else {
        return;
    };
    for hook in due.into_iter().filter(|hook| !held.contains(&hook.id)) {
        if let Some(claim) = busy.claim(hook.id) {
            tokio::spawn(deliver_to(Arc::clone(app), Arc::clone(hooks), hook, claim));
        }
    }
    let pending = app.engine.undelivered_webhook_deliveries();
    if let Some(pending) = job(app, "webhooks_pending", pending).await {
        app.metrics.set(
            "oxabl_cache_webhook_deliveries_pending",
            &[],
            pending as f64,
        );
    }
}

async fn webhook_loop(app: Arc<App<Prod>>, hooks: Hooks, mut stop: watch::Receiver<bool>) {
    let (hooks, busy) = (Arc::new(hooks), Arc::new(Busy::default()));
    let mut ticker = interval(NOTIFY);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                if app.gc_leader() {
                    deliver_webhooks(&app, &hooks, &busy).await;
                }
            }
            _ = stop.changed() => return,
        }
    }
}

/// Starts the background tasks; they end when `stop` changes. With a `sink`, the leader
/// posts due events to it every 5 s; it posts due webhook deliveries every 5 s in any case.
pub(crate) async fn spawn(
    app: &Arc<App<Prod>>,
    gc: Gc,
    mut election: Election,
    sink: Option<Sink>,
    hooks: Hooks,
    stop: &watch::Receiver<bool>,
) -> Vec<JoinHandle<()>> {
    lead(app, &mut election).await;
    let mut tasks = vec![
        tokio::spawn(flush_loop(Arc::clone(app), stop.clone())),
        tokio::spawn(gc_loop(Arc::clone(app), gc, election, stop.clone())),
        tokio::spawn(webhook_loop(Arc::clone(app), hooks, stop.clone())),
    ];
    if let Some(sink) = sink {
        tasks.push(tokio::spawn(notify_loop(
            Arc::clone(app),
            sink,
            stop.clone(),
        )));
    }
    tasks
}
