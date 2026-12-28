//! Joining a Library kept in Google Drive from a window, on a device that holds
//! none (spec: LA-50, LA-51).

use std::path::Path;

use coffret_device::stub_drive::{decline, grant, StubDevice, StubDrive, StubFolder};
use coffret_device::CreatedLibrary;

use super::*;

mod ended;
mod refused;
mod shown;

/// The folder a case's Library is kept in, as Drive spells an ID.
const FOLDER_ID: &str = "1Stub-Folder_0123456789";

const CLIENT_ID: &str = "stub-client.apps.googleusercontent.com";
const CLIENT_SECRET: &str = "GOCSPX-stub-client-secret";

/// The Passphrase this device chooses, which is not the one the Library was
/// created with elsewhere.
const CHOSEN: &str = "a second device, a second passphrase";

/// A door over a device of the case's own that holds no Library, whose Google
/// Drive holds one another device created.
struct Joining {
    case: Case,
    created: CreatedLibrary,
    device: StubDevice,
    state: tempfile::TempDir,
}

impl Joining {
    fn new(name: &str) -> Self {
        testing::state_dir();
        let state = tempfile::tempdir().expect("a temporary directory must be available");
        let device = StubDevice::under(state.path().to_path_buf());
        let case = Case::new();
        let created = case.run(create(name));
        std::fs::remove_dir_all(&created.path).expect("another device's Library is not here");
        device.reaches(StubFolder::holding(FOLDER_ID, &created.settings));
        Self {
            case,
            created,
            device,
            state,
        }
    }

    fn code(&self) -> String {
        self.created.recovery_code.to_grouped_string()
    }

    /// What the window submits where everything is typed as it should be.
    fn typed(&self) -> Value {
        json!({
            "folder": format!("https://drive.google.com/drive/u/1/folders/{FOLDER_ID}?usp=sharing"),
            "client_id": CLIENT_ID,
            "client_secret": CLIENT_SECRET,
            "recovery_code": self.code(),
            "passphrase": CHOSEN,
            "passphrase_again": CHOSEN,
        })
    }

    /// The same with `field` typed as `value`.
    fn typed_with(&self, field: &str, value: &str) -> Value {
        let mut typed = self.typed();
        typed[field] = json!(value);
        typed
    }

    async fn submit(&self, token: &str, typed: Value) -> Answered {
        let body = Body::from(typed.to_string());
        self.case.send(self.case.post("/join", token, body)).await
    }

    async fn call(&self, path: &str, token: &str) -> Answered {
        self.case
            .send(self.case.post(path, token, Body::empty()))
            .await
    }

    /// Asks where the join stands until it stands at `stage`.
    async fn until(&self, token: &str, stage: &str) -> Value {
        for _ in 0..3000 {
            let answered = self.case.send(self.case.look_at("/join", token)).await;
            assert_eq!(answered.status, StatusCode::OK, "{}", answered.text);
            let stands = answered.json();
            if stands["stage"] == stage {
                return stands;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!(
            "the join never stood at {stage}: {:?}",
            self.case.desktop.shared().joins.stage()
        );
    }

    /// Asks where the join stands until none is under way, for one whose end
    /// ends the window's token as well.
    async fn until_ended(&self) -> crate::join::JoinStage {
        let joins = &self.case.desktop.shared().joins;
        for _ in 0..3000 {
            if !joins.under_way() {
                return joins.stage();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the join never ended: {:?}", joins.stage());
    }

    /// The consent page's URL, as the shell asks for it once it is told.
    fn consent_url(&self) -> String {
        let url = self.case.desktop.consent_url();
        url.expect("a join waits for a consent").expose().to_owned()
    }

    /// Submits a join, and has it wait for its consent.
    async fn begin(&self, token: &str) -> String {
        let answered = self.submit(token, self.typed()).await;
        assert_eq!(answered.status, StatusCode::OK, "{}", answered.text);
        self.until(token, "waiting").await;
        self.consent_url()
    }

    /// Every Library, account and staging directory on the device.
    fn kept(&self) -> Vec<String> {
        kept(self.state.path())
    }
}

fn kept(state: &Path) -> Vec<String> {
    ["libraries", "accounts"]
        .iter()
        .filter_map(|kind| std::fs::read_dir(state.join(kind)).ok())
        .flatten()
        .map(|entry| {
            let entry = entry.expect("a directory entry reads");
            entry.file_name().to_string_lossy().into_owned()
        })
        .collect()
}
