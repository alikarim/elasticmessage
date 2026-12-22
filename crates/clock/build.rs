//! Refuses the clock that tests can set in every build with optimisation and in every profile made from `release`. It sees
//! what Cargo tells it: the profile, and the flags for the compiler from the environment or the configuration.
fn main() {
    println!("cargo::rerun-if-changed=build.rs"); println!("cargo::rerun-if-env-changed=CARGO_ENCODED_RUSTFLAGS"); let var = |n: &str| std::env::var(n).unwrap_or_default();
    if std::env::var_os("CARGO_FEATURE_TEST_CLOCK").is_some() && (var("PROFILE") != "debug" || var("OPT_LEVEL") != "0" || var("CARGO_ENCODED_RUSTFLAGS").split('\x1f').any(optimises)) { println!("cargo::error=`test-clock` is for tests. It must not be in a program that somebody uses"); }
}
/// `-O`, also behind other letters as in `-gO`, and `opt-level` with anything but 0, in each way to write it.
fn optimises(flag: &str) -> bool {
    let short = flag.starts_with('-') && flag.trim_start_matches(['-', 'g', 'v']).starts_with('O');
    short || flag.replace('_', "-").split_once("opt-level=").is_some_and(|(_, level)| level != "0")
}
