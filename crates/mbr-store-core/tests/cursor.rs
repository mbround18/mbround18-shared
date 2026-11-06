//! T006: cursor encoding, `Limit::clamp` and `Page::from_rows`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mbr_store_core::{Cursor, Limit, Page, StoreError};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Key {
    created_at: i64,
    id: String,
}

#[test]
fn tuple_keyset_roundtrips() {
    let c = Cursor::encode(&(1_700_000_000i64, "abc".to_owned()));
    let (ts, id): (i64, String) = c.decode().unwrap();
    assert_eq!((ts, id.as_str()), (1_700_000_000, "abc"));
}

#[test]
fn struct_keyset_roundtrips_and_is_urlsafe() {
    let key = Key {
        created_at: 42,
        id: "x/y+z".into(),
    };
    let c = Cursor::encode(&key);
    assert!(
        c.as_str()
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_'),
        "{c}"
    );
    assert_eq!(c.decode::<Key>().unwrap(), key);
}

#[test]
fn bad_base64_is_invalid_cursor() {
    let err = Cursor::from_raw("!!not base64!!")
        .decode::<(i64, String)>()
        .unwrap_err();
    assert!(matches!(err, StoreError::InvalidCursor), "{err:?}");
}

#[test]
fn wrong_version_byte_is_invalid_cursor() {
    use base64::Engine as _;
    let mut bytes = vec![0x02u8];
    bytes.extend_from_slice(br#"[1,"a"]"#);
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let err = Cursor::from_raw(raw).decode::<(i64, String)>().unwrap_err();
    assert!(matches!(err, StoreError::InvalidCursor));
}

#[test]
fn type_mismatch_is_invalid_cursor() {
    // serde accepts a struct from a sequence, so use a scalar that cannot become `Key`.
    let c = Cursor::encode(&String::from("just-a-string"));
    let err = c.decode::<Key>().unwrap_err();
    assert!(matches!(err, StoreError::InvalidCursor));
    assert_eq!(err.code(), "invalid_cursor");
}

#[test]
fn empty_string_is_invalid_cursor() {
    assert!(matches!(
        Cursor::from_raw("").decode::<i64>(),
        Err(StoreError::InvalidCursor)
    ));
}

#[test]
fn limit_clamp_uses_default_and_bounds() {
    assert_eq!(Limit::clamp(None, 100, 1000).value, 100);
    assert_eq!(Limit::clamp(Some(5), 100, 1000).value, 5);
    assert_eq!(Limit::clamp(Some(5000), 100, 1000).value, 1000);
    assert_eq!(Limit::clamp(Some(0), 100, 1000).value, 1);
    assert_eq!(Limit::clamp(None, 5000, 1000).value, 1000);
    assert_eq!(Limit::clamp(Some(7), 100, 1000).fetch_count(), 8);
}

#[test]
fn page_with_extra_row_sets_next_cursor_from_last_kept_row() {
    let limit = Limit::clamp(Some(3), 100, 1000);
    let rows: Vec<(i64, String)> = (0..4).map(|i| (i, format!("id{i}"))).collect();
    let page = Page::from_rows(rows, limit, |(ts, id)| (*ts, id.clone()));
    assert_eq!(page.items.len(), 3);
    let (ts, id): (i64, String) = page.next_cursor.unwrap().decode().unwrap();
    assert_eq!((ts, id.as_str()), (2, "id2"));
}

#[test]
fn page_without_extra_row_has_no_cursor() {
    let limit = Limit::clamp(Some(3), 100, 1000);
    let rows: Vec<i64> = vec![1, 2, 3];
    let page = Page::from_rows(rows, limit, |r| *r);
    assert_eq!(page.items, vec![1, 2, 3]);
    assert!(page.next_cursor.is_none());

    let page = Page::from_rows(Vec::<i64>::new(), limit, |r| *r);
    assert!(page.items.is_empty() && page.next_cursor.is_none());
}

#[test]
fn page_map_keeps_cursor() {
    let limit = Limit::clamp(Some(1), 100, 1000);
    let page = Page::from_rows(vec![1i64, 2], limit, |r| *r).map(|r| r * 10);
    assert_eq!(page.items, vec![10]);
    assert!(page.next_cursor.is_some());
}
