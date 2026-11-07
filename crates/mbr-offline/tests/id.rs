//! Upload ids (research R6).
#![allow(missing_docs)]

use mbr_offline::upload_id;

#[test]
fn id_is_24_lowercase_hex_and_changes_with_each_input() {
    let base = upload_id("s/n.bin", 10, 5, 4);
    assert_eq!(base.len(), 24);
    assert!(
        base.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    assert_eq!(base, upload_id("s/n.bin", 10, 5, 4));
    for other in [
        upload_id("s/m.bin", 10, 5, 4),
        upload_id("s/n.bin", 11, 5, 4),
        upload_id("s/n.bin", 10, 6, 4),
        upload_id("s/n.bin", 10, 5, 8),
    ] {
        assert_ne!(base, other);
    }
}
