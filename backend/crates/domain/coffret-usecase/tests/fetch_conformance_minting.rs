//! The fetch suite's case about how Storage is enumerated, run against an
//! in-memory store that mints identifiers.
//!
//! On a store keyed by name a Container's name is its handle; on one that
//! mints identifiers only Storage can turn the name into a handle. A device
//! that replayed the records adding a Container keeps no handle for it, and
//! the listings it reads hold control objects alone, so the case that fetches
//! and trashes such Containers through a lookup of their names runs over a
//! double of that shape too, as part of an ordinary `cargo test`.

use coffret_usecase::fetch_conformance::{
    create_library, the_control_walks_list_no_container, FetchUnderTest,
};
use coffret_usecase::{InMemoryIndex, InMemoryMintingStore};

/// Small enough that a walk of the Containers would take several pages.
const PAGE_SIZE: usize = 3;

#[tokio::test]
async fn the_control_walks_list_no_container_on_a_minting_store() {
    let fixture = FetchUnderTest::new(
        Box::new(InMemoryMintingStore::new(PAGE_SIZE)),
        Box::new(InMemoryIndex::new()),
        Box::new(InMemoryIndex::new()),
    );
    create_library(&fixture).await;
    the_control_walks_list_no_container(&fixture).await;
}
