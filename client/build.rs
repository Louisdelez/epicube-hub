//! Windows : inscrit l'icône dans l'exécutable (bureau, barre des tâches, explorateur).
fn main() {
    println!("cargo:rerun-if-changed=../packaging/icon/icon.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("../packaging/icon/icon.ico");
        resource.compile().expect("icône de l'exécutable");
    }
}
