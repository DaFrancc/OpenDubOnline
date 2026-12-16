// The site is built into the program from web/dist. Make sure the folder
// exists so the program still compiles before the site has been built; it
// then serves a page saying how to build it.
fn main() {
    let dist = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist");
    std::fs::create_dir_all(&dist).expect("create web/dist");
    println!("cargo:rerun-if-changed=../../web/dist");
}
