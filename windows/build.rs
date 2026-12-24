fn main() {
    println!("cargo:rerun-if-changed=assets/snapclip.rc");
    println!("cargo:rerun-if-changed=assets/snapclip.manifest");
    println!("cargo:rerun-if-changed=assets/snapclip.ico");
    println!("cargo:rerun-if-changed=assets/lucide-license.txt");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile_for("assets/snapclip.rc", ["SnapClip"], embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
