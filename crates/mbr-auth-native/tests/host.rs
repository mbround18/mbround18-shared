#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Against a real `mbr-auth-server` (SC-001 to SC-005).

mod common;

use std::sync::Arc;

use common::*;
use mbr_auth_native::{NativeAuth, NativeAuthError};
use mbr_auth_server::Decision;
use mbr_testkit::SystemClock;
use secrecy::ExposeSecret as _;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;

// ---- signing in ----

#[tokio::test]
async fn a_token_works_for_the_requested_resource_only() {
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    let program = host.program(folder.path());
    assert!(matches!(
        program.token().await,
        Err(NativeAuthError::NeverSignedIn)
    ));

    host.sign_in(&program).await;
    let token = program.token().await.unwrap();
    assert_eq!(host.call("/api", &token).await, 200);
    assert_eq!(host.call("/other", &token).await, 401);

    let grants = host.authz.grants_for(PERSON).await.unwrap();
    assert_eq!(grants.len(), 1);
    assert_eq!(grants[0].client_name, "Test program");
    assert_eq!(grants[0].scopes.to_string(), "things:read things:write");
}

#[tokio::test]
async fn a_refreshed_token_is_for_the_same_resource() {
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    let program = host.program(folder.path());
    host.sign_in(&program).await;
    let first = program.token().await.unwrap();
    host.an_hour_later();
    let second = program.token().await.unwrap();
    assert_ne!(first.expose_secret(), second.expose_secret());
    assert_eq!(host.call("/api", &second).await, 200);
    assert_eq!(host.call("/other", &second).await, 401);
}

#[tokio::test]
async fn each_resource_has_a_sign_in_of_its_own() {
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    let (api, other) = (
        host.program(folder.path()),
        host.program_for("/other", folder.path()),
    );
    host.sign_in(&api).await;
    assert!(matches!(
        other.token().await,
        Err(NativeAuthError::NeverSignedIn)
    ));
    host.sign_in(&other).await;
    assert_eq!(host.call("/api", &api.token().await.unwrap()).await, 200);
    assert_eq!(
        host.call("/other", &other.token().await.unwrap()).await,
        200
    );
    assert_eq!(token_files(folder.path()).len(), 2);
}

#[tokio::test]
async fn an_answer_with_another_state_is_ignored() {
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    let program = host.program(folder.path());
    let sign_in = program.sign_in().await.unwrap();
    let back = host.decide(&sign_in, Decision::approve(PERSON)).await;
    let visits = async {
        let mut elsewhere = back.clone();
        elsewhere.set_path("/favicon.ico");
        for ignored in [
            with_query(&back, "state", Some("guessed")),
            with_query(&back, "state", None),
            with_query(
                &with_query(&back, "state", Some("guessed")),
                "error",
                Some("access_denied"),
            ),
            elsewhere,
        ] {
            assert_eq!(host.visit(ignored).await.0, 404);
        }
        assert_eq!(host.visit(back.clone()).await.0, 200);
    };
    let (done, ()) = tokio::join!(sign_in.finish(), visits);
    done.unwrap();
    assert_eq!(
        host.call("/api", &program.token().await.unwrap()).await,
        200
    );
}

#[tokio::test]
async fn connections_that_say_nothing_do_not_hold_up_the_answer() {
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    let sign_in = host.program(folder.path()).sign_in().await.unwrap();
    let back = host.decide(&sign_in, Decision::approve(PERSON)).await;
    // Browsers open spare connections like these.
    let address = format!("127.0.0.1:{}", back.port().unwrap());
    let mut quiet = Vec::new();
    for _ in 0..3 {
        quiet.push(TcpStream::connect(&address).await.unwrap());
    }
    let mut nonsense = TcpStream::connect(&address).await.unwrap();
    nonsense
        .write_all(b"\x16\x03\x01 not http\r\n\r\n")
        .await
        .unwrap();
    let (done, page) = tokio::join!(sign_in.finish(), host.visit(back));
    done.unwrap();
    assert_eq!(page.0, 200);
    drop(quiet);
}

#[tokio::test]
async fn an_answer_from_another_issuer_fails_the_sign_in() {
    for issuer in [Some("https://elsewhere.test/"), None] {
        let host = Host::start().await;
        let folder = tempfile::tempdir().unwrap();
        let program = host.program(folder.path());
        let sign_in = program.sign_in().await.unwrap();
        let back = host.decide(&sign_in, Decision::approve(PERSON)).await;
        let (done, _) = tokio::join!(
            sign_in.finish(),
            host.visit(with_query(&back, "iss", issuer))
        );
        assert!(matches!(done, Err(NativeAuthError::WrongIssuer)));
        assert!(matches!(
            program.token().await,
            Err(NativeAuthError::NeverSignedIn)
        ));
    }
}

