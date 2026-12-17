//! `taji::fake` as a dependent's tests reach it: the `test-support` feature,
//! compiled here outside this crate's `cfg(test)`.

use taji::fake;

#[test]
fn a_rig_keeps_its_desks_under_the_root_a_dependent_names() {
    let (desks, _) = fake::stack_with_pane("equity:AAPL");
    let id = desks.active_id().expect("a Desk");
    let mut rig = fake::app(desks);
    assert_eq!(rig.desk_dir(id), None, "no Desks root as built");

    let root = tempfile::tempdir().expect("a temp desks dir");
    rig.keep_at(root.path());
    let dir = rig.desk_dir(id).expect("the Desk's directory");
    assert!(dir.starts_with(root.path()) && dir.is_dir(), "{dir:?}");

    rig.remove_desk_dir(id);
    assert!(!dir.exists(), "the directory went");
}

#[test]
fn a_rigs_door_is_rebuilt_over_the_desks_root_a_dependent_names() {
    let (desks, _) = fake::stack_with_pane("equity:AAPL");
    let mut rig = fake::app(desks);
    assert_eq!(rig.native().desks(), None);

    let root = tempfile::tempdir().expect("a temp desks dir");
    rig.door_at(root.path());
    assert_eq!(rig.native().desks().as_deref(), Some(root.path()));
}

#[test]
fn a_dependents_trading_rig_reboots() {
    let _bound = fake::bound_guard();
    let (dir, fresh) = (
        tempfile::tempdir().expect("a temp state dir"),
        tempfile::tempdir().expect("a second temp state dir"),
    );
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("a tokio runtime");
    let mut app = fake::Trading::under(rt.handle());
    app.boot(
        dir.path(),
        taji_trading::hub::Hub::quiet(rt.handle().clone()),
    );
    let booted = app.root();
    assert!(booted.upgrade().is_some(), "the boot seated a root");
    app.flown.lock().unwrap().clear();

    app.reseat();
    app.wake(std::time::Duration::ZERO);
    app.land();
    assert_eq!(
        *app.flown.lock().unwrap(),
        ["quiesced", "rendered", "released", "booting"]
    );
    assert!(booted.upgrade().is_none(), "the reseat let the old root go");

    let reseated = app.root();
    app.unlock(fresh.path());
    app.land();
    assert!(app.bridge.is_some(), "the unlock's reboot landed");
    assert!(
        reseated.upgrade().is_none(),
        "the unlock let the old root go"
    );
}

/// A verb answered off the turn settles on the user lane, which the loop
/// serves on every pass: `desks/new`'s recipe check rides it.
#[test]
fn serve_through_serves_the_user_lane_an_asked_marks() {
    let (desks, _) = fake::stack_with_pane("equity:AAPL");
    let mut rig = fake::app(desks);
    let reply = rig.answer(&fake::ask(
        "POST",
        "/verb/desks/new",
        &serde_json::json!({ "name": "Second" }),
    ));
    assert!(reply.pending.is_some(), "desks/new answers off the turn");
    let (settled, answered) = std::sync::mpsc::channel();
    std::thread::spawn(move || settled.send(reply.settled()));

    fake::serve_through(&mut rig, "Asked");
    let reply = answered
        .recv_timeout(taji_types::testing::HANG)
        .expect("desks/new settled once its recipe check was served");
    assert_eq!(
        reply.status,
        200,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
}
