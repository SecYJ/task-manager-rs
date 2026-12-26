//! Puts the icon and the version into the exe, for Explorer and the taskbar.

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    let version = env!("CARGO_PKG_VERSION");
    let numbers = version.replace('.', ",");
    let resource = format!(
        r#"#pragma code_page(65001)
1 ICON "{root}/assets/app.ico"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "Task Manager"
      VALUE "ProductName", "Task Manager"
      VALUE "OriginalFilename", "task-manager.exe"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        root = env!("CARGO_MANIFEST_DIR").replace('\\', "/"),
    );
    let path = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("app.rc");
    std::fs::write(&path, resource).unwrap();
    embed_resource::compile(path, embed_resource::NONE).manifest_optional().unwrap();
}
