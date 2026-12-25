use serde_json::Value;
use std::io;
use std::path::Path;
use std::process::Command;

pub(super) fn observe(binary: &Path, repo: &Path, event_id: &str) -> io::Result<Value> {
    let output = super::checked(
        Command::new(binary)
            .args(["work-item", "coordination", "recover", "--repo"])
            .arg(repo)
            .args([
                "--event-id",
                event_id,
                "--consumer-work-item-id",
                "WI-B",
                "--consumer-generation",
                "1",
            ]),
    )?;
    let response: Value = serde_json::from_slice(&output.stdout)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let result = &response["result"];
    if result["eventId"].as_str() != Some(event_id)
        || result["consumerWorkItemId"].as_str() != Some("WI-B")
        || result["consumerGeneration"].as_u64() != Some(1)
        || result["providerWorkItemId"].as_str() != Some("WI-A")
        || result["providerGeneration"].as_u64() != Some(1)
        || result["currentProviderGeneration"].as_u64() != Some(2)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery did not bind the observed event to the expected provider and consumer generations",
        ));
    }
    if !response["projection"]["recoveries"]
        .as_array()
        .is_some_and(|recoveries| recoveries.contains(result))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "recovery receipt is absent from the refreshed coordination projection",
        ));
    }
    Ok(response)
}
