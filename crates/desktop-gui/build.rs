fn main() {
    // The Tauri executable embeds the Vite output. Without these invalidation
    // paths, `cargo build` can reuse an older executable after a successful
    // frontend build and present stale UI to the user.
    println!("cargo:rerun-if-changed=frontend/dist");
    println!("cargo:rerun-if-changed=frontend/src");
    println!("cargo:rerun-if-changed=frontend/vite.config.ts");
    println!("cargo:rerun-if-changed=frontend/package.json");
    tauri_build::build();
}
