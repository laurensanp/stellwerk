// Versionsangaben in der exe (Details → Eigenschaften). Ohne sie hielt Defenders ML-Erkennung
// das Stellwerk mehrmals für Schadsoftware („Bearfoos.B!ml“); Version und Dateiversion kommen aus Cargo.toml.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut r = winresource::WindowsResource::new();
    r.set("ProductName", "Stellwerk")
        .set("FileDescription", "Stellwerk – Dashboard für die eigenen Projekte auf diesem PC")
        .set("CompanyName", "laurensanp")
        .set("InternalName", "stellwerk")
        .set("OriginalFilename", "stellwerk.exe")
        .set("LegalCopyright", "laurensanp, github.com/laurensanp/stellwerk")
        .set("Comments", "https://github.com/laurensanp/stellwerk");
    r.compile().expect("Versionsangaben nicht eingebaut (rc.exe aus dem Windows SDK nötig)");
}
