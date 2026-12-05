mod claims;
mod policy;

pub use policy::{check, check_current_documents};

#[cfg(test)]
mod tests;
