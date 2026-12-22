//! The clock that tests can set is refused in every build with optimisation and in every profile made from `release`.
fn main() {
    println!("cargo::rerun-if-changed=build.rs"); let var = |n: &str| std::env::var(n).unwrap_or_default();
    if std::env::var_os("CARGO_FEATURE_TEST_CLOCK").is_some() && (var("PROFILE") != "debug" || var("OPT_LEVEL") != "0") { println!("cargo::error=`test-clock` is for tests. It must not be in a program that somebody uses"); }
}
