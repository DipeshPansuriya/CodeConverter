//! The running app, live: the old app in the locked box, the converted one in
//! front of it in the same box.

#![cfg(target_os = "macos")]

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use conv_runner::boxed::Consent;
use conv_runner::compare::{Route, front};

/// `CONV_FRONT_SOURCE`: the old app's folder. `CONV_FRONT_PROGRAM`: the
/// converted app, built with the switch of its front on. `CONV_FRONT_OUT`: the
/// converted project, compared. It runs the old app: only in the locked box.
#[test]
#[ignore = "runs an old app in the locked box: set CONV_FRONT_SOURCE, _PROGRAM and _OUT"]
fn every_address_answers_through_the_front_as_the_old_app_does() {
    let of = |name: &str| PathBuf::from(std::env::var_os(name).expect(name));
    let out = of("CONV_FRONT_OUT");
    let report = out.join(".converter/report.json");
    let text = std::fs::read_to_string(&report).expect("the report");
    let read: serde_json::Value = serde_json::from_str(&text).expect("json");
    let routes: Vec<Route> = read["front"]["addresses"]
        .as_array()
        .expect("addresses")
        .iter()
        .map(|a| Route {
            method: a["verb"].as_str().unwrap_or_default().into(),
            path: a["path"].as_str().unwrap_or_default().into(),
            guarded: false,
        })
        .collect();
    let cancel = AtomicBool::new(false);
    let shown = front::show(
        Consent::from_option(true).expect("consent"),
        &of("CONV_FRONT_SOURCE"),
        None,
        &front::New {
            routes: &routes,
            program: &of("CONV_FRONT_PROGRAM"),
            out: &out,
        },
        &cancel,
        &mut |line| println!("{line}"),
    )
    .expect("shown");
    for line in shown.words() {
        println!("{line}");
    }
    assert!(
        shown
            .lines
            .iter()
            .all(|l| l.differences.is_empty() && l.side != "?")
    );
}
