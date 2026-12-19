// Вкладывает в программу значок и сведения о ней.
fn main() {
    println!("cargo:rerun-if-changed=../icon.ico");
    let mut res = winresource::WindowsResource::new();
    res.set_icon("../icon.ico").set("ProductName", "Сортировщик fb2").set("FileDescription", "Сортировщик fb2");
    res.compile().expect("не удалось вложить значок");
}
