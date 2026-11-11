// System import libraries the gnullvm MinGW runtime doesn't bundle (opengl32, gdi32, shell32...),
// copied from rustup's -gnu runtime into link/. See .cargo/config.toml for why this builds gnullvm.
fn main() {
    println!("cargo:rustc-link-search=native={}/link", env!("CARGO_MANIFEST_DIR"));
    println!("cargo:rerun-if-changed=link");
}
