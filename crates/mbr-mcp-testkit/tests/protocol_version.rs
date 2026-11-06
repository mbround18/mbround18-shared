//! Contract `testkit.md` "Protocol version": the pinned version is one rmcp still speaks.
//!
//! rmcp 3.8 names the list `KNOWN_VERSIONS` (the contract, written against 3.5.1, says
//! `SUPPORTED`); it is also the default `supported_protocol_versions()` of a server.

use mbr_mcp_testkit::PROTOCOL_VERSION;
use rmcp::model::ProtocolVersion;

#[test]
fn pinned_version_is_known_to_rmcp() {
    // A bump is a one-line decision: compare with what rmcp would pick.
    println!(
        "PROTOCOL_VERSION={PROTOCOL_VERSION} rmcp LATEST_WITH_INITIALIZE={} LATEST={}",
        ProtocolVersion::LATEST_WITH_INITIALIZE.as_str(),
        ProtocolVersion::LATEST.as_str()
    );
    assert!(
        ProtocolVersion::KNOWN_VERSIONS
            .iter()
            .any(|v| v.as_str() == PROTOCOL_VERSION),
        "{PROTOCOL_VERSION} is not in rmcp's KNOWN_VERSIONS"
    );
}
