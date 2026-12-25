use std::{collections::BTreeSet, fs, process::Command};

#[test]
fn two_merge_git_structure_preserves_file_identity() {
    let temporary = tempfile::tempdir().expect("temporary Git repository");
    let root = temporary.path();
    let command = |arguments: &[&str]| {
        Command::new("git")
            .current_dir(root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(arguments)
            .output()
            .expect("run local Git")
    };
    let git = |arguments: &[&str]| {
        let output = command(arguments);
        assert!(output.status.success(), "{arguments:?}: {output:?}");
        String::from_utf8(output.stdout)
            .expect("Git text")
            .trim_end()
            .to_owned()
    };
    let write = |path: &str, contents: &str| {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("fixture parent")).expect("fixture directory");
        fs::write(path, contents).expect("fixture contents");
    };
    let commit = |message: &str| {
        git(&["add", "-A"]);
        git(&["commit", "-qm", message]);
        git(&["rev-parse", "HEAD"])
    };
    let parents = |rev: &str| git(&["show", "-s", "--format=%P", rev]);
    let tree = |rev: &str| git(&["rev-parse", &format!("{rev}^{{tree}}")]);
    let ancestor = |left: &str, right: &str| {
        let output = command(&["merge-base", "--is-ancestor", left, right]);
        let code = output.status.code();
        assert!(matches!(code, Some(0 | 1)), "{output:?}");
        code == Some(0)
    };

    git(&["init", "-qb", "main"]);
    for (name, value) in [
        ("user.name", "Git structure fixture"),
        ("user.email", "fixture@example.invalid"),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
        ("core.filemode", "true"),
    ] {
        git(&["config", name, value]);
    }
    write("source.txt", "base\n");
    let base = commit("base");
    git(&["checkout", "-qb", "implementation"]);
    let names = ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt", "f.md"];
    let pages = [
        "docs/overview.md",
        "docs/overview.ja.md",
        "docs/overview.zh-CN.md",
        "docs/detail.md",
        "docs/detail.ja.md",
        "docs/detail.zh-CN.md",
    ];
    let active = |name| format!("fixture/staging/{name}");
    let stored = |name| format!("fixture/stored/{name}");
    let status_file = "fixture/status.txt";
    let manifest = "fixture/stored/index.txt";
    for name in names {
        write(&active(name), &format!("ordinary staged file {name}\n"));
    }
    write(status_file, "fixture status: pending\n");
    for page in pages {
        write(page, "fixture page: pending\n");
    }
    let head = commit("source candidate");
    git(&["checkout", "-q", "main"]);
    git(&["merge", "--no-ff", "-qm", "source merge", "implementation"]);
    let first = git(&["rev-parse", "HEAD"]);
    git(&["checkout", "-q", "implementation"]);
    for &name in &names[1..] {
        write(&active(name), &format!("ordinary finalized file {name}\n"));
    }
    let status_bytes = "fixture status: complete\nfixture label: alpha\n";
    write(status_file, status_bytes);
    let finish = commit("finish fixture");
    fs::create_dir_all(root.join("fixture/stored")).expect("stored directory");
    for name in names {
        fs::rename(root.join(active(name)), root.join(stored(name))).expect("rename fixture");
    }
    let index_bytes = "fixture index: alpha\n";
    write(manifest, index_bytes);
    let stored_revision = commit("store fixture");
    for page in pages {
        write(page, "fixture page: complete\n");
    }
    let docs = commit("project fixture pages");
    git(&["checkout", "-q", "main"]);
    git(&["merge", "--no-ff", "-qm", "sync merge", "implementation"]);
    let second = git(&["rev-parse", "HEAD"]);
    let tracking_ref = "refs/remotes/fixture/main";
    git(&["update-ref", tracking_ref, &second]);

    assert_eq!(parents(&first), format!("{base} {head}"));
    assert_eq!(parents(&stored_revision), finish);
    assert_eq!(parents(&docs), stored_revision);
    assert_eq!(parents(&second), format!("{first} {docs}"));
    assert_eq!(tree(&first), tree(&head));
    assert_eq!(tree(&second), tree(&docs));
    assert_eq!(git(&["merge-base", &first, &docs]), head);
    assert!(ancestor(&second, tracking_ref));
    assert!(!ancestor(&first, &docs));
    for (left, right) in [
        (&head, &finish),
        (&finish, &stored_revision),
        (&stored_revision, &docs),
        (&docs, &second),
    ] {
        assert!(ancestor(left, right));
    }

    let finish_changes = std::iter::once(format!("M:{status_file}"))
        .chain(names[1..].iter().map(|&name| format!("M:{}", active(name))))
        .collect::<BTreeSet<_>>();
    let stored_changes = std::iter::once(format!("A:{manifest}"))
        .chain(names.map(|name| format!("R100:{}=>{}", active(name), stored(name))))
        .collect::<BTreeSet<_>>();
    let docs_changes = pages.map(|path| format!("M:{path}")).into_iter().collect();
    for (rev, expected) in [
        (&finish, finish_changes),
        (&stored_revision, stored_changes),
        (&docs, docs_changes),
    ] {
        let diff = git(&[
            "diff-tree",
            "--raw",
            "--no-commit-id",
            "-r",
            "-M",
            &parents(rev),
            rev,
        ]);
        let actual = diff
            .lines()
            .map(|line| {
                let mut columns = line.split('\t');
                let fields = columns
                    .next()
                    .expect("diff metadata")
                    .split_whitespace()
                    .collect::<Vec<_>>();
                assert!(matches!(fields[0], ":000000" | ":100644"));
                assert!(matches!(fields[1], "000000" | "100644"));
                let status = fields[4];
                let path = columns.next().expect("changed path");
                let record = if status.starts_with('R') {
                    format!(
                        "{status}:{path}=>{}",
                        columns.next().expect("rename destination")
                    )
                } else {
                    format!("{status}:{path}")
                };
                assert!(columns.next().is_none());
                record
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(actual, expected, "{rev}");
    }

    let blob = |rev: &str, path: &str| git(&["rev-parse", "--verify", &format!("{rev}:{path}")]);
    let bytes = |rev: &str, path: &str| {
        let output = command(&["show", &format!("{rev}:{path}")]);
        assert!(output.status.success(), "{output:?}");
        output.stdout
    };
    assert_eq!(blob(&finish, status_file), blob(&second, status_file));
    assert_eq!(bytes(&second, status_file), status_bytes.as_bytes());
    assert_eq!(blob(&stored_revision, manifest), blob(&second, manifest));
    assert_eq!(bytes(&second, manifest), index_bytes.as_bytes());
    for name in names {
        let path = stored(name);
        assert_eq!(blob(&stored_revision, &path), blob(&second, &path));
    }

    let changed_index = "fixture index: beta\n";
    write(manifest, changed_index);
    let changed = commit("change fixture bytes");
    assert_ne!(blob(&stored_revision, manifest), blob(&changed, manifest));
    assert_eq!(bytes(&changed, manifest), changed_index.as_bytes());
}
