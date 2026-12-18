//! The API-format workflow loader (US3).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_imagegen::workflow::{Fill, Placeholder, Workflow, WorkflowError};
use serde_json::Value;

const FLOW: &str = r#"{
  "3": {"class_type": "KSampler", "inputs": {"seed": "$seed", "steps": 4, "model": ["4", 0]}},
  "5": {"class_type": "EmptyLatentImage", "inputs": {"width": "$width", "height": "$height", "batch_size": 1}},
  "6": {"class_type": "CLIPTextEncode", "inputs": {"text": "$prompt"}},
  "7": {"class_type": "CLIPTextEncode", "inputs": {"text": "$negative_prompt"}},
  "8": {"class_type": "Note", "inputs": {"text": "a $prompt here"}},
  "9": {"class_type": "SaveImage", "inputs": {"filename_prefix": "img"}}
}"#;

const fn fill(prompt: &str) -> Fill<'_> {
    Fill {
        prompt,
        negative_prompt: "blurry",
        seed: 42,
        width: 832,
        height: 1216,
    }
}

/// The tree's shape: every path to a leaf with the leaf's JSON type.
fn shape(value: &Value, path: &str, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => map
            .iter()
            .for_each(|(k, v)| shape(v, &format!("{path}/{k}"), out)),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .for_each(|(i, v)| shape(v, &format!("{path}/{i}"), out)),
        Value::String(_) => out.push(format!("{path}:string")),
        Value::Number(_) => out.push(format!("{path}:number")),
        Value::Bool(_) => out.push(format!("{path}:bool")),
        Value::Null => out.push(format!("{path}:null")),
    }
}

fn shape_of(value: &Value) -> Vec<String> {
    let mut out = Vec::new();
    shape(value, "", &mut out);
    out
}

#[test]
fn fills_typed_values() {
    let flow = Workflow::load(FLOW.as_bytes(), None).unwrap();
    let filled = flow.fill(&fill("a crowned stag"));
    assert_eq!(filled["6"]["inputs"]["text"], "a crowned stag");
    assert_eq!(filled["7"]["inputs"]["text"], "blurry");
    assert_eq!(filled["3"]["inputs"]["seed"], 42);
    assert!(filled["3"]["inputs"]["seed"].is_number());
    assert_eq!(filled["5"]["inputs"]["width"], 832);
    assert_eq!(filled["5"]["inputs"]["height"], 1216);
    assert_eq!(filled["3"]["inputs"]["steps"], 4);
    assert_eq!(
        filled["8"]["inputs"]["text"], "a $prompt here",
        "only whole strings"
    );
    assert_eq!(flow.output_node(), "9");
    for p in [
        Placeholder::Prompt,
        Placeholder::NegativePrompt,
        Placeholder::Seed,
        Placeholder::Width,
        Placeholder::Height,
    ] {
        assert!(flow.has(p), "{p:?}");
    }
}

#[test]
fn fingerprint_is_over_the_exact_bytes() {
    let a = Workflow::load(FLOW.as_bytes(), None).unwrap();
    let b = Workflow::load(FLOW.as_bytes(), None).unwrap();
    assert_eq!(a.fingerprint(), b.fingerprint());
    assert_eq!(
        a.fingerprint(),
        mbr_imagegen::sha256_fingerprint(FLOW.as_bytes())
    );
    let hex = a.fingerprint().strip_prefix("sha256:").unwrap();
    assert_eq!(hex.len(), 64);
    assert!(
        hex.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    );
    let spaced = FLOW.replace('\n', "\n ");
    assert_ne!(
        Workflow::load(spaced.as_bytes(), None)
            .unwrap()
            .fingerprint(),
        a.fingerprint()
    );
}

const HOSTILE: [&str; 23] = [
    r#"x", "inputs": {}}, "99": {"class_type": "Evil"} $seed $width }"#,
    "\"",
    "}",
    "{",
    "\\",
    "\\\"",
    "$seed",
    "$width",
    "$height",
    "$prompt",
    "$negative_prompt",
    "line one\nline two\r\n",
    "tab\there",
    r#"{"6": {"class_type": "SaveImage"}}"#,
    r#"[1, 2, {"a": null}]"#,
    "null",
    "true",
    "12345",
    "\u{0000}nul",
    "emoji 🦌 and ünïcødé",
    "</script><script>alert(1)</script>",
    "' OR 1=1 --",
    "${prompt}",
];

