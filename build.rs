fn main() {
    println!("cargo:rerun-if-changed=assets/wspackager.ico");
    println!("cargo:rerun-if-changed=packaging/windows/wspackager.rc");
    #[cfg(windows)]
    embed_resource::compile_for(
        "packaging/windows/wspackager.rc",
        ["wspackager"],
        embed_resource::NONE,
    )
    .manifest_required()
    .expect("Failed to embed the Windows application icon");

    #[cfg(all(windows, feature = "windows-setup"))]
    {
        println!("cargo:rerun-if-changed=packaging/windows/setup");
        println!("cargo:rerun-if-changed=build/panel.bmp");
        embed_resource::compile_for(
            "packaging/windows/setup/wizard.rc",
            ["wspackager-setup"],
            embed_resource::NONE,
        )
        .manifest_required()
        .expect("Failed to embed setup resources");
    }
}
