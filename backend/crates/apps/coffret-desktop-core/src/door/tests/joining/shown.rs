//! What a window is shown: the form that joins a Library, the ordinary one, or
//! the join under way.

use super::*;

// LA-50: a device with no Library is offered the form that joins one, and one
// that holds a Library the ordinary form.
#[test]
fn a_window_offers_to_join_only_where_there_is_no_library() {
    let joining = Joining::new("offered");
    let case = &joining.case;
    let token = case.token(DoorMode::Open);
    case.run(async {
        let described = case.send(case.look(&token)).await.json();
        assert_eq!(described["mode"], "join", "{described}");
        assert_eq!(described["join"]["stage"], "idle", "{described}");

        create("offered-here").await;
        let described = case.send(case.look(&token)).await.json();
        assert_eq!(described["mode"], "open", "{described}");
        assert_eq!(described["libraries"][0]["name"], "offered-here");
        assert_eq!(described.get("join"), None, "{described}");
    });
}

// LA-50: a Library directory whose settings cannot be read is a Library on this
// device: it is offered for opening no more than before, and none is joined
// beside it.
#[test]
fn a_library_that_cannot_be_read_is_still_one() {
    let joining = Joining::new("unread");
    let case = &joining.case;
    let token = case.token(DoorMode::Open);
    case.run(async {
        let here = create("unread-here").await;
        let settings = coffret_device::LibraryDir::on_this_device().unwrap()[0].settings_file();
        std::fs::write(settings, "not settings").unwrap();
        assert!(here.path.is_dir());

        let described = case.send(case.look(&token)).await.json();
        assert_eq!(described["mode"], "open", "{described}");
        assert_eq!(described["libraries"], json!([]));
        let answered = joining.submit(&token, joining.typed()).await;
        assert_refused(&answered, StatusCode::UNPROCESSABLE_ENTITY, "join_refused");
    });
}

// LA-50: a window loaded afresh while the join goes on is told where it stands,
// rather than shown the form.
#[test]
fn a_window_loaded_afresh_takes_up_the_join_under_way() {
    let joining = Joining::new("reloaded");
    let case = &joining.case;
    let first = case.token(DoorMode::Open);
    let second = case.token(DoorMode::Open);
    case.run(async {
        joining.begin(&first).await;
        let described = case.send(case.look(&second)).await.json();
        assert_eq!(described["join"]["stage"], "waiting", "{described}");
        joining.call("/join/cancel", &second).await;
        joining.until(&first, "refused").await;
    });
}
