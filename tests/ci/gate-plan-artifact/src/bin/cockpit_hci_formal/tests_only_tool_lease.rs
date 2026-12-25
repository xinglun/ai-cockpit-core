use super::*;
use std::{
    ffi::OsString,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub(super) fn describe(args: impl Iterator<Item = OsString>) -> i32 {
    if args.count() != 0 {
        eprintln!("the read-only registered proof schedule accepts no inputs");
        return 2;
    }
    let rows = selected_proofs(Route::Release, None)
        .into_iter()
        .map(|(id, proof)| {
            json!({
                "id":id,
                "phases":proof_schedule::required_phases(proof)
                    .map(|phase| phase.name).collect::<Vec<_>>()
            })
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        eprintln!("the registered full Release proof schedule is empty");
        return 2;
    }
    println!(
        "{}",
        json!({
            "schemaVersion":1,
            "kind":"release_tests_registered_proof_schedule",
            "toolchain":toolchain(&LINUX),
            "rows":rows,
            "formalAcceptance":false
        })
    );
    0
}

pub(super) fn stage(args: impl Iterator<Item = OsString>) -> i32 {
    match stage_reviewed_tools(args) {
        Ok(observed) => {
            println!("{observed}");
            0
        }
        Err(error) => {
            eprintln!("test-only proof tool staging refused: {error:#}");
            2
        }
    }
}

pub(super) fn stage_reviewed_tools(args: impl Iterator<Item = OsString>) -> Result<Value> {
    ensure!(
        cfg!(all(
            target_os = "linux",
            target_arch = "x86_64",
            target_env = "gnu"
        )),
        "this test-only proof tool stage requires native x86_64 GNU/Linux"
    );
    let values = args.collect::<Vec<_>>();
    let [scratch, approved_until, rustup_source, rustup_sha] = values.as_slice() else {
        bail!("expected private scratch, approved expiry and independent Rustup path/digest");
    };
    let rustup_sha = rustup_sha
        .to_str()
        .context("approved Rustup digest not UTF-8")?;
    let scratch = PathBuf::from(scratch);
    let expires = approved_until
        .to_str()
        .context("invalid proof tool lease timestamp")?
        .parse::<u64>()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
    let remaining = Duration::from_secs(expires)
        .checked_sub(now)
        .filter(|duration| !duration.is_zero())
        .context("approved proof tool lease is expired")?;
    let metadata = fs::symlink_metadata(&scratch)?;
    ensure!(
        scratch.is_absolute()
            && scratch.canonicalize()? == scratch
            && metadata.is_dir()
            && fs::read_dir(&scratch)?.next().is_none(),
        "proof provisioning requires its own new canonical scratch"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            metadata.permissions().mode() & 0o077 == 0,
            "proof scratch is not private"
        );
    }
    let deadline = Deadline::after(remaining.min(Duration::from_secs(900)));
    let rustup = proof_rustup::stage(&scratch, Path::new(rustup_source), rustup_sha)?;
    let executable = provision_with_rustup(&scratch, &LINUX, deadline, &rustup)?;
    proof_rustup::validate(&scratch, rustup_sha)?;
    let bin = scratch
        .join("rustup/toolchains")
        .join(toolchain(&LINUX))
        .join("bin");
    proof_rustup::require_installed(&scratch, &rustup, &LINUX, &bin, deadline)?;
    proof_rustup::validate(&scratch, rustup_sha)?;
    let paths = [
        ("verus", executable.clone()),
        ("proofRustup", rustup),
        ("z3", executable.with_file_name("z3")),
        ("proofCargo", bin.join("cargo")),
        ("proofRustc", bin.join("rustc")),
    ];
    let facts = paths.iter().map(|(id, path)| -> Result<Value> {
        ensure!(
            path.starts_with(&scratch)
                && path.canonicalize()? == *path
                && fs::symlink_metadata(path)?.is_file(),
            "proof tool is not a pinned member of its isolated source"
        );
        Ok(json!({"id":id, "path":path, "sha256": format!("sha256:{:x}", Sha256::digest(fs::read(path)?))}))
    }).collect::<Result<Vec<_>>>()?;
    ensure!(
        !deadline.reached(),
        "proof tool preparation exceeded the approved window"
    );
    Ok(json!({
        "kind":"release_tests_prepared_proof_tools",
        "toolchain":toolchain(&LINUX),
        "approvedArchiveSha256": LINUX.archive_sha,
        "toolRoot":scratch,
        "tools":facts,
        "providerVerified":false,
        "formalAcceptance":false
    }))
}