#[tokio::test]
async fn declining_is_its_own_outcome() {
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    let sign_in = host.program(folder.path()).sign_in().await.unwrap();
    let back = host.decide(&sign_in, Decision::Deny).await;
    let (done, _) = tokio::join!(sign_in.finish(), host.visit(back));
    assert!(matches!(done, Err(NativeAuthError::Declined)));
}

#[tokio::test]
async fn the_wait_ends_after_ten_minutes() {
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    let sign_in = host.program(folder.path()).sign_in().await.unwrap();
    // Paused time jumps to the next timer when nothing else happens.
    tokio::time::pause();
    let began = tokio::time::Instant::now();
    assert!(matches!(
        sign_in.finish().await,
        Err(NativeAuthError::TimedOut)
    ));
    assert_eq!(began.elapsed().as_secs(), 600);
}

#[tokio::test]
async fn signing_in_again_replaces_the_tokens() {
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    let program = host.program(folder.path());
    host.sign_in(&program).await;
    host.revoke_all().await;
    host.an_hour_later();
    assert!(matches!(
        program.token().await,
        Err(NativeAuthError::NoLongerSignedIn)
    ));
    host.sign_in(&program).await;
    assert_eq!(
        host.call("/api", &program.token().await.unwrap()).await,
        200
    );
}

// ---- sharing ----

const PROGRAMS: u32 = 8;

#[tokio::test]
async fn clients_that_find_an_expired_token_together_refresh_once() {
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    host.sign_in(&host.program(folder.path())).await;

    for round in 1..=3 {
        host.an_hour_later();
        host.hold();
        let looked = Arc::new(Semaphore::new(0));
        let programs: Vec<_> = (0..PROGRAMS)
            .map(|_| {
                let looked = looked.clone();
                let clock = Watched::new(host.clock.clone(), move || looked.add_permits(1));
                let program = host.program_with("/api", folder.path(), clock);
                tokio::spawn(async move { program.token().await })
            })
            .collect();
        // The refresh is held until every client has seen that the token has run out.
        drop(looked.acquire_many(PROGRAMS).await.unwrap());
        host.let_go();
        let mut tokens = Vec::new();
        for program in programs {
            tokens.push(program.await.unwrap().unwrap());
        }
        assert_eq!(host.refreshes(), round);
        for token in &tokens {
            assert_eq!(token.expose_secret(), tokens[0].expose_secret());
            assert_eq!(host.call("/api", token).await, 200);
        }
    }
}

/// Not a test of its own: one of the processes of the test below.
#[tokio::test]
#[ignore = "started by separate_processes_refresh_once"]
async fn one_process() {
    let var = |name| std::env::var(name).unwrap();
    let origin: url::Url = var("NATIVE_ORIGIN").parse().unwrap();
    let mut parent = std::net::TcpStream::connect(var("NATIVE_PARENT")).unwrap();
    let mut looked = parent.try_clone().unwrap();
    let program = NativeAuth::new(
        &origin,
        origin.join("/api").unwrap(),
        ["things:read", "things:write"],
        "Test program",
        var("NATIVE_FOLDER"),
    )
    .unwrap()
    .with_clock(Watched::new(SystemClock, move || {
        std::io::Write::write_all(&mut looked, b"!").unwrap();
    }));
    let token = program.token().await.unwrap();
    std::io::Write::write_all(&mut parent, token.expose_secret().as_bytes()).unwrap();
}

#[tokio::test]
async fn separate_processes_refresh_once() {
    const PROCESSES: usize = 4;
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    // Signed in on the host's clock, which is years behind the processes' own.
    host.sign_in(&host.program(folder.path())).await;
    host.hold();

    let parent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut processes = Vec::new();
    for _ in 0..PROCESSES {
        let process = tokio::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "one_process", "--ignored"])
            .env("NATIVE_ORIGIN", host.origin.as_str())
            .env("NATIVE_PARENT", parent.local_addr().unwrap().to_string())
            .env("NATIVE_FOLDER", folder.path())
            .stdout(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        processes.push(process);
    }
    let mut connections = Vec::new();
    for _ in 0..PROCESSES {
        let (mut connection, _) = parent.accept().await.unwrap();
        assert_eq!(connection.read_u8().await.unwrap(), b'!');
        connections.push(connection);
    }
    host.let_go();
    let mut tokens = Vec::new();
    for mut connection in connections {
        let mut token = String::new();
        connection.read_to_string(&mut token).await.unwrap();
        tokens.push(token);
    }
    for mut process in processes {
        assert!(process.wait().await.unwrap().success());
    }
    assert_eq!(host.refreshes(), 1);
    assert!(tokens.iter().all(|t| *t == tokens[0]));
    assert_eq!(host.call("/api", &tokens[0].clone().into()).await, 200);
}

