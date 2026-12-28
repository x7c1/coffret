//! A Google Drive for the cases that are not about Drive, holding what the
//! loopback bucket ([`stub_endpoint`](crate::stub_endpoint)) holds.
//!
//! A case creates a Library in the bucket, takes it off its device, and joins
//! it from a folder of this Drive: the join reads the Library's real objects,
//! and so does the open after it. Both the Drive and the device it is joined
//! onto are the calling thread's alone ([`StubDevice`]), so cases run beside
//! each other, and no process that did not ask for them has either.
//!
//! It is read and never written to, as a join and an open read it, and it
//! answers whatever grant it is asked with. What a real Drive decides about any
//! of that is the gateway's conformance suite's business.

mod answer;

mod drive;
pub use drive::StubDrive;

mod person;
pub use person::{decline, grant};

mod stub_device;
pub use stub_device::StubDevice;

mod stub_folder;
pub use stub_folder::StubFolder;

use std::cell::RefCell;
use std::sync::Arc;

use google_drive_store::HttpTransport;

thread_local! {
    static DRIVE: RefCell<Option<StubDrive>> = const { RefCell::new(None) };
}

/// The Drive this thread's calls go out to, where a case put one there.
pub(crate) fn on_this_thread() -> Option<Arc<dyn HttpTransport>> {
    DRIVE.with(|drive| {
        drive
            .borrow()
            .clone()
            .map(|drive| Arc::new(drive) as Arc<dyn HttpTransport>)
    })
}
