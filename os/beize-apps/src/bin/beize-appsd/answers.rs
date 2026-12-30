//! Keeps what a person answered when an app asked (`beize_app_client`).

use std::fs::{self, File, Permissions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use beize_app_client::{self as answers, Answer, Right};
use beize_apps::recipe::Recipe;
use beize_apps::{Refused, error};
use beize_systemd::login::desktop_session;

use crate::store::{Store, failed, gone, replace};

/// One answer at a time. Not the lock of changes: that one may be held while
/// an app is fetched, and an answer does not wait for it.
const LOCK: &str = "/run/beize-apps/answers.lock";

/// `uid`, who must be at the desktop, answered for themself. Once is for the
/// `start` of the app that asked, which may be over by now.
pub fn keep(
    app: &Recipe,
    uid: u32,
    right: &str,
    answer: Answer,
    start: &str,
) -> Result<(), Refused> {
    let asked = Right::named(right).filter(|right| match right {
        Right::Microphone => app.rights.microphone.is_some(),
        Right::Camera => app.rights.camera.is_some(),
    });
    let Some(right) = asked else {
        return Err(Refused::failed(format!(
            "{} does not ask for {right:?}",
            app.name
        )));
    };
    if desktop_session(uid).is_none() {
        return Err(Refused(
            error::NOT_ALLOWED,
            "answers are given on the desktop".into(),
        ));
    }
    if answer == Answer::Once && answers::invocation(uid, &app.id).as_deref() != Some(start) {
        return Err(Refused::failed(format!("{} ended since", app.name)));
    }
    let _lock = lock()?;
    // After the lock: it may just have been removed, and its answers with it.
    if Store::of(app).current().is_none() {
        return Err(Refused(
            error::NO_APP,
            format!("{} is not installed", app.name),
        ));
    }
    let file = answers::file(uid, &app.id);
    let dir = file.parent().unwrap_or(Path::new(answers::DIR));
    match fs::create_dir(dir) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(failed(dir, &e)),
        _ => {}
    }
    let before = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        Err(e) => return Err(failed(&file, &e)),
    };
    replace(&file, |new| {
        let mut to = File::create_new(new)?;
        to.set_permissions(Permissions::from_mode(0o644))?;
        to.write_all(answers::with(&before, right, answer, start).as_bytes())?;
        to.sync_all()
    })?;
    // Its name, too: a "no" is not to be the "yes" before it after a power cut.
    File::open(dir)
        .and_then(|dir| dir.sync_all())
        .map_err(|e| failed(dir, &e))?;
    eprintln!("{}: {} {} for {uid}", app.id, right.name(), answer.name());
    Ok(())
}

/// Nobody's answer outlives the app: installed again, it asks again.
pub fn forget(app: &Recipe) -> Result<(), Refused> {
    let _lock = lock()?;
    for person in fs::read_dir(answers::DIR).into_iter().flatten().flatten() {
        gone(&person.path().join(&app.id))?;
    }
    Ok(())
}

fn lock() -> Result<File, Refused> {
    let path = Path::new(LOCK);
    let file = File::create(path).map_err(|e| failed(path, &e))?;
    file.lock().map_err(|e| failed(path, &e))?;
    Ok(file)
}
