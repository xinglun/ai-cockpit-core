use serde_json::Value;
use std::{env, fs, path::Path};

fn main() {
    let mut args = env::args().skip(1);
    let receipt: Value = serde_json::from_slice(&fs::read(args.next().unwrap()).unwrap()).unwrap();
    assert_eq!(receipt["gateId"], "docs_closed_work_item_promotion");
    assert_eq!(receipt["state"], "passed");
    assert!(Path::new(&args.next().unwrap()).is_file());
}