#[test]
fn a_hostile_prompt_cannot_change_the_tree() {
    let flow = Workflow::load(FLOW.as_bytes(), None).unwrap();
    let plain = shape_of(&flow.fill(&fill("plain")));
    let long = "long $seed ".repeat(2000);
    for hostile in HOSTILE.into_iter().chain([long.as_str()]) {
        let filled = flow.fill(&Fill {
            negative_prompt: hostile,
            ..fill(hostile)
        });
        assert_eq!(shape_of(&filled), plain, "{hostile:?}");
        assert_eq!(filled["6"]["inputs"]["text"], hostile);
        assert_eq!(filled["7"]["inputs"]["text"], hostile);
        assert_eq!(filled["3"]["inputs"]["seed"], 42);
    }
}

#[test]
fn refuses_what_it_cannot_use() {
    assert_eq!(Workflow::load(b"{nope", None), Err(WorkflowError::NotJson));
    let ui = Workflow::load(br#"{"nodes": [], "links": []}"#, None).unwrap_err();
    assert!(matches!(ui, WorkflowError::NotApiFormat(_)), "{ui:?}");
    assert!(ui.to_string().contains("API format"), "{ui}");
    assert!(matches!(
        Workflow::load(b"[1, 2]", None),
        Err(WorkflowError::NotApiFormat(_))
    ));
    assert!(matches!(
        Workflow::load(b"{}", None),
        Err(WorkflowError::NotApiFormat(_))
    ));
    let no_prompt = FLOW.replace("\"$prompt\"", "\"fixed\"");
    let err = Workflow::load(no_prompt.as_bytes(), None).unwrap_err();
    assert_eq!(err, WorkflowError::NoPrompt);
    assert!(err.to_string().contains("$prompt"));
    let no_save = FLOW.replace("SaveImage", "PreviewImage");
    assert_eq!(
        Workflow::load(no_save.as_bytes(), None),
        Err(WorkflowError::NoOutputNode)
    );
    let two = FLOW.replace(
        r#""9": {"#,
        r#""10": {"class_type": "SaveImage", "inputs": {}}, "9": {"#,
    );
    assert_eq!(
        Workflow::load(two.as_bytes(), None),
        Err(WorkflowError::SeveralOutputNodes)
    );
    assert_eq!(
        Workflow::load(two.as_bytes(), Some("10"))
            .unwrap()
            .output_node(),
        "10"
    );
    assert_eq!(
        Workflow::load(FLOW.as_bytes(), Some("77")),
        Err(WorkflowError::UnknownOutputNode("77".into()))
    );
}

#[test]
fn underscore_entries_are_metadata_and_never_sent() {
    let with_meta = FLOW.replacen(
        '{',
        r#"{"_consumer": {"negativePrompt": "ignored"}, "_note": "hi","#,
        1,
    );
    let flow = Workflow::load(with_meta.as_bytes(), None).unwrap();
    assert_eq!(flow.metadata()["_consumer"]["negativePrompt"], "ignored");
    assert_eq!(flow.metadata()["_note"], "hi");
    let filled = flow.fill(&fill("x"));
    assert!(filled.get("_consumer").is_none());
    assert!(filled.get("_note").is_none());
    assert_eq!(filled["6"]["inputs"]["text"], "x");
    assert_eq!(
        Workflow::load(FLOW.as_bytes(), None)
            .unwrap()
            .metadata()
            .len(),
        0
    );
}

#[test]
fn optional_placeholders_may_be_absent() {
    let minimal = r#"{
      "6": {"class_type": "CLIPTextEncode", "inputs": {"text": "$prompt"}},
      "9": {"class_type": "SaveImage", "inputs": {}}
    }"#;
    let flow = Workflow::load(minimal.as_bytes(), None).unwrap();
    assert!(flow.has(Placeholder::Prompt));
    assert!(!flow.has(Placeholder::Seed));
    assert!(!flow.has(Placeholder::NegativePrompt));
    let filled = flow.fill(&fill("only this"));
    assert_eq!(filled["6"]["inputs"]["text"], "only this");
}

#[test]
fn a_placeholder_in_metadata_does_not_count() {
    let only_meta = r#"{
      "_x": "$prompt",
      "9": {"class_type": "SaveImage", "inputs": {}}
    }"#;
    assert_eq!(
        Workflow::load(only_meta.as_bytes(), None),
        Err(WorkflowError::NoPrompt)
    );
}
