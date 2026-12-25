mod process_observer_test_runner;

fn main() {
    std::process::exit(process_observer_test_runner::run(
        std::env::args_os().skip(1),
    ));
}
