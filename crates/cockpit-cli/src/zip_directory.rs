use anyhow::{Context, Result, ensure};
use std::io::{Read, Seek, SeekFrom};

pub(crate) fn verify_directory_count(
    file: &mut (impl Read + Seek),
    start: u64,
    expected: usize,
) -> Result<()> {
    file.seek(SeekFrom::Start(start))?;
    let mut signature = [0; 4];
    for _ in 0..expected {
        file.read_exact(&mut signature)
            .context("invalid ZIP central directory")?;
        ensure!(
            signature == *b"PK\x01\x02",
            "ZIP archive member count does not match"
        );
        let mut header = [0; 42];
        file.read_exact(&mut header)
            .context("invalid ZIP central directory")?;
        let variable_length = [24, 26, 28]
            .into_iter()
            .map(|offset| i64::from(u16::from_le_bytes([header[offset], header[offset + 1]])))
            .sum();
        file.seek(SeekFrom::Current(variable_length))?;
    }
    file.read_exact(&mut signature)
        .context("invalid ZIP central directory")?;
    ensure!(
        matches!(&signature, b"PK\x05\x06" | b"PK\x06\x06"),
        "ZIP archive member count does not match"
    );
    Ok(())
}
