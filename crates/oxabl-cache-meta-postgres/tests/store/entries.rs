//! The entries port: what a delete does to an entry that changed since it was read.

use crate::support::fresh;
use oxabl_cache_core::domain::cache::Cache;
use oxabl_cache_core::domain::entry::Entry;
use oxabl_cache_core::domain::pack::{Pack, PackState};
use oxabl_cache_core::domain::segment::{Segment, SegmentKind};
use oxabl_cache_core::domain::tenant::{Tenant, TenantStatus};
use oxabl_cache_core::ids::{
    CacheId, ClientRef, LookupId, PackId, PrincipalId, SegmentId, TenantId,
};
use oxabl_cache_core::ports::MetadataStore;

fn tenant() -> Tenant {
    Tenant {
        id: TenantId::random(),
        name: "acme".into(),
        status: TenantStatus::Active,
        hard_bytes: None,
        egress_bytes: None,
        rate: 50,
        burst: 200,
        created_at: 1,
        suspended_at: None,
    }
}

fn cache(tenant: TenantId) -> Cache {
    Cache {
        id: CacheId::random(),
        tenant,
        display_name: "c".into(),
        retention_days: 30,
        own_hard_bytes: Some(1000),
        epoch: 0,
        roster_version: 0,
        live_bytes: 0,
        pending_bytes: 0,
        created_at: 1,
    }
}

fn pack(cache: CacheId) -> Pack {
    Pack {
        cache,
        id: PackId::random(),
        namespace: [0; 16],
        uploader: PrincipalId::random(),
        client_ref: ClientRef::random(),
        size: 100,
        etag: None,
        live_bytes: 0,
        state: PackState::Pending,
        lease_until: 10,
        created_at: 1,
        dead_since: None,
        commit_digest: None,
        commit_statuses: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_an_entry_by_a_stale_segment_removes_nothing() {
    let owner = tenant();
    let owned = cache(owner.id);
    let row = pack(owned.id);
    let segment = |id: SegmentId| Segment {
        cache: owned.id,
        id,
        pack: row.id,
        offset: 24,
        length: 10,
        kind: SegmentKind::Artifact,
        created_at: 1,
        dead_since: None,
    };
    let (old, current) = (SegmentId::random(), SegmentId::random());
    let (namespace, lookup_id) = ([7u8; 16], LookupId::random());
    let entry = Entry {
        cache: owned.id,
        namespace,
        lookup_id,
        segment_id: current,
        dict_id: None,
        epoch: 0,
        record: vec![1, 2, 3],
        created_at: 1,
    };
    let (owner_row, owned_row, pack_row) = (owner.clone(), owned.clone(), row.clone());
    let (old_row, current_row) = (segment(old), segment(current));
    let (store, _database) = fresh().await;
    store
        .transact(move |tx| {
            tx.insert_tenant(&owner_row)?;
            tx.insert_cache(&owned_row, 1_000)?;
            tx.insert_pack(&pack_row)?;
            tx.insert_segment(&old_row)?;
            tx.insert_segment(&current_row)?;
            tx.insert_entry(&entry, 1)
        })
        .await
        .expect("setup");
    let cache_id = owned.id;
    let delete = |segment: SegmentId| {
        store.transact(move |tx| tx.delete_entry(&cache_id, &namespace, &lookup_id, &segment))
    };
    let exists = || {
        store.read(move |tx| {
            Ok(tx
                .entries_naming_segment(&cache_id, &current)?
                .iter()
                .any(|found| found.lookup_id == lookup_id))
        })
    };

    assert_eq!(
        delete(old).await,
        Ok(false),
        "an entry created again under another segment is not the one that was read"
    );
    assert_eq!(exists().await, Ok(true), "the stale delete changed nothing");
    assert_eq!(
        delete(current).await,
        Ok(true),
        "the current segment deletes it"
    );
    assert_eq!(exists().await, Ok(false));
    assert_eq!(
        delete(current).await,
        Ok(false),
        "a second delete finds nothing"
    );
}
