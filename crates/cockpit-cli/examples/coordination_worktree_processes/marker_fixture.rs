use std::{
    fs::OpenOptions,
    io::{self, Write},
};

fn main() -> io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(env!("AI_COCKPIT_COORDINATION_FIXTURE_MARKER"))?
        .write_all(b"native coordination marker\n")
}