#[tokio::test]
async fn a_refresh_goes_on_when_its_caller_gives_up() {
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    let program = host.program(folder.path());
    host.sign_in(&program).await;
    host.an_hour_later();
    host.hold();
    let caller = tokio::spawn({
        let program = program.clone();
        async move { program.token().await }
    });
    host.a_refresh_arrives().await;
    caller.abort();
    assert!(caller.await.unwrap_err().is_cancelled());
    host.let_go();
    // Using the old refresh token again would have ended the grant.
    let token = program.token().await.unwrap();
    assert_eq!(host.refreshes(), 1);
    assert_eq!(host.call("/api", &token).await, 200);
}

#[tokio::test]
async fn a_token_is_replaced_shortly_before_it_ends() {
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    let program = host.program(folder.path());
    host.sign_in(&program).await;
    host.clock
        .advance(std::time::Duration::from_secs(3600 - 61));
    program.token().await.unwrap();
    assert_eq!(host.refreshes(), 0);
    host.clock.advance(std::time::Duration::from_secs(2));
    program.token().await.unwrap();
    assert_eq!(host.refreshes(), 1);
}

// ---- endings ----

#[tokio::test]
async fn a_revoked_grant_is_no_longer_signed_in() {
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    let program = host.program(folder.path());
    host.sign_in(&program).await;
    host.revoke_all().await;
    host.an_hour_later();
    for _ in 0..2 {
        assert!(matches!(
            program.token().await,
            Err(NativeAuthError::NoLongerSignedIn)
        ));
    }
    assert_eq!(host.refreshes(), 1, "the ending is remembered");
}

#[tokio::test]
async fn a_refused_token_shows_a_revoked_grant_at_once() {
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    let program = host.program(folder.path());
    host.sign_in(&program).await;
    let token = program.token().await.unwrap();
    host.revoke_all().await;
    assert_eq!(host.call("/api", &token).await, 401);
    let next = program.token_after_refusal(&token).await;
    assert!(matches!(next, Err(NativeAuthError::NoLongerSignedIn)));
}

#[tokio::test]
async fn a_refused_token_is_refreshed_once_for_everyone() {
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    let (a, b) = (host.program(folder.path()), host.program(folder.path()));
    host.sign_in(&a).await;
    let refused = a.token().await.unwrap();
    let first = a.token_after_refusal(&refused).await.unwrap();
    let second = b.token_after_refusal(&refused).await.unwrap();
    assert_eq!(first.expose_secret(), second.expose_secret());
    assert_eq!(host.refreshes(), 1);
}

#[tokio::test]
async fn a_host_in_trouble_does_not_end_the_sign_in() {
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    let program = host.program(folder.path());
    host.sign_in(&program).await;
    host.an_hour_later();
    for status in [429, 500, 503] {
        host.answer_refreshes_with(status);
        assert!(matches!(
            program.token().await,
            Err(NativeAuthError::Unreachable(_))
        ));
    }
    // A plain refusal, without the OAuth reason, isn't the end of the grant either.
    host.answer_refreshes_with(403);
    assert!(matches!(
        program.token().await,
        Err(NativeAuthError::Refused(_))
    ));
    host.answer_refreshes_with(0);
    assert_eq!(
        host.call("/api", &program.token().await.unwrap()).await,
        200
    );
}

#[tokio::test]
async fn an_unreadable_file_asks_for_a_new_sign_in() {
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    let program = host.program(folder.path());
    host.sign_in(&program).await;
    std::fs::write(&token_files(folder.path())[0], "{").unwrap();
    assert!(matches!(
        program.token().await,
        Err(NativeAuthError::NoLongerSignedIn)
    ));
    host.sign_in(&program).await;
    program.token().await.unwrap();
}

// ---- files ----

#[cfg(unix)]
#[tokio::test]
async fn the_token_file_is_private() {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let host = Host::start().await;
    let outer = tempfile::tempdir().unwrap();
    let folder = outer.path().join("programs/tokens");
    let program = host.program(&folder);
    host.sign_in(&program).await;
    assert_eq!(mode(&folder), 0o700);
    assert_eq!(mode(&token_files(&folder)[0]), 0o600);
    host.an_hour_later();
    program.token().await.unwrap();
    for file in std::fs::read_dir(&folder).unwrap() {
        assert_eq!(mode(&file.unwrap().path()), 0o600);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_folder_that_cannot_be_written_to_does_not_cost_the_sign_in() {
    use std::os::unix::fs::PermissionsExt as _;
    let host = Host::start().await;
    let folder = tempfile::tempdir().unwrap();
    let program = host.program(folder.path());
    host.sign_in(&program).await;
    host.an_hour_later();
    let set = |mode| {
        std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(mode)).unwrap();
    };
    set(0o500);
    if tempfile::NamedTempFile::new_in(folder.path()).is_ok() {
        return; // root can write anywhere
    }
    assert!(matches!(program.token().await, Err(NativeAuthError::Io(_))));
    assert_eq!(host.refreshes(), 0);
    set(0o700);
    program.token().await.unwrap();
}
