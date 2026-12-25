use anyhow::{Context, Result, ensure};
use cockpit_release::manifest::ReleaseManifest;
use std::{
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const TAP: &str = "ai-cockpit/smoke";
const FORMULA: &str = "ai-cockpit/smoke/ai-cockpit";

pub(crate) fn run(dist: &Path, target: &str) -> Result<()> {
    let architecture = mac_architecture(target)?;
    #[cfg(unix)]
    let _interruption = cockpit_verification::composition::OwnerInterruptionGuard::install()?;
    let helper = env::current_exe()?;
    check_native_mac(&helper, architecture)?;
    let manifest_path = dist.join("release-manifest.json");
    let manifest = ReleaseManifest::parse_str(&fs::read_to_string(&manifest_path)?)?;
    let artifact = manifest
        .artifacts()
        .iter()
        .find(|artifact| artifact.target == target)
        .context("release manifest is missing the Homebrew smoke archive")?;
    let temporary = tempfile::tempdir()?;
    let mut server = ArchiveServer::start(&helper, &manifest_path, dist, target, temporary.path())?;
    let port = server.port()?;
    let fixture_url = format!("http://127.0.0.1:{port}/");
    let public_archive = format!(
        "{fixture_url}{}/{}",
        manifest.tag, artifact.archive.filename
    );
    run_command(
        Command::new("curl")
            .args(["--fail", "--silent"])
            .arg(public_archive)
            .stdout(Stdio::null()),
        "probe exact local archive",
    )?;

    let formula = temporary.path().join("ai-cockpit.rb");
    crate::write_formula(&manifest_path, &formula, Some(fixture_url), None)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    run_command(
        Command::new("brew").args(["tap-new", "--no-git", TAP]),
        "create the smoke tap",
    )?;
    let repository = brew_path(&["--repository"])?;
    let target_formula = repository.join("Library/Taps/ai-cockpit/homebrew-smoke/Formula");
    fs::create_dir_all(&target_formula)?;
    fs::copy(&formula, target_formula.join("ai-cockpit.rb"))?;
    run_command(
        Command::new("brew").args(["install", "--formula", FORMULA]),
        "install staged Formula",
    )?;

    let installed = brew_path(&["--prefix", FORMULA])?.join("bin/ai-cockpit");
    let observed = output(
        Command::new("lipo").arg("-archs").arg(&installed),
        "inspect installed Formula architecture",
    )?;
    ensure!(
        observed == architecture,
        "installed Formula architecture does not match {target}"
    );
    run_command(
        Command::new("brew").args(["test", FORMULA]),
        "test staged Formula",
    )?;
    run_command(
        Command::new(&installed).arg("--version"),
        "read installed Runtime version",
    )?;
    run_command(
        Command::new("brew").args(["uninstall", FORMULA]),
        "uninstall staged Formula",
    )?;
    run_command(
        Command::new("brew").args(["untap", TAP]),
        "remove the smoke tap",
    )?;
    let installed_formulae = output(
        Command::new("brew").args(["list", "--formula"]),
        "list remaining Formulae",
    )?;
    ensure!(
        !installed_formulae
            .lines()
            .any(|formula| formula == "ai-cockpit"),
        "staged Formula remains installed after cleanup"
    );
    Ok(())
}

pub(crate) fn mac_architecture(target: &str) -> Result<&'static str> {
    match target {
        "aarch64-apple-darwin" => Ok("arm64"),
        "x86_64-apple-darwin" => Ok("x86_64"),
        _ => anyhow::bail!("unexpected Homebrew smoke target: {target}"),
    }
}

pub(crate) fn check_native_mac(executable: &Path, architecture: &str) -> Result<()> {
    let os = output(Command::new("uname").arg("-s"), "read smoke runner OS")?;
    let cpu = output(Command::new("uname").arg("-m"), "read smoke runner CPU")?;
    ensure!(
        os == "Darwin" && cpu == architecture,
        "runner must be native Darwin {architecture}"
    );
    let observed = output(
        Command::new("lipo").arg("-archs").arg(executable),
        "inspect native Mach-O architecture",
    )?;
    ensure!(
        observed == architecture,
        "{} is not a native {architecture} executable",
        executable.display()
    );
    Ok(())
}

fn brew_path(args: &[&str]) -> Result<PathBuf> {
    let value = output(Command::new("brew").args(args), "read Homebrew path")?;
    let path = PathBuf::from(value);
    ensure!(
        path.is_absolute(),
        "Homebrew did not return an absolute path"
    );
    Ok(path)
}

fn run_command(command: &mut Command, action: &str) -> Result<()> {
    let mut child = command.spawn().with_context(|| action.to_owned())?;
    loop {
        if let Err(error) = crate::adopter_install_acceptance::checkpoint() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "{action} failed: {status}");
            return Ok(());
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn output(command: &mut Command, action: &str) -> Result<String> {
    let result = command.output().with_context(|| action.to_owned())?;
    ensure!(
        result.status.success(),
        "{action} failed: {}",
        String::from_utf8_lossy(&result.stderr).trim()
    );
    Ok(String::from_utf8(result.stdout)?
        .trim_end_matches(['\r', '\n'])
        .to_owned())
}

struct ArchiveServer {
    child: Child,
    port_file: PathBuf,
}

impl ArchiveServer {
    fn start(
        helper: &Path,
        manifest: &Path,
        dist: &Path,
        target: &str,
        scratch: &Path,
    ) -> Result<Self> {
        let port_file = scratch.join("ai-cockpit-http-port");
        let child = Command::new(helper)
            .args([
                OsStr::new("serve-formula-archive"),
                OsStr::new("--manifest"),
                manifest.as_os_str(),
                OsStr::new("--dist"),
                dist.as_os_str(),
                OsStr::new("--target"),
                OsStr::new(target),
            ])
            .stdout(fs::File::create_new(&port_file)?)
            .stderr(Stdio::inherit())
            .spawn()
            .context("start isolated archive fixture server")?;
        Ok(Self { child, port_file })
    }

    fn port(&mut self) -> Result<u16> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            crate::adopter_install_acceptance::checkpoint()?;
            let text = fs::read_to_string(&self.port_file)?;
            if let Some((line, _)) = text.split_once('\n') {
                let port: u16 = line.trim_end_matches('\r').parse()?;
                ensure!(port != 0, "archive fixture server returned an invalid port");
                return Ok(port);
            }
            if let Some(status) = self.child.try_wait()? {
                anyhow::bail!("archive fixture server exited before announcing its port: {status}");
            }
            thread::sleep(Duration::from_millis(100));
        }
        anyhow::bail!("archive fixture server did not announce its port");
    }
}

impl Drop for ArchiveServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_architecture_is_defined_only_for_the_two_macos_lanes() {
        assert_eq!(mac_architecture("aarch64-apple-darwin").unwrap(), "arm64");
        assert_eq!(mac_architecture("x86_64-apple-darwin").unwrap(), "x86_64");
        assert!(mac_architecture("x86_64-unknown-linux-gnu").is_err());
    }
}
