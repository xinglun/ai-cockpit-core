use std::{env, fs, path::PathBuf};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let root = PathBuf::from(env::var_os("FIXTURE_ROOT").unwrap());
    if args
        .first()
        .is_some_and(|first| first == "adopter-acceptance")
    {
        for arg in args {
            println!("{arg}");
        }
        return;
    }
    match args.as_slice() {
        [api, paginate, slurp, path]
            if [api.as_str(), paginate, slurp, path]
                == [
                    "api",
                    "--paginate",
                    "--slurp",
                    "repos/fixture/local/actions/runs/31/artifacts",
                ] =>
        {
            print!(
                "{}",
                fs::read_to_string(root.join("inventory.json")).unwrap()
            )
        }
        [run, download, id, repo, project, name, asset, dir, dest]
            if [run.as_str(), download, id, repo, project, name, dir]
                == [
                    "run",
                    "download",
                    "31",
                    "--repo",
                    "fixture/local",
                    "--name",
                    "--dir",
                ] =>
        {
            let source = root.join("provider").join(asset);
            assert!(source.is_dir(), "unexpected download {asset}");
            let dest = PathBuf::from(dest);
            for entry in fs::read_dir(source).unwrap() {
                let entry = entry.unwrap();
                fs::copy(entry.path(), dest.join(entry.file_name())).unwrap();
            }
        }
        _ => panic!("unexpected provider operation: {args:?}"),
    }
}
