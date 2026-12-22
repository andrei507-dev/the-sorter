// Вкладывает в программу значок и сведения о ней.
fn main() {
    // значок вкладывается только в программу для Windows
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rerun-if-changed=../icon.ico");
    let mut res = winresource::WindowsResource::new();
    res.set_icon("../icon.ico").set("ProductName", "The Sorter").set("FileDescription", "The Sorter");
    res.compile().expect("не удалось вложить значок");
}
