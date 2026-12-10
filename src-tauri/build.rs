fn main() {
    println!("cargo:rerun-if-changed=../dist/web");
    tauri_build::build()
}
