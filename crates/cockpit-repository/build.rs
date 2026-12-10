use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs, io,
    path::{Path, PathBuf},
};

#[path = "src/material_source_inventory.rs"]
mod material_source_inventory;

fn collect_rust(directory: &Path, files: &mut BTreeSet<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            collect_rust(&path, files)?;
        } else if kind.is_file() && path.extension().is_some_and(|extension| extension == "rs") {
            files.insert(path);
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let package =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").ok_or("missing package directory")?);
    let workspace = package
        .parent()
        .and_then(Path::parent)
        .ok_or("missing workspace directory")?
        .canonicalize()?;
    let output = PathBuf::from(env::var_os("OUT_DIR").ok_or("missing build output directory")?);
    let mut candidates = BTreeSet::new();
    for directory in material_source_inventory::SOURCE_TREES {
        let path = workspace.join(directory);
        println!("cargo:rerun-if-changed={}", path.display());
        collect_rust(&path, &mut candidates)?;
    }
    for file in material_source_inventory::SOURCE_FILES {
        let path = workspace.join(file);
        println!("cargo:rerun-if-changed={}", path.display());
        candidates.insert(path);
    }
    let mut sources = BTreeMap::new();
    for path in candidates {
        let relative = path
            .strip_prefix(&workspace)?
            .to_str()
            .ok_or("non-UTF-8 material source path")?
            .replace('\\', "/");
        if material_source_inventory::selects(&relative) {
            let source = path.canonicalize()?;
            if source != path || !fs::symlink_metadata(&source)?.is_file() {
                return Err(
                    format!("non-canonical or nonregular material source: {relative}").into(),
                );
            }
            sources.insert(relative, source);
        }
    }
    let mut source_list = String::from("&[\n");
    for (relative, path) in sources {
        use std::fmt::Write as _;
        let path = path.to_str().ok_or("non-UTF-8 material source location")?;
        writeln!(source_list, "    ({relative:?}, include_bytes!({path:?})),")?;
    }
    source_list.push_str("]\n");
    fs::write(output.join("material-analysis-sources.rs"), source_list)?;
    Ok(())
}
