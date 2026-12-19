fn main() {
    println!("cargo:rerun-if-env-changed=FREYA_NIGHTLY_COMMIT");
}
