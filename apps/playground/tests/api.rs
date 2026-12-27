//! The whole API with a scripted language model and sample pictures and clips.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use mbr_svggen::author::ModelFuture;
use mbr_svggen::{CancellationToken, LanguageModel, Message, SvgError};
use playground::engines::Engines;
use playground::routes;
use playground::runs::Runs;
use serde_json::{Value, json};
use tower::ServiceExt;

const PLAN: &str = r#"```json
{"look": "ink", "shots": [{"picture": "a door", "motion": "it opens"}]}
```"#;

/// Repeats the prompt back, plans one shot when asked for a storyboard; "wait" never answers and "down" is unreachable.
struct Parrot;

impl LanguageModel for Parrot {
    fn complete(
        &self,
        messages: Vec<Message>,
        _cancel: CancellationToken,
    ) -> ModelFuture<'_, mbr_svggen::Result<String>> {
        Box::pin(async move {
            let prompt = messages.last().map_or_else(String::new, Message::text);
            match prompt.as_str() {
                "wait" => std::future::pending().await,
                "down" => Err(SvgError::Unreachable),
                _ if prompt.starts_with("Plan exactly") => Ok(PLAN.into()),
                _ => Ok(format!(" {prompt}! ")),
            }
        })
    }

    fn label(&self) -> String {
        "parrot".into()
    }
}

async fn app(dir: &Path) -> Router {
    let engines = Engines::sample(Arc::new(Parrot));
    routes::router(Runs::open(dir.to_owned(), engines).await.unwrap())
}

async fn send(app: &Router, method: &str, uri: &str, body: Value) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

async fn settled(app: &Router, id: &str) -> Value {
    for _ in 0..1200 {
        let (_, run) = send(app, "GET", &format!("/api/runs/{id}"), json!({})).await;
        if !["waiting", "running"].contains(&run["state"].as_str().unwrap()) {
            return run;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the run never finished");
}

async fn run(app: &Router, body: Value) -> Value {
    let (status, run) = send(app, "POST", "/api/runs", body).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{run}");
    settled(app, run["id"].as_str().unwrap()).await
}

fn every_kind() -> Value {
    json!([
        { "id": "idea", "kind": "text", "prompt": "a sleepy owlbear" },
        { "id": "art", "kind": "image", "prompt": "{{idea}}", "width": 512, "height": 512, "seed": 7 },
        { "id": "sticker", "kind": "svg", "route": "trace", "from": "art", "palette": 6 },
        { "id": "clip", "kind": "video", "prompt": "{{idea}}", "from": "art", "seconds": 1, "looping": false, "tier": "draft" },
        { "id": "card", "kind": "card", "title": "Owlbear", "body": "{{idea}}", "from": "sticker" },
    ])
}

#[tokio::test]
async fn a_pipeline_of_every_kind_runs_and_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let app1 = app(dir.path()).await;
    let run = run(&app1, json!({ "steps": every_kind() })).await;
    assert_eq!(run["state"], "done", "{run:#}");
    assert_eq!(run["steps"][0]["text"], "a sleepy owlbear!");
    assert_eq!(run["steps"][1]["seed_used"], 7);

    let id = run["id"].as_str().unwrap();
    for (name, content_type) in [
        ("idea.txt", "text/plain; charset=utf-8"),
        ("art.png", "image/png"),
        ("sticker.svg", "image/svg+xml"),
        ("clip.mp4", "video/mp4"),
        ("card.pdf", "application/pdf"),
        ("card.png", "image/png"),
    ] {
        let uri = format!("/api/runs/{id}/files/{name}");
        let request = Request::get(uri).body(Body::empty()).unwrap();
        let response = app1.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{name}");
        assert_eq!(response.headers()[header::CONTENT_TYPE], content_type);
        if content_type == "image/svg+xml" {
            assert_eq!(
                response.headers()[header::CONTENT_SECURITY_POLICY],
                "sandbox"
            );
        }
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        assert!(!bytes.is_empty(), "{name}");
    }
    // Only listed files are served, not whatever else is in the folder.
    for name in ["run.json", "..%2F..%2Fsecret"] {
        let uri = format!("/api/runs/{id}/files/{name}");
        assert_eq!(
            send(&app1, "GET", &uri, json!({})).await.0,
            StatusCode::NOT_FOUND
        );
    }

    let app2 = app(dir.path()).await;
    let (_, runs) = send(&app2, "GET", "/api/runs", json!({})).await;
    assert_eq!(runs, json!([run]));
}

#[tokio::test]
async fn running_from_a_step_keeps_the_results_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path()).await;
    let first = run(&app, json!({ "steps": every_kind() })).await;
    let mut steps = every_kind();
    steps[4]["title"] = json!("Mabel");
    let body = json!({ "steps": steps, "reuse": { "run": first["id"], "step": "card" } });
    let second = run(&app, body).await;
    assert_eq!(second["state"], "done", "{second:#}");
    assert_eq!(second["steps"][1]["reused"], true);
    assert_eq!(second["steps"][1]["ms"], first["steps"][1]["ms"]);
    assert_eq!(second["steps"][4]["reused"], false);

    // Results from a step that didn't exist then can't be reused.
    steps[0]["id"] = json!("other");
    steps[1]["prompt"] = json!("x");
    steps[3]["prompt"] = json!("x");
    steps[4]["body"] = json!("x");
    let body = json!({ "steps": steps, "reuse": { "run": first["id"], "step": "card" } });
    let (status, _) = send(&app, "POST", "/api/runs", body).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn failures_and_cancelling_stop_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path()).await;
    let steps = |first: &str| {
        json!({ "steps": [
            { "id": "a", "kind": "text", "prompt": first },
            { "id": "b", "kind": "text", "prompt": "x" },
        ] })
    };
    let down = run(&app, steps("down")).await;
    assert_eq!(down["state"], "failed");
    let error = down["steps"][0]["error"].as_str().unwrap();
    assert!(error.contains("make playground-text"), "{error}");
    assert_eq!(down["steps"][1]["state"], "waiting");

    let (_, started) = send(&app, "POST", "/api/runs", steps("wait")).await;
    let id = started["id"].as_str().unwrap();
    let cancel = format!("/api/runs/{id}/cancel");
    assert_eq!(
        send(&app, "POST", &cancel, json!({})).await.0,
        StatusCode::ACCEPTED
    );
    assert_eq!(settled(&app, id).await["state"], "cancelled");
}

#[tokio::test]
async fn a_bad_pipeline_is_refused_with_a_reason() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path()).await;
    let body = json!({ "steps": [{ "id": "a", "kind": "text", "prompt": "{{b}}" }] });
    let (status, problem) = send(&app, "POST", "/api/runs", body).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(problem.to_string().contains("no earlier step"), "{problem}");
    let (status, _) = send(&app, "POST", "/api/runs", json!({ "steps": 3 })).await;
    assert!(status.is_client_error());
}

#[tokio::test]
async fn status_says_what_is_real() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path()).await;
    let (_, status) = send(&app, "GET", "/api/status", json!({})).await;
    assert_eq!(status["text"]["model"], "parrot");
    assert_eq!(status["image"]["real"], false);
    assert_eq!(status["music"]["ready"], true);
    assert_eq!(status["voices"], json!(["low", "high"]));
    assert_eq!(
        status["voice_maker"],
        json!({ "model": "mem", "real": false, "ready": true })
    );
}

/// Two shots, the second going on from the first, and the film.
fn storyboard() -> Value {
    json!([
        { "id": "look", "kind": "note", "words": "ink" },
        { "id": "a-picture", "kind": "image", "prompt": "a door\n{{look}}", "width": 768, "height": 512, "seed": 1 },
        { "id": "a-clip", "kind": "video", "prompt": "it opens", "from": "a-picture", "seconds": 1, "looping": false, "tier": "draft", "seed": 1 },
        { "id": "b-clip", "kind": "video", "prompt": "we go in", "from": "a-clip", "seconds": 1, "looping": false, "tier": "draft", "seed": 1 },
        { "id": "film", "kind": "film", "clips": ["a-clip", "b-clip"] },
    ])
}

fn states(run: &Value) -> Vec<(&str, bool)> {
    let steps = run["steps"].as_array().unwrap().iter();
    steps
        .map(|s| {
            (
                s["state"].as_str().unwrap(),
                s["reused"].as_bool().unwrap_or_default(),
            )
        })
        .collect()
}

#[tokio::test]
async fn an_idea_becomes_a_storyboard() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path()).await;
    let steps = json!([{ "id": "plan", "kind": "board", "idea": "a door", "shots": 1 }]);
    let run = run(&app, json!({ "steps": steps })).await;
    assert_eq!(run["state"], "done", "{run:#}");
    let board: Value = serde_json::from_str(run["steps"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(board["scenes"][0]["shots"][0]["motion"], "it opens");
}

#[tokio::test]
async fn one_shot_at_a_time_and_only_what_changed() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path()).await;
    let steps = storyboard();

    // Something it needs is neither made nor asked for.
    let body = json!({ "steps": steps, "only": ["b-clip"] });
    let (status, problem) = send(&app, "POST", "/api/runs", body).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        problem.to_string().contains("hasn't been made"),
        "{problem}"
    );

    let body = json!({ "steps": steps, "only": ["look", "a-picture", "a-clip"] });
    let first = run(&app, body).await;
    assert_eq!(first["state"], "done", "{first:#}");
    let (made, kept, skipped) = (("done", false), ("done", true), ("skipped", false));
    assert_eq!(states(&first), [made, made, made, skipped, skipped]);
    let (_, after_restart) =
        send(&self::app(dir.path()).await, "GET", "/api/runs", json!({})).await;
    assert_eq!(after_restart, json!([first]));

    // The next shot goes on from the last frame of a kept one.
    let body = json!({ "steps": steps, "reuse": { "run": first["id"] }, "only": ["b-clip"] });
    let second = run(&app, body).await;
    assert_eq!(second["state"], "done", "{second:#}");
    assert_eq!(states(&second), [kept, kept, kept, made, skipped]);

    // A changed step takes everything that uses it along.
    let mut steps = steps;
    steps[2]["prompt"] = json!("it creaks open");
    let body = json!({ "steps": steps, "reuse": { "run": second["id"] },
        "only": ["a-clip", "b-clip"] });
    let third = run(&app, body).await;
    assert_eq!(states(&third), [kept, kept, made, made, skipped]);
}

#[tokio::test]
async fn a_run_is_saved_before_it_is_shown_as_done() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path()).await;
    let steps = json!([{ "id": "note", "kind": "note", "words": "ink" }]);
    for _ in 0..50 {
        let (_, run) = send(&app, "POST", "/api/runs", json!({ "steps": steps })).await;
        let id = run["id"].as_str().unwrap();
        let uri = format!("/api/runs/{id}");
        while send(&app, "GET", &uri, json!({})).await.1["state"] != "done" {
            tokio::task::yield_now().await;
        }
        let saved = std::fs::read(dir.path().join(id).join("run.json")).unwrap();
        let saved: Value = serde_json::from_slice(&saved).unwrap();
        assert_eq!(saved["state"], "done");
    }
}

#[tokio::test]
async fn files_can_be_read_in_part() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path()).await;
    let steps = json!([{ "id": "note", "kind": "note", "words": "0123456789" }]);
    let made = run(&app, json!({ "steps": steps })).await;
    let uri = format!("/api/runs/{}/files/note.txt", made["id"].as_str().unwrap());
    let request = Request::get(uri).header(header::RANGE, "bytes=2-4");
    let response = app.oneshot(request.body(Body::empty()).unwrap()).await;
    let response = response.unwrap();
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/plain; charset=utf-8"
    );
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&bytes[..], b"234");
}

#[tokio::test]
async fn shots_are_joined_into_a_film() {
    if no_ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path()).await;
    let run = run(&app, json!({ "steps": storyboard() })).await;
    println!("{run:#}");
    assert_eq!(run["state"], "done");
    assert_eq!(run["steps"][4]["files"], json!(["film.mp4"]));
}

fn no_ffmpeg() -> bool {
    let missing = std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_err();
    if missing {
        eprintln!("skipped: no ffmpeg");
    }
    missing
}

/// The length of a file a run made, by stream: `v` or `a`.
fn seconds(dir: &Path, run: &Value, name: &str, stream: &str) -> f64 {
    let path = dir.join(run["id"].as_str().unwrap()).join(name);
    let probe = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", stream])
        .args(["-show_entries", "stream=duration", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .unwrap();
    let answer = String::from_utf8(probe.stdout).unwrap();
    answer.trim().parse().unwrap_or_default()
}

/// The storyboard with music and a line over its first shot, which lasts one second.
fn with_sound(line: &str) -> Value {
    let mut steps = storyboard();
    let all = steps.as_array_mut().unwrap();
    let mut film = all.pop().unwrap();
    film["music"] = json!("tune");
    film["lines"] = json!([{ "clip": "a-clip", "voice": "a-voice" }]);
    all.extend([
        json!({ "id": "tune", "kind": "music", "prompt": "a slow lute", "seconds": 10 }),
        json!({ "id": "a-voice", "kind": "voice", "line": line }),
        film,
    ]);
    steps
}

#[tokio::test]
async fn a_film_has_sound_and_waits_for_its_lines() {
    if no_ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path()).await;
    // The sample narrator takes a third of a second a word.
    let short = run(&app, json!({ "steps": with_sound("Hm.") })).await;
    assert_eq!(short["state"], "done", "{short:#}");
    assert_eq!(short["steps"][6]["files"], json!(["film.mp4"]));
    let near = |a: f64, b: f64| (a - b).abs() < 0.1;
    // The first shot lasts until its line is over, with a breath on either side.
    let fits = |run: &Value| {
        let length = |name, stream| seconds(dir.path(), run, name, stream);
        let (a, b) = (length("a-clip.mp4", "v"), length("b-clip.mp4", "v"));
        let first = a.max(length("a-voice.wav", "a") + 0.7);
        let (film, sound) = (length("film.mp4", "v"), length("film.mp4", "a"));
        assert!(near(film, first + b), "{film} isn't {first} + {b}");
        assert!(near(film, sound), "{film} of film, {sound} of sound");
        film
    };
    let before = fits(&short);

    // Only the line and the film are made again, and the first shot is held.
    let said = "Six words take two seconds here.";
    let body = json!({ "steps": with_sound(said), "reuse": { "run": short["id"] } });
    let long = run(&app, body).await;
    assert_eq!(long["state"], "done", "{long:#}");
    let (made, kept) = (("done", false), ("done", true));
    assert_eq!(
        states(&long),
        [kept, kept, kept, kept, kept, made, made],
        "{long:#}"
    );
    assert!(fits(&long) > before + 1.0);

    // What the steps were asked for survives a restart.
    let again = self::app(dir.path()).await;
    let (_, runs) = send(&again, "GET", "/api/runs", json!({})).await;
    assert!(runs.as_array().unwrap().contains(&long));
    assert_eq!(long["steps"][5]["line"], said);
}

async fn upload(app: &Router, name: &str, kind: &str, bytes: Vec<u8>) -> (StatusCode, Value) {
    let request = Request::post(format!("/api/sounds?name={name}"))
        .header(header::CONTENT_TYPE, kind)
        .body(Body::from(bytes))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

#[tokio::test]
async fn a_person_can_bring_their_own_music() {
    if no_ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path()).await;
    let tune = json!([{ "id": "tune", "kind": "music", "prompt": "a lute", "seconds": 10 }]);
    let made = run(&app, json!({ "steps": tune })).await;
    let made = dir.path().join(made["id"].as_str().unwrap());
    let wav = std::fs::read(made.join("tune.wav")).unwrap();

    let binary = "application/octet-stream";
    let (status, kept) = upload(&app, "..%2Fmine.WAV", binary, wav.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{kept}");
    let length = kept["ms"].as_u64().unwrap();
    assert!((9_900..=10_100).contains(&length), "{length}");
    let file = kept["file"].as_str().unwrap();
    let request = Request::get(format!("/api/sounds/{file}"));
    let heard = app.clone().oneshot(request.body(Body::empty()).unwrap());
    let heard = heard.await.unwrap();
    assert_eq!(heard.headers()[header::CONTENT_TYPE], "audio/wav");

    let mut steps = storyboard();
    let own = json!({ "id": "own", "kind": "sound", "file": file, "name": "mine.WAV" });
    steps[4]["music"] = json!("own");
    steps.as_array_mut().unwrap().insert(4, own);
    let made = run(&app, json!({ "steps": steps })).await;
    assert_eq!(made["state"], "done", "{made:#}");
    let length = |stream| seconds(dir.path(), &made, "film.mp4", stream);
    let (picture, sound) = (length("v"), length("a"));
    assert!((picture - sound).abs() < 0.1, "{picture} {sound}");

    // Nothing is kept of a file that isn't sound, or isn't sent the way the page does.
    for (name, kind, bytes) in [
        ("a.mp3", binary, b"#EXTM3U\n/etc/passwd\n".to_vec()),
        ("a.txt", binary, wav.clone()),
        ("a.wav", "text/plain", wav),
    ] {
        let (status, problem) = upload(&app, name, kind, bytes).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{problem}");
    }
    let uploads = std::fs::read_dir(dir.path().join("uploads")).unwrap();
    assert_eq!(uploads.count(), 1);
}

#[tokio::test]
async fn a_film_made_before_there_was_sound_still_opens() {
    let dir = tempfile::tempdir().unwrap();
    let app1 = app(dir.path()).await;
    let steps = json!({ "steps": storyboard(), "only": ["look"] });
    let made = run(&app1, steps).await;
    let id = made["id"].as_str().unwrap();
    let path = dir.path().join(id).join("run.json");
    let mut saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let film = saved["steps"][4].as_object_mut().unwrap();
    assert!(film.remove("music").is_some() && film.remove("lines").is_some());
    std::fs::write(&path, saved.to_string()).unwrap();
    let app2 = app(dir.path()).await;
    let (_, runs) = send(&app2, "GET", "/api/runs", json!({})).await;
    assert_eq!(runs, json!([made]));
}

async fn upload_picture(app: &Router) -> String {
    let mut png = std::io::Cursor::new(Vec::new());
    let picture = image::RgbImage::from_pixel(64, 64, image::Rgb([200, 90, 20]));
    picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let request = Request::post("/api/pictures")
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Body::from(png.into_inner()))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let answer: Value = serde_json::from_slice(&bytes).unwrap();
    answer["file"].as_str().unwrap().to_owned()
}

fn ember(sheet: &str) -> Value {
    json!({ "name": "Ember", "kind": "kobold", "looks": "orange, blue scarf", "moves": "hops",
        "voice": "high", "sheet": sheet })
}

#[tokio::test]
async fn characters_and_places_are_kept_and_changed() {
    let dir = tempfile::tempdir().unwrap();
    let app1 = app(dir.path()).await;
    let sheet = upload_picture(&app1).await;
    let served = format!("/api/pictures/{sheet}");
    assert_eq!(
        send(&app1, "GET", &served, json!({})).await.0,
        StatusCode::OK
    );
    let (status, _) = send(&app1, "GET", "/api/pictures/..%2Frun.json", json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A form can't send one from another site.
    let (status, _) = send(&app1, "POST", "/api/pictures", json!({})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, kept) = send(&app1, "POST", "/api/library/characters", ember(&sheet)).await;
    assert_eq!(status, StatusCode::OK, "{kept}");
    let place = json!({ "name": "Burrow", "looks": "round and warm", "views": [{ "key": "hearth", "name": "Hearth", "words": "a fire" }] });
    let (status, burrow) = send(&app1, "POST", "/api/library/places", place).await;
    assert_eq!(status, StatusCode::OK, "{burrow}");
    let missing = ember("00000000-0000-4000-8000-000000000000.png");
    let (status, _) = send(&app1, "POST", "/api/library/characters", missing).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let uri = format!("/api/library/characters/{}", kept["key"].as_str().unwrap());
    let mut louder = ember(&sheet);
    louder["voice"] = json!("low");
    let (_, changed) = send(&app1, "PUT", &uri, louder).await;
    // Only what uses the voice has to be made again.
    assert_eq!(changed["since"]["look"], kept["since"]["look"]);
    assert_ne!(changed["since"]["voice"], kept["since"]["voice"]);

    let app2 = app(dir.path()).await;
    let (_, library) = send(&app2, "GET", "/api/library", json!({})).await;
    assert_eq!(
        library,
        json!({ "characters": [changed], "places": [burrow] })
    );
    let intro = format!(
        "{uri}/intro?place={}&look=ink",
        burrow["key"].as_str().unwrap()
    );
    let (_, board) = send(&app2, "GET", &intro, json!({})).await;
    assert_eq!(board["scenes"][0]["place"], burrow["key"]);
    assert_eq!(board["scenes"][0]["shots"][0]["cast"], json!([kept["key"]]));

    // Their face is drawn from their sheet.
    let draw = json!({ "look": "ink", "face": true });
    let (status, face) = send(&app2, "POST", &format!("{uri}/draw"), draw).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{face}");
    assert_eq!(face["steps"][0]["like"], json!(sheet));
    let prompt = face["steps"][0]["prompt"].as_str().unwrap();
    assert!(prompt.starts_with("Portrait"), "{prompt}");

    let gone = send(&app2, "DELETE", &uri, json!({})).await.0;
    assert_eq!(gone, StatusCode::NO_CONTENT);
    let (_, library) = send(&app2, "GET", "/api/library", json!({})).await;
    assert_eq!(library["characters"], json!([]));
    assert_eq!(
        send(&app2, "DELETE", &uri, json!({})).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_drawing_for_the_library_isnt_a_film() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path()).await;
    let sheet = upload_picture(&app).await;
    let (_, kept) = send(&app, "POST", "/api/library/characters", ember(&sheet)).await;
    let uri = format!(
        "/api/library/characters/{}/draw",
        kept["key"].as_str().unwrap()
    );
    let (status, run) = send(&app, "POST", &uri, json!({ "look": "ink", "like": sheet })).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{run}");
    let run = settled(&app, run["id"].as_str().unwrap()).await;
    assert_eq!(run["state"], "done", "{run:#}");
    let (_, runs) = send(&app, "GET", "/api/runs", json!({})).await;
    assert_eq!(runs, json!([]));
}

#[tokio::test]
async fn a_film_with_a_cast_a_hit_and_a_title() {
    if no_ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path()).await;
    let sheet = upload_picture(&app).await;
    let (_, kept) = send(&app, "POST", "/api/library/characters", ember(&sheet)).await;
    let who = |part: &str| json!({ "id": kept["key"], "revision": kept["since"][part] });
    let mut steps = storyboard();
    steps[1]["cast"] = json!([who("look")]);
    steps[2]["cast"] = json!([who("move")]);
    let all = steps.as_array_mut().unwrap();
    let line = json!({ "id": "line", "kind": "voice", "line": "Hello.", "speaker": who("voice") });
    all.insert(4, line);
    all[5]["lines"] = json!([{ "clip": "a-clip", "voice": "line" }]);
    all[5]["cuts"] = json!([
        { "clip": "a-clip", "entry": "black", "title": "EMBER" },
        { "clip": "b-clip", "moment": "slow", "entry": "whip", "camera": "push-in", "effect": "click", "ambience": "rain" },
    ]);
    let made = run(&app, json!({ "steps": steps })).await;
    assert_eq!(made["state"], "done", "{made:#}");

    // Someone who was never kept is refused before anything is made.
    steps[1]["cast"][0]["id"] = json!("00000000-0000-4000-8000-000000000000");
    let (status, _) = send(&app, "POST", "/api/runs", json!({ "steps": steps })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

async fn bytes(app: &Router, uri: &str) -> Vec<u8> {
    let request = Request::get(uri).body(Body::empty()).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{uri}");
    let body = response.into_body().collect().await.unwrap();
    body.to_bytes().to_vec()
}

#[tokio::test]
async fn a_voice_is_made_from_words_chosen_and_used() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(dir.path()).await;
    let sheet = upload_picture(&app).await;
    let mut ember = ember(&sheet);
    ember["sounds"] = json!("low and gravelly");
    let (_, kept) = send(&app, "POST", "/api/library/characters", ember.clone()).await;
    let uri = format!("/api/library/characters/{}", kept["key"].as_str().unwrap());

    let line = json!({ "line": "Strap in." });
    let (status, made) = send(&app, "POST", &format!("{uri}/voices"), line.clone()).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{made}");
    let made = settled(&app, made["id"].as_str().unwrap()).await;
    assert_eq!(made["state"], "done", "{made:#}");
    let step = &made["steps"][0];
    assert_eq!(step["description"], "low and gravelly.");
    assert_eq!(step["text"], json!(null));
    let files = [
        "voices.1.json",
        "voices.1.wav",
        "voices.2.json",
        "voices.2.wav",
        "voices.3.json",
        "voices.3.wav",
    ];
    assert_eq!(step["files"], json!(files));
    let folder = format!("/api/runs/{}/files", made["id"].as_str().unwrap());
    let second = bytes(&app, &format!("{folder}/voices.2.wav")).await;
    assert_ne!(second, bytes(&app, &format!("{folder}/voices.1.wav")).await);

    // Only a voice that a run made can be kept.
    let (unreadable, missing) = (StatusCode::UNPROCESSABLE_ENTITY, StatusCode::NOT_FOUND);
    for (run, file, refusal) in [
        (&made["id"], "voices.2.wav", unreadable),
        (&made["id"], "run.json", missing),
        (&kept["key"], "voices.2.json", missing),
    ] {
        let chosen = json!({ "run": run, "file": file });
        let (status, _) = send(&app, "POST", "/api/library/voices", chosen).await;
        assert_eq!(status, refusal, "{file}");
    }
    let chosen = json!({ "run": made["id"], "file": "voices.2.json" });
    let (status, voice) = send(&app, "POST", "/api/library/voices", chosen).await;
    assert_eq!(status, StatusCode::CREATED, "{voice}");
    let name = voice["voice"].as_str().unwrap();
    assert_eq!(
        second,
        bytes(&app, &format!("/api/library/voices/{name}")).await
    );

    ember["voiceProfile"] = json!("00000000-0000-4000-8000-000000000000");
    let (status, _) = send(&app, "PUT", &uri, ember.clone()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    ember["voiceProfile"] = json!(name);
    let (_, changed) = send(&app, "PUT", &uri, ember).await;
    assert_eq!(changed["since"]["look"], 1);
    assert_eq!(changed["since"]["voice"], 2);

    // They say a line in it now, and in the preset as they were before.
    let (_, said) = send(&app, "POST", &format!("{uri}/say"), line).await;
    let said = settled(&app, said["id"].as_str().unwrap()).await;
    assert_eq!(said["state"], "done", "{said:#}");
    assert!(said["steps"][0]["seed_used"].is_u64());
    let before = json!([{ "id": "voice", "kind": "voice", "line": "Strap in.", "voice": null,
        "speaker": { "id": kept["key"], "revision": 1 } }]);
    let before = run(&app, json!({ "steps": before })).await;
    assert_eq!(before["state"], "done", "{before:#}");
    let heard = async |run: &Value| {
        let id = run["id"].as_str().unwrap();
        bytes(&app, &format!("/api/runs/{id}/files/voice.wav")).await
    };
    // The sample says the same words, and the in-memory voice hums each at its own pitch.
    assert_eq!(heard(&said).await, second);
    assert_ne!(heard(&before).await, second);
}
