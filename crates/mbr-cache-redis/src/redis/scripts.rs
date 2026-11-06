//! Lua scripts the adapter runs atomically on the server.

use std::sync::LazyLock;

use redis::Script;

/// Compare-and-delete: `DEL KEYS[1]` only while it still holds `ARGV[1]`. Returns `1` when the
/// key was ours and is gone, `0` otherwise.
pub(super) static COMPARE_AND_DELETE: LazyLock<Script> = LazyLock::new(|| {
    Script::new(
        "if redis.call('GET', KEYS[1]) == ARGV[1] then return redis.call('DEL', KEYS[1]) else return 0 end",
    )
});
