use serde_json::{Value, json};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};

const REQUESTS: &[u8] = concat!(
    r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
    "\n",
    r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
    "\n",
)
.as_bytes();

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(super) fn read(binary: &Path, repo: &Path) -> io::Result<Value> {
    let mut child = Command::new(binary)
        .args(["mcp", "--repo"])
        .arg(repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let sent = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("missing MCP stdin"))
        .and_then(|mut stdin| stdin.write_all(REQUESTS));
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "MCP discovery exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    sent?;
    let mut server_info = None;
    let mut tools = None;
    for line in output.stdout.split(|&byte| byte == b'\n') {
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let mut response: Value = serde_json::from_slice(line)
            .map_err(|_| invalid("invalid MCP discovery response JSON"))?;
        if response["jsonrpc"] != "2.0" || response.get("error").is_some() {
            return Err(invalid("MCP discovery response failed"));
        }
        match response["id"].as_u64() {
            Some(1) if server_info.is_none() => {
                let info = response
                    .pointer_mut("/result/serverInfo")
                    .ok_or_else(|| invalid("MCP initialize returned no serverInfo"))?;
                if !info.is_object() {
                    return Err(invalid("MCP initialize returned invalid serverInfo"));
                }
                server_info = Some(info.take());
            }
            Some(2) if tools.is_none() => {
                let listed = response
                    .pointer_mut("/result/tools")
                    .ok_or_else(|| invalid("MCP tools/list returned no tools"))?;
                let entries = listed
                    .as_array()
                    .ok_or_else(|| invalid("MCP tools/list did not return an array"))?;
                if entries.iter().any(|entry| {
                    entry
                        .get("name")
                        .and_then(Value::as_str)
                        .is_none_or(str::is_empty)
                }) {
                    return Err(invalid("MCP tools/list returned an unnamed entry"));
                }
                tools = Some(listed.take());
            }
            _ => return Err(invalid("unexpected or duplicate MCP discovery response ID")),
        }
    }
    let server_info = server_info.ok_or_else(|| invalid("missing MCP initialize response"))?;
    let tools = tools.ok_or_else(|| invalid("missing MCP tools/list response"))?;
    Ok(json!({"tools": tools, "serverInfo": server_info}))
}
