fn main() {
    if cfg!(feature = "desktop-shared-runtime")
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux")
    {
        println!(
            "cargo::rustc-link-arg-bin=a4n-migration=-Wl,-rpath,$ORIGIN:$ORIGIN/services:$ORIGIN/../lib/A4N"
        );
    }
}
