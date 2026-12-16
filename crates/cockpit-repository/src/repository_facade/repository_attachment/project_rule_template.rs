use super::*;
use template_offer_rule::allow_inert_project_rule_template;

#[path = "template_offer_rule.rs"]
mod template_offer_rule;

const TEMPLATE_FILENAME: &str = "rules.template.toml";
const TEMPLATE: &[u8] = b"schema_version = 2\nrules = []\ncases = []\n";

pub fn provide_initial_project_rule_template(
    root: &Path,
    attached: &AttachedProfile,
    initial_primary: bool,
) -> Result<bool, ObserverError> {
    if !allow_inert_project_rule_template!(initial_primary, false) {
        return Ok(false);
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let topology = cockpit_git::GitRepository::discover(&root)
        .and_then(|git| git.topology())
        .map_err(|error| linked_attachment_error(&root, error))?;
    if topology.kind != cockpit_git::GitTopologyKind::PrimaryWorktree
        || topology.repository_root != root
    {
        return Ok(false);
    }
    let attachment = LinkedAttachmentDirectory::open(&root)?;
    if attachment
        .binding(false)?
        .as_ref()
        .map(|(_, current)| current)
        != Some(attached)
    {
        return Err(linked_attachment_error(
            &root,
            "attachment changed before template setup",
        ));
    }
    let ai_path = root.join(".ai");
    let ai = attachment
        .ai()?
        .ok_or_else(|| linked_attachment_error(&ai_path, "attachment is unavailable"))?;
    let display = ai_path.join(TEMPLATE_FILENAME);
    let present = match ai.symlink_metadata(TEMPLATE_FILENAME) {
        Ok(metadata) if metadata.file_type().is_file() => true,
        Ok(_) => {
            return Err(linked_attachment_error(
                &display,
                "project rule template path is not a regular file",
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(source) => {
            return Err(ObserverError::Read {
                path: display,
                source,
            });
        }
    };
    if !allow_inert_project_rule_template!(initial_primary, present) {
        return Ok(false);
    }
    let ai_identity = legacy_closeout_source::directory_identity(&ai_path, &ai)?;
    let require_current = || {
        attachment.pinned.require_current()?;
        let current_ai = attachment.ai()?.ok_or_else(|| {
            linked_attachment_error(&ai_path, "attachment disappeared during template setup")
        })?;
        if legacy_closeout_source::directory_identity(&ai_path, &current_ai)? != ai_identity {
            return Err(linked_attachment_error(
                &ai_path,
                "attachment directory changed",
            ));
        }
        Ok(())
    };
    let written = evidence_store::write_cap_immutable_checked(
        &ai,
        TEMPLATE_FILENAME,
        &display,
        TEMPLATE,
        require_current,
    )?;
    require_current()?;
    Ok(written == 0)
}
