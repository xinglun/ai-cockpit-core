use cockpit_core::Digest;
use cockpit_protocol::{PROTOCOL_VERSION, RuntimeContext};
use serde_json::Value;
use std::io::{self, Cursor};
use std::path::Path;

const LIMIT: usize = 16 * 1024 * 1024;

fn serve(input: &[u8], output: &mut Vec<u8>, bound: Option<&Path>) -> io::Result<()> {
    let runtime = RuntimeContext {
        runtime_version: "rpc-transport-fixture".into(),
        runtime_digest: Digest::sha256_bytes(b"rpc-transport-fixture"),
        protocol_version: PROTOCOL_VERSION,
    };
    if let Some(repo) = bound {
        cockpit_mcp::serve_with_repo(Cursor::new(input), output, repo, &runtime)
    } else {
        cockpit_mcp::serve(Cursor::new(input), output, &runtime)
    }
}

#[test]
fn rpc_transport_limit_counts_line_bytes_and_identifies_the_transport() {
    let scratch = tempfile::tempdir().unwrap();
    let absent = scratch.path().join("no-repository-read");
    let initialize = br#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#;
    let mut input = Vec::from(initialize.as_slice());
    input.resize(LIMIT - 1, b' ');
    input.push(b'\n');

    for bound in [None, Some(absent.as_path())] {
        let mut output = Vec::new();
        let mut over = input.clone();
        over.insert(LIMIT - 1, b' ');
        let error = serve(&over, &mut output, bound).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(error.to_string(), "mcp_transport:rpc_line_budget_exceeded");
        assert!(output.is_empty());

        serve(&input, &mut output, bound).unwrap();
        let response: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(response["id"], 1);
        assert!(response["result"]["protocolVersion"].is_string());
    }
    assert!(!absent.exists());
}

#[test]
fn legacy_wire_diagnostic_does_not_replace_transport_or_close_a_normal_session() {
    let valid = br#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"work_item_legacy_closeout_source_plan","arguments":{"workItemId":"WI-FIXTURE","request":{"schemaVersion":1,"operation":"register"}}}}"#;
    let duplicate = br#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"work_item_legacy_closeout_source_record","arguments":{"workItemId":"WI-FIXTURE","plan":{"schemaVersion":1,"schemaVersion":1}}}}"#;
    let initialize = br#"{"jsonrpc":"2.0","id":5,"method":"initialize"}"#;
    let mut input = Vec::from(duplicate.as_slice());
    input.push(b'\n');
    input.extend_from_slice(initialize);
    input.push(b'\n');

    let scratch = tempfile::tempdir().unwrap();
    let absent = scratch.path().join("no-repository-read");
    for bound in [None, Some(absent.as_path())] {
        let mut output = Vec::new();
        serve(&input, &mut output, bound).unwrap();
        let values = serde_json::Deserializer::from_slice(&output)
            .into_iter::<Value>()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let [legacy, ordinary] = values.as_slice() else {
            panic!("{values:?}")
        };
        assert_eq!(legacy["id"], 4);
        assert_eq!(legacy["result"]["isError"], true);
        assert!(
            legacy["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .starts_with("legacy_closeout_source:duplicate_json_key:")
        );
        assert_eq!(ordinary["id"], 5);
        assert!(ordinary["result"]["protocolVersion"].is_string());
    }

    let mut output = Vec::new();
    serve(valid, &mut output, None).unwrap();
    let unbound: Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(unbound["id"], 3);
    assert_eq!(unbound["error"]["code"], -32001);
    assert!(
        unbound["error"]["message"]
            .as_str()
            .unwrap()
            .contains("explicit repository binding")
    );
    let mut valid_at_cap = valid.to_vec();
    valid_at_cap.resize(LIMIT, b' ');
    cockpit_repository::validate_legacy_closeout_source_wire(&valid_at_cap).unwrap();
    valid_at_cap.push(b' ');
    assert_eq!(
        cockpit_repository::validate_legacy_closeout_source_wire(&valid_at_cap).unwrap_err(),
        "legacy_closeout_source:rpc_line_budget_exceeded",
    );
    assert!(!absent.exists());
}
