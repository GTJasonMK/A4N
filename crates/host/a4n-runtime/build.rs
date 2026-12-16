fn main() {
    println!("cargo:rerun-if-env-changed=A4N_RELEASE_REPOSITORY");
    println!(
        "cargo:rustc-env=A4N_BUILD_TARGET={}",
        std::env::var("TARGET").unwrap()
    );
}
