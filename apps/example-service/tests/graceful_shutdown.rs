//! SIGTERM mid-request: the in-flight response completes, the process exits 0 within 5 s.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::{Duration, Instant};

use common::{Service, read_reply};

#[test]
fn in_flight_request_completes_and_exit_is_zero() {
    let service = Service::start(&[]);
    assert_eq!(service.get("/api/hello").0, 200);
    // Hold a slow request open, then signal while it is in flight.
    let slow = service.open_get("/api/slow");
    std::thread::sleep(Duration::from_millis(100));
    let started = Instant::now();
    service.sigterm();
    let (status, body) = read_reply(slow);
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("slow"), "{body}");
    let (code, stderr) = service.wait(Duration::from_secs(5));
    assert_eq!(code, Some(0), "{stderr}");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(stderr.contains("draining"), "{stderr}");
    assert!(stderr.contains("stopped"), "{stderr}");
}

#[test]
fn readiness_is_up_while_serving() {
    let service = Service::start(&[]);
    let (status, body) = service.get("/readyz");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("\"serving\""), "{body}");
    assert_eq!(service.get("/healthz").0, 200);
    service.sigterm();
    assert_eq!(service.wait(Duration::from_secs(5)).0, Some(0));
}
