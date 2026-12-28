//! What is refused of a submission and of the calls that follow it, and a
//! Recovery Code refused before the consent is asked for.

use super::*;

// LA-50: a join submitted while a Library is on the device is refused, and so
// is one submitted while another is under way, which goes on undisturbed.
#[test]
fn a_join_is_refused_beside_a_library_and_beside_another_join() {
    let joining = Joining::new("one-at-a-time");
    let case = &joining.case;
    let first = case.token(DoorMode::Open);
    let second = case.token(DoorMode::Open);
    case.run(async {
        joining.begin(&first).await;
        let answered = joining.submit(&second, joining.typed()).await;
        assert_refused(&answered, StatusCode::UNPROCESSABLE_ENTITY, "join_refused");
        assert_eq!(
            answered.json()["message"],
            "A Library is already being joined."
        );
        joining.until(&first, "waiting").await;
        joining.call("/join/cancel", &first).await;

        create("already-here").await;
        let answered = joining.submit(&second, joining.typed()).await;
        assert_refused(&answered, StatusCode::UNPROCESSABLE_ENTITY, "join_refused");
        assert_eq!(
            answered.json()["message"],
            "A Library is already on this device. Open it with its Passphrase."
        );
    });
}

// LA-50, DK-10: everything that can be refused without asking anybody is: a
// folder that is none, a client nobody named, a Recovery Code that is missing or
// too long, and two Passphrases that differ. No consent page is asked for, and
// no refusal repeats what was typed.
#[test]
fn what_was_mistyped_is_refused_before_anybody_is_asked_for_a_consent() {
    let joining = Joining::new("mistyped");
    let case = &joining.case;
    let told = case.events();
    let too_long = "qpzry".repeat(60);
    case.run(async {
        for (field, value, word) in [
            ("folder", "https://example.com/drive/folders/abc", "folder"),
            ("folder", "https://drive.google.com/drive/my-drive", "Drive"),
            ("client_id", "  ", "client"),
            ("recovery_code", "", "Recovery Code"),
            ("recovery_code", too_long.as_str(), "too long"),
            ("passphrase_again", "another passphrase", "not the same"),
        ] {
            let token = case.token(DoorMode::Open);
            let answered = joining
                .submit(&token, joining.typed_with(field, value))
                .await;
            assert_refused(&answered, StatusCode::UNPROCESSABLE_ENTITY, "join_refused");
            let message = answered.json()["message"].as_str().unwrap().to_owned();
            assert!(message.contains(word), "{field}: {message}");
            for typed in [CHOSEN, CLIENT_ID, CLIENT_SECRET, &joining.code()] {
                assert!(!answered.text.contains(typed), "{}", answered.text);
            }
            if !value.trim().is_empty() {
                assert!(!answered.text.contains(value), "{}", answered.text);
            }
        }
        let token = case.token(DoorMode::Open);
        let mut empty = joining.typed_with("passphrase", "");
        empty["passphrase_again"] = json!("");
        let answered = joining.submit(&token, empty).await;
        assert_refused(&answered, StatusCode::UNPROCESSABLE_ENTITY, "join_refused");
    });
    assert_eq!(*told.lock().unwrap(), []);
    assert!(case.desktop.consent_url().is_none());
    assert_eq!(joining.kept(), Vec::<String>::new());
}

// LA-50: a Recovery Code with a mistyped character ends the join before the
// consent page is asked for, in a sentence that does not repeat it — and the
// window may try again, since the submission itself was taken.
#[test]
fn a_malformed_recovery_code_is_refused_before_the_consent() {
    let joining = Joining::new("malformed");
    let case = &joining.case;
    let told = case.events();
    let token = case.token(DoorMode::Open);
    let mut code = joining.code();
    let last = if code.pop() == Some('q') { 'p' } else { 'q' };
    code.push(last);
    let logs = CapturedLogs::capture();
    case.run(async {
        // More often than a window's token survives refused submissions.
        for _ in 0..=MAX_REFUSED {
            let typed = joining.typed_with("recovery_code", &code);
            let answered = joining.submit(&token, typed).await;
            assert_eq!(answered.status, StatusCode::OK, "{}", answered.text);
            let stands = joining.until(&token, "refused").await;
            let message = stands["message"].as_str().unwrap();
            assert!(message.contains("not a Recovery Code"), "{message}");
            assert!(!message.contains(&code), "{message}");
        }
    });
    assert_eq!(*told.lock().unwrap(), [], "no consent page was asked for");
    // EL-1: the log says a join was refused, and nothing of what was entered.
    logs.assert_free_of(&[&code, CHOSEN, CLIENT_SECRET, &token]);
    assert_eq!(joining.kept(), Vec::<String>::new());
}

// LA-22, LA-50: a join passes the fences a submission does: the door's own
// origin, and a token the door holds. Neither refusal reads what it brought.
#[test]
fn every_call_of_a_join_passes_the_doors_fences() {
    let joining = Joining::new("fenced");
    let case = &joining.case;
    let token = case.token(DoorMode::Open);
    let never_issued = Secret::draw().unwrap().encoded().to_string();
    case.run(async {
        for path in [
            "/join",
            "/join/consent",
            "/join/acknowledge",
            "/join/cancel",
        ] {
            let body = || Body::from(joining.typed().to_string());
            let mut elsewhere = case.post(path, &token, body());
            elsewhere
                .headers_mut()
                .insert("origin", "http://127.0.0.1:1".parse().unwrap());
            let answered = case.send(elsewhere).await;
            assert_refused(&answered, StatusCode::FORBIDDEN, "origin_refused");
            let answered = case.send(case.post(path, &never_issued, body())).await;
            assert_refused(
                &answered,
                StatusCode::UNAUTHORIZED,
                "authentication_required",
            );
        }
        let answered = case.send(case.look_at("/join", &never_issued)).await;
        assert_refused(
            &answered,
            StatusCode::UNAUTHORIZED,
            "authentication_required",
        );
    });
    assert!(!case.desktop.shared().joins.under_way());
}

// LA-24, LA-50: a submission refused before the join begins counts against the
// window's token, and the fifth ends it.
#[test]
fn refused_joins_count_against_the_window() {
    let joining = Joining::new("counted");
    let case = &joining.case;
    let told = case.events();
    let token = case.token(DoorMode::Open);
    case.run(async {
        for attempt in 1..=MAX_REFUSED {
            let typed = joining.typed_with("folder", "not a folder");
            let answered = joining.submit(&token, typed).await;
            assert_refused(&answered, StatusCode::UNPROCESSABLE_ENTITY, "join_refused");
            assert_eq!(answered.json()["ended"], attempt == MAX_REFUSED);
        }
    });
    assert_eq!(*told.lock().unwrap(), [Event::PassphraseWindowSpent]);
}
