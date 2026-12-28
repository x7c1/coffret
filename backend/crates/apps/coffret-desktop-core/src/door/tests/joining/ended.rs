//! How a join that got as far as its consent ends, and what it leaves on the
//! device.

use super::*;

// LA-50, LA-51, LA-24: a join submitted to the door is answered at once, asks
// for its consent, says each stage it passes through, and leaves the Library on
// the device and open, with nobody asked for the Passphrase again; and the
// window's token ends with it.
//
// EL-1, LA-25, LA-51: nothing the log holds of it carries the consent page's
// URL, either secret, the client's secret or the window's token, whichever
// crate wrote it, the Drive gateway among them.
#[test]
fn a_join_ends_with_the_library_open() {
    let joining = Joining::new("joined");
    let case = &joining.case;
    let told = case.events();
    let token = case.token(DoorMode::Open);
    let logs = CapturedLogs::capture();
    let url = case.run(async {
        let answered = joining.submit(&token, joining.typed()).await;
        assert_eq!(answered.status, StatusCode::OK, "{}", answered.text);
        assert_eq!(answered.json()["stage"], "joining");

        let stands = joining.until(&token, "waiting").await;
        assert_eq!(*told.lock().unwrap(), [Event::ConsentWaiting]);
        let url = joining.consent_url();
        assert!(url.starts_with("https://"), "{url}");
        assert!(!stands.to_string().contains("http"), "{stands}");

        // The page may be asked for again, and the window is still told no URL.
        let again = joining.call("/join/consent", &token).await;
        assert_eq!(again.json(), json!({ "stage": "waiting" }));
        assert_eq!(told.lock().unwrap().len(), 2);
        assert_eq!(joining.consent_url(), url);

        grant(&url);
        assert_eq!(joining.until_ended().await, crate::join::JoinStage::Ended);

        let served = case.desktop.served().expect("the Library is served");
        assert_eq!(served.name.as_deref(), Some("joined"));
        assert!(served.unlocked);
        let look = case.send(case.look_at("/join", &token)).await;
        assert_refused(&look, StatusCode::UNAUTHORIZED, "authentication_required");
        url
    });
    assert_eq!(
        *told.lock().unwrap(),
        [
            Event::ConsentWaiting,
            Event::ConsentWaiting,
            Event::LibraryOpened
        ]
    );
    assert!(case.desktop.consent_url().is_none(), "the wait is over");
    let id = joining.created.settings.library_id.to_hex();
    assert!(joining.kept().contains(&id), "{:?}", joining.kept());
    assert!(
        !joining.kept().iter().any(|name| name.contains("partial")),
        "{:?}",
        joining.kept()
    );

    let stages: Vec<String> = logs
        .at(tracing::Level::INFO)
        .iter()
        .filter(|event| event.message() == "a join moved on")
        .map(|event| event.field("stage").to_owned())
        .collect();
    assert_eq!(
        stages,
        ["joining", "waiting", "joining", "opening", "ended"]
    );
    assert!(
        logs.text().contains(r#""target":"google_drive_store"#),
        "the Drive gateway's lines are among those read"
    );
    let state = url
        .split('&')
        .find_map(|pair| pair.strip_prefix("state="))
        .expect("the URL carries a state");
    let code = joining.code();
    logs.assert_free_of(&[
        &url,
        state,
        "accounts.google.com",
        &code,
        joining.created.recovery_code.as_str(),
        CHOSEN,
        CLIENT_SECRET,
        &token,
    ]);
}

// LA-50: a consent refused in the browser ends the join with a sentence that
// says so and leaves nothing on the device; the next one from the same window
// succeeds.
#[test]
fn a_refused_consent_leaves_nothing_and_a_later_join_succeeds() {
    let joining = Joining::new("declined");
    let case = &joining.case;
    let token = case.token(DoorMode::Open);
    let logs = CapturedLogs::capture();
    let declined = case.run(async {
        let declined = joining.begin(&token).await;
        decline(&declined);
        let stands = joining.until(&token, "refused").await;
        assert_eq!(
            stands["message"],
            "The access was not granted in the browser, so nothing was joined. \
             Try again, and allow access on the page that opens."
        );
        assert_eq!(joining.kept(), Vec::<String>::new());

        grant(&joining.begin(&token).await);
        assert_eq!(joining.until_ended().await, crate::join::JoinStage::Ended);
        declined
    });
    assert!(case.desktop.served().is_some());
    // EL-1: nor does the log of a refused one hold what was entered or asked.
    logs.assert_free_of(&[&declined, &joining.code(), CHOSEN, CLIENT_SECRET, &token]);
}

// LA-50: a join cancelled from its window has left nothing on the device by the
// time the window is answered, and the next one succeeds.
#[test]
fn a_cancelled_join_leaves_nothing_and_a_later_join_succeeds() {
    let joining = Joining::new("cancelled");
    let case = &joining.case;
    let token = case.token(DoorMode::Open);
    case.run(async {
        joining.begin(&token).await;
        let answered = joining.call("/join/cancel", &token).await;
        assert_eq!(answered.json()["stage"], "refused", "{}", answered.text);
        assert_eq!(answered.json()["message"], "The join was cancelled.");
        assert_eq!(joining.kept(), Vec::<String>::new());
        assert!(case.desktop.consent_url().is_none());

        grant(&joining.begin(&token).await);
        assert_eq!(joining.until_ended().await, crate::join::JoinStage::Ended);
    });
    assert!(case.desktop.served().is_some());
}

// LA-50: the window closing ends the join the shell tells of it, and so does
// the app quitting; nothing of it is on the device once either call returns. A
// window opened after that is offered the form afresh, and its join succeeds.
#[test]
fn a_join_ends_with_its_window_and_with_the_app() {
    let joining = Joining::new("closed");
    let case = &joining.case;
    let first = case.token(DoorMode::Open);
    case.run(joining.begin(&first));
    case.desktop.cancel_join();
    assert_eq!(joining.kept(), Vec::<String>::new());
    assert!(!case.desktop.shared().joins.under_way());

    let second = case.token(DoorMode::Open);
    case.run(async {
        let described = case.send(case.look(&second)).await.json();
        assert_eq!(described["mode"], "join", "{described}");
        joining.begin(&second).await;
    });
    case.desktop.retire();
    assert_eq!(joining.kept(), Vec::<String>::new());
    assert!(!case.desktop.shared().joins.under_way());

    let third = case.token(DoorMode::Open);
    case.run(async {
        grant(&joining.begin(&third).await);
        assert_eq!(joining.until_ended().await, crate::join::JoinStage::Ended);
    });
    assert!(case.desktop.served().is_some());
    // With nothing under way there is nothing to give up, and what was joined
    // stays.
    case.desktop.cancel_join();
    let id = joining.created.settings.library_id.to_hex();
    assert!(joining.kept().contains(&id));
}

// LA-50: a folder that holds nothing of the Library yet is joined all the same,
// and the person is told before the Library is opened, which waits until they
// say they have read it.
#[test]
fn a_folder_holding_nothing_yet_is_told_of_before_the_library_opens() {
    let joining = Joining::new("nothing-yet");
    let case = &joining.case;
    let name = format!("coffret-{}", joining.created.settings.library_id.to_hex());
    joining.device.reaches(StubFolder::empty(FOLDER_ID, &name));
    let token = case.token(DoorMode::Open);
    case.run(async {
        grant(&joining.begin(&token).await);
        let stands = joining.until(&token, "notice").await;
        let message = stands["message"].as_str().unwrap();
        assert!(message.contains("nothing of this Library yet"), "{message}");
        assert!(case.desktop.served().is_none());

        joining.call("/join/acknowledge", &token).await;
        joining.until_ended().await;
    });
}

// LA-50: a Library that was joined and does not open is said to have been: the
// window falls back to the ordinary form, which now lists it, and its token
// stands for that form to submit.
#[test]
fn a_library_joined_and_not_opened_is_left_to_the_ordinary_form() {
    let joining = Joining::new("unopened");
    let case = &joining.case;
    let name = format!("coffret-{}", joining.created.settings.library_id.to_hex());
    joining.device.reaches(StubFolder::empty(FOLDER_ID, &name));
    let token = case.token(DoorMode::Open);
    case.run(async {
        grant(&joining.begin(&token).await);
        joining.until(&token, "notice").await;
        // The key file goes missing between the two.
        let dir = coffret_device::LibraryDir::on_this_device()
            .unwrap()
            .remove(0);
        std::fs::remove_file(dir.master_key_file()).unwrap();
        joining.call("/join/acknowledge", &token).await;
        let stands = joining.until(&token, "unopened").await;
        let message = stands["message"].as_str().unwrap();
        assert!(message.contains("key file is missing"), "{message}");

        let described = case.send(case.look(&token)).await.json();
        assert_eq!(described["mode"], "open", "{described}");
        assert_eq!(described["libraries"].as_array().map(Vec::len), Some(1));
    });
}

// LA-50: a window closed at what the join had to tell leaves the Library, which
// the device holds by then, unopened; the next window lists it.
#[test]
fn a_window_closed_at_the_notice_leaves_the_library_to_the_next_one() {
    let joining = Joining::new("notice-closed");
    let case = &joining.case;
    let id = joining.created.settings.library_id.to_hex();
    joining
        .device
        .reaches(StubFolder::empty(FOLDER_ID, &format!("coffret-{id}")));
    let token = case.token(DoorMode::Open);
    case.run(async {
        grant(&joining.begin(&token).await);
        joining.until(&token, "notice").await;
    });
    case.desktop.cancel_join();
    assert!(!case.desktop.shared().joins.under_way());
    assert!(case.desktop.served().is_none());

    let next = case.token(DoorMode::Open);
    let described = case.run(case.send(case.look(&next))).json();
    assert_eq!(described["mode"], "open", "{described}");
    assert_eq!(described["libraries"][0]["id"], id.as_str());
}

// LA-50: a join submitted just as the app quits goes no further. Quitting ends
// the tokens and then cancels the join under way, and a join that begins only
// after that cancel is stopped by its token alone, so the tokens are all that
// is ended here.
#[test]
fn a_join_submitted_as_the_app_quits_goes_no_further() {
    let joining = Joining::new("quitting");
    let case = &joining.case;
    let told = case.events();
    let token = zeroize::Zeroizing::new(case.token(DoorMode::Open).to_string());
    let passphrase = || coffret_device::Passphrase::from_bytes(CHOSEN.as_bytes().to_vec());
    case.run(async {
        let request = crate::join::JoinRequest {
            folder_id: Some(FOLDER_ID.to_owned()),
            client_id: CLIENT_ID.to_owned(),
            client_secret: None,
            recovery_code: zeroize::Zeroizing::new(joining.code()),
            passphrase: passphrase(),
            opening: passphrase(),
        };
        // Begun and not run yet, on the one thread there is.
        crate::join::begin(case.desktop.shared(), token, request).unwrap();
        case.desktop.shared().retire();
        let stage = joining.until_ended().await;
        assert!(
            matches!(stage, crate::join::JoinStage::Refused { .. }),
            "{stage:?}"
        );
    });
    assert_eq!(*told.lock().unwrap(), []);
    assert_eq!(joining.kept(), Vec::<String>::new());
}

// LA-50, FM-18: the form can be submitted with the folder left empty, or left
// out, and the Library its Recovery Code opens is found among those the account
// holds, joined and opened as one given its folder is.
#[test]
fn a_join_given_no_folder_finds_the_library_and_opens_it() {
    for (name, folder) in [("found-empty", Some("  ")), ("found-left-out", None)] {
        let joining = Joining::new(name);
        let case = &joining.case;
        let another = case.run(create("found-beside"));
        std::fs::remove_dir_all(&another.path).unwrap();
        let drive = StubDrive::of([
            StubFolder::holding("another-folder", &another.settings),
            StubFolder::holding(FOLDER_ID, &joining.created.settings),
        ]);
        joining.device.reaches(drive.clone());
        let token = case.token(DoorMode::Open);
        case.run(async {
            let mut typed = joining.typed();
            match folder {
                Some(folder) => typed["folder"] = json!(folder),
                None => drop(typed.as_object_mut().unwrap().remove("folder")),
            }
            let answered = joining.submit(&token, typed).await;
            assert_eq!(answered.status, StatusCode::OK, "{}", answered.text);
            joining.until(&token, "waiting").await;
            grant(&joining.consent_url());
            assert_eq!(joining.until_ended().await, crate::join::JoinStage::Ended);
        });
        assert!(drive.listed_the_account());
        let served = case.desktop.served().expect("the Library is served");
        assert_eq!(served.name.as_deref(), Some(name));
        assert!(served.unlocked);
    }
}

// LA-50: a join that finds no Library to take is refused in a sentence for each
// reason, which names no folder and repeats nothing entered, and leaves nothing
// on the device; so is a folder whose Library another Recovery Code opens.
#[test]
fn a_join_the_recovery_code_opens_nothing_for_says_why() {
    let joining = Joining::new("opens-nothing");
    let case = &joining.case;
    let another = case.run(create("another-library"));
    std::fs::remove_dir_all(&another.path).unwrap();
    let anothers = || StubFolder::holding(FOLDER_ID, &another.settings);
    let own = || StubFolder::holding(FOLDER_ID, &joining.created.settings);
    for (folders, folder, said) in [
        (vec![anothers()], "", "No Library in this Google account"),
        (vec![], "", "sees no Library"),
        (vec![own().withheld()], "", "could not be read"),
        (vec![anothers()], FOLDER_ID, "in that folder does not open"),
    ] {
        joining.device.reaches(StubDrive::of(folders));
        let token = case.token(DoorMode::Open);
        case.run(async {
            joining
                .submit(&token, joining.typed_with("folder", folder))
                .await;
            joining.until(&token, "waiting").await;
            grant(&joining.consent_url());
            let stands = joining.until(&token, "refused").await;
            let message = stands["message"].as_str().unwrap();
            assert!(message.contains(said), "{message}");
            for typed in [FOLDER_ID, CLIENT_ID, CLIENT_SECRET, CHOSEN, &joining.code()] {
                assert!(!message.contains(typed), "{message}");
            }
        });
        assert_eq!(joining.kept(), Vec::<String>::new(), "{said}");
        assert!(case.desktop.served().is_none());
    }
}

// LA-50: a folder that was given and whose objects could not be read is joined,
// since that says nothing against the Recovery Code, and the person is told that
// neither the name nor the code is established before an empty Library is opened.
#[test]
fn a_library_that_could_not_be_read_is_told_of_before_it_opens() {
    let joining = Joining::new("not-read");
    let case = &joining.case;
    let folder = StubFolder::holding(FOLDER_ID, &joining.created.settings);
    joining.device.reaches(folder.withheld());
    let token = case.token(DoorMode::Open);
    case.run(async {
        grant(&joining.begin(&token).await);
        let stands = joining.until(&token, "notice").await;
        let message = stands["message"].as_str().unwrap();
        assert!(message.contains("name could not be read"), "{message}");
        assert!(message.contains("may be another Library's"), "{message}");
        assert!(case.desktop.served().is_none());
    });
}
