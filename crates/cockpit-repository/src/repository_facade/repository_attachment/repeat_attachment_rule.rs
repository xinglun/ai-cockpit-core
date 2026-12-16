macro_rules! primary_attachment_config_requires_publication {
    ($preserves_existing_config:expr) => {
        !$preserves_existing_config
    };
}

pub(crate) use primary_attachment_config_requires_publication;
