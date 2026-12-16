use anyhow::{Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Deserialize, serde::Serialize)]
pub(super) struct PortableTarget {
    pub(super) package: String,
    pub(super) kind: String,
    pub(super) target: String,
    pub(super) source: PathBuf,
}

pub(super) type FeatureProjection = BTreeMap<PortableTarget, Vec<String>>;

#[derive(Debug, Eq, PartialEq)]
pub(super) enum ScopedCompatibility {
    Equivalent,
    FeaturesDiffer,
}

pub(super) fn scoped_compatibility(
    expected: &FeatureProjection,
    actual: &FeatureProjection,
) -> Result<ScopedCompatibility> {
    ensure!(
        !expected.is_empty() && expected.keys().eq(actual.keys()),
        "Mac scoped compilation differs from the exact target namespace"
    );
    Ok(if expected == actual {
        ScopedCompatibility::Equivalent
    } else {
        ScopedCompatibility::FeaturesDiffer
    })
}

#[cfg(test)]
#[test]
fn exact_namespace_is_required_before_comparing_features() {
    let target = PortableTarget {
        package: "widget".into(),
        kind: "test".into(),
        target: "audit".into(),
        source: "crates/widget/tests/audit.rs".into(),
    };
    let expected = FeatureProjection::from([(target.clone(), vec!["serde".into()])]);
    let different = FeatureProjection::from([(target.clone(), vec![])]);
    assert_eq!(
        scoped_compatibility(&expected, &expected).unwrap(),
        ScopedCompatibility::Equivalent
    );
    assert_eq!(
        scoped_compatibility(&expected, &different).unwrap(),
        ScopedCompatibility::FeaturesDiffer
    );
    assert!(scoped_compatibility(&expected, &FeatureProjection::new()).is_err());
    let mut extra = expected.clone();
    extra.insert(
        PortableTarget {
            target: "extra".into(),
            ..target
        },
        vec![],
    );
    assert!(scoped_compatibility(&expected, &extra).is_err());
}

pub(super) fn target(
    root: &Path,
    id: &(String, String, String, PathBuf),
) -> Result<PortableTarget> {
    Ok(PortableTarget {
        package: id.0.clone(),
        kind: id.1.clone(),
        target: id.2.clone(),
        source: id.3.strip_prefix(root)?.into(),
    })
}

pub(super) fn entry(
    root: &Path,
    id: &(String, String, String, PathBuf),
    features: &Value,
) -> Result<(PortableTarget, Vec<String>)> {
    let mut features = serde_json::from_value::<Vec<String>>(features.clone())?;
    features.sort_unstable();
    ensure!(
        features.windows(2).all(|pair| pair[0] != pair[1]),
        "duplicate portable Mac feature"
    );
    Ok((target(root, id)?, features))
}

pub(super) fn role_targets(projection: &FeatureProjection) -> Value {
    json!(
        projection
            .iter()
            .map(|(id, features)| json!({"identity":id,"features":features}))
            .collect::<Vec<_>>()
    )
}

pub(super) fn scope_targets(projection: &FeatureProjection) -> Value {
    json!(projection.iter().map(|(id, features)|json!({"package":id.package,"kind":id.kind,"target":id.target,"source":id.source,"features":features})).collect::<Vec<_>>())
}

pub(super) fn decode_features(rows: &Value) -> Result<FeatureProjection> {
    let mut result = FeatureProjection::new();
    let rows = rows
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("Mac authority features are not an array"))?;
    for row in rows {
        let id = serde_json::from_value::<PortableTarget>(row.clone())?;
        let features = serde_json::from_value::<Vec<String>>(row["features"].clone())?;
        ensure!(
            features.windows(2).all(|w| w[0] < w[1]) && result.insert(id, features).is_none(),
            "duplicate Mac authority feature or identity"
        );
    }
    Ok(result)
}

pub(super) fn candidate(
    scope: &Value,
    features: &Value,
    docs: &BTreeMap<&str, u64>,
) -> Result<String> {
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(
            &json!({"scope":scope,"targetFeatures":features,"rustdocPopulation":docs})
        )?)
    ))
}

