use crate::manifest::RELEASE_PLATFORMS;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeReleaseTestLane {
    target: &'static str,
    os: &'static str,
    architecture: &'static str,
    runner_image: &'static str,
}

impl NativeReleaseTestLane {
    pub fn registered() -> impl ExactSizeIterator<Item = Self> {
        RELEASE_PLATFORMS.iter().map(|platform| Self {
            target: platform.target,
            os: platform.os,
            architecture: platform.architecture,
            runner_image: platform.runner_image,
        })
    }

    pub fn parse(target: &str) -> Option<Self> {
        Self::registered().find(|lane| lane.target == target)
    }

    pub fn target(self) -> &'static str {
        self.target
    }
    pub fn os(self) -> &'static str {
        self.os
    }
    pub fn rust_arch(self) -> &'static str {
        match self.architecture {
            "arm64" => "aarch64",
            architecture => architecture,
        }
    }

    pub fn runner_image(self) -> &'static str {
        self.runner_image
    }

    pub fn matches_process_host(
        self,
        os: &str,
        architecture: &str,
        native_target_env: &str,
    ) -> bool {
        let expected_env = match self.os {
            "linux" => "gnu",
            "windows" => "msvc",
            "macos" => "",
            _ => return false,
        };
        self.os == os && expected_env == native_target_env && self.rust_arch() == architecture
    }

    pub fn matches_current_process(self) -> bool {
        let environment = if cfg!(target_env = "gnu") {
            "gnu"
        } else if cfg!(target_env = "msvc") {
            "msvc"
        } else {
            ""
        };
        self.matches_process_host(std::env::consts::OS, std::env::consts::ARCH, environment)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_lanes_match_exactly_the_five_official_runner_pairs() {
        let workflow = include_str!("../../../.github/workflows/release.yml");
        let matrix = crate::workflow_targets::job_body(workflow, "build");
        let mut actual = Vec::new();
        for line in matrix {
            if let Some(os) = line.strip_prefix("          - os: ") {
                actual.push((os, ""));
            } else if let Some(target) = line.strip_prefix("            target: ") {
                assert!(actual.last().unwrap().1.is_empty());
                actual.last_mut().unwrap().1 = target;
            }
        }
        let registered = NativeReleaseTestLane::registered()
            .map(|lane| (lane.runner_image(), lane.target()))
            .collect::<Vec<_>>();
        assert_eq!(registered.len(), 5);
        assert_eq!(actual.len(), 5);
        registered
            .iter()
            .for_each(|pair| assert_eq!(actual.iter().filter(|item| *item == pair).count(), 1));
        assert!(NativeReleaseTestLane::parse("macos-15-intel").is_none());
        assert!(NativeReleaseTestLane::parse("x86_64-pc-windows-gnu").is_none());
    }

    #[test]
    fn os_architecture_and_abi_must_match_independently() {
        for (target, os, arch, abi) in [
            ("aarch64-apple-darwin", "macos", "aarch64", ""),
            ("x86_64-apple-darwin", "macos", "x86_64", ""),
            ("aarch64-unknown-linux-gnu", "linux", "aarch64", "gnu"),
            ("x86_64-unknown-linux-gnu", "linux", "x86_64", "gnu"),
            ("x86_64-pc-windows-msvc", "windows", "x86_64", "msvc"),
        ] {
            let lane = NativeReleaseTestLane::parse(target).unwrap();
            assert_eq!(lane.os(), os);
            assert!(lane.matches_process_host(os, arch, abi));
            assert!(!lane.matches_process_host("foreign", arch, abi));
            assert!(!lane.matches_process_host(os, "unknown", abi));
            assert!(!lane.matches_process_host(os, arch, "foreign"));
        }
    }
}
