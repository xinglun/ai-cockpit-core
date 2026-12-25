pub fn annotated_commit(text: &str, reference: &str) -> Result<Option<String>, &'static str> {
    if text.is_empty() {
        return Ok(None);
    }
    let peeled_ref = format!("{reference}^{{}}");
    let mut object = None;
    let mut peeled = None;
    for line in text.lines() {
        let (revision, actual) = line.split_once('\t').ok_or("malformed remote tag record")?;
        if !crate::lower_hex::has_width(revision, &[40]) {
            return Err("invalid remote tag revision");
        }
        let slot = if actual == reference {
            &mut object
        } else if actual == peeled_ref {
            &mut peeled
        } else {
            return Err("unexpected remote tag ref");
        };
        if slot.replace(revision).is_some() {
            return Err("duplicate remote tag record");
        }
    }
    if object.is_none() || peeled.is_none() {
        return Err("public tag is not annotated");
    }
    Ok(peeled.map(str::to_owned))
}