pub(super) fn compiled_units(
    bytes: &[u8],
    root: &Path,
    target_directory: &Path,
) -> Result<BTreeSet<String>> {
    let root = root
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("non-UTF8 Mac source path"))?;
    let directory = target_directory
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("non-UTF8 Mac target directory"))?;
    let normalized = |text: &str| text.replace(directory, "$TARGET").replace(root, "$SOURCE");
    let mut units = BTreeSet::new();
    for line in std::io::BufRead::lines(std::io::BufReader::new(bytes)) {
        let unit: Value = serde_json::from_str(&line?)?;
        let reason = unit["reason"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("missing Mac Cargo reason"))?;
        if !matches!(reason, "compiler-artifact" | "build-script-executed") {
            continue;
        }
        let package = unit["package_id"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("missing Mac Cargo package identity"))?;
        let value = if reason == "compiler-artifact" {
            let mut files = unit["filenames"]
                .as_array()
                .ok_or_else(|| anyhow::anyhow!("missing Mac Cargo unit outputs"))?
                .iter()
                .map(|value| {
                    let name = value
                        .as_str()
                        .ok_or_else(|| anyhow::anyhow!("invalid Mac unit output path"))?;
                    ensure!(
                        Path::new(name).starts_with(target_directory),
                        "Mac unit output outside target directory"
                    );
                    Ok(normalized(name))
                })
                .collect::<Result<Vec<_>>>()?;
            let mut features = serde_json::from_value::<Vec<String>>(unit["features"].clone())?;
            files.sort_unstable();
            features.sort_unstable();
            ensure!(
                !files.is_empty() && unit["target"].is_object() && unit["profile"].is_object(),
                "missing Mac compiler artifact build context"
            );
            json!({"reason":reason,"package":normalized(package),"target":unit["target"]["name"],
                "kind":unit["target"]["kind"],"crateTypes":unit["target"]["crate_types"],
                "profile":unit["profile"],"files":files,"features":features})
        } else {
            for field in ["linked_libs", "linked_paths", "cfgs", "env"] {
                ensure!(
                    unit[field].is_array(),
                    "missing Mac build-script context: {field}"
                );
            }
            let out = unit["out_dir"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("Mac build-script output directory absent"))?;
            ensure!(
                Path::new(out).starts_with(target_directory),
                "Mac build-script output outside target directory"
            );
            let context = normalized(&serde_json::to_string(&json!([
                unit["linked_libs"],
                unit["linked_paths"],
                unit["cfgs"],
                unit["env"]
            ]))?);
            json!({"reason":reason,"package":normalized(package),"out":normalized(out),"context":context})
        };
        units.insert(format!("{:x}", Sha256::digest(serde_json::to_vec(&value)?)));
    }
    ensure!(!units.is_empty(), "Mac Cargo compiler-unit proof absent");
    Ok(units)
}

#[cfg(test)]
#[test]
fn compiler_unit_projection_rejects_dependency_drift_with_unchanged_harness() {
    let target = Path::new("/a/target");
    let line = |dependency: &str| {
        let unit = |name: &str, suffix: &str| {
            json!({"reason":"compiler-artifact","package_id":name,"target":{"name":name,"kind":["lib"],"crate_types":["lib"]},
                "profile":{"test":false},"filenames":[format!("/a/target/debug/{name}-{suffix}.rlib")],"features":[]})
        };
        format!(
            "{}\n{}\n",
            unit("dependency", dependency),
            unit("harness", "same")
        )
    };
    let full = compiled_units(line("full").as_bytes(), Path::new("/a"), target).unwrap();
    let scoped = compiled_units(line("scope").as_bytes(), Path::new("/a"), target).unwrap();
    assert_eq!(full.intersection(&scoped).count(), 1);
    assert!(!scoped.is_subset(&full));
    assert!(compiled_units(b"{}", Path::new("/a"), target).is_err());
}
