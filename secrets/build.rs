fn main() {
    #[cfg(target_vendor = "apple")]
    {
        println!("cargo:rerun-if-changed=src/darwin_keychain.mm");
        cc::Build::new()
            .cpp(true)
            .file("src/darwin_keychain.mm")
            .flag("-fobjc-arc")
            .flag("-std=c++17")
            .compile("exact_secrets_darwin");
        println!("cargo:rustc-link-lib=framework=Foundation");
        println!("cargo:rustc-link-lib=framework=Security");
    }
}
