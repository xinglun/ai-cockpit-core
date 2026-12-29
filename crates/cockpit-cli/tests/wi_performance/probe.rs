use crate::benchmark_io;
use cockpit_verification::serial_child_resource_usage::measure_serial_child_resources;
use serde_json::Value;
use std::{
    io,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

pub(crate) struct Sample {
    pub(crate) exit: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
    pub(crate) wall_ms: f64,
    pub(crate) resources: Value,
}

pub(crate) fn run(program: &Path, arguments: &[String], limit: Duration) -> io::Result<Sample> {
    let mut command = Command::new(program);
    command.args(arguments);
    let ((output, elapsed), resources) = measure_serial_child_resources(|| {
        let start = Instant::now();
        let output = benchmark_io::capture(&mut command, limit);
        (output, start.elapsed())
    });
    let output = output?;
    Ok(Sample {
        exit: output.status.code(),
        stdout: output.stdout,
        stderr: output.stderr,
        wall_ms: benchmark_io::rounded(benchmark_io::ms(elapsed)),
        resources,
    })
}
