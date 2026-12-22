fn main() {
    println!("cargo:rerun-if-changed=assets/lattice.ico");
    winresource::WindowsResource::new()
        .set_icon("assets/lattice.ico")
        .set("ProductName", "Lattice")
        .set("FileDescription", "Lattice")
        .set("CompanyName", "Project Graphite")
        .compile()
        .expect("the Windows resources compile");
}
