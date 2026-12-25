// SPDX-License-Identifier: GPL-3.0-or-later
//! Gives the service a version resource, so installers and Windows can tell builds apart.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winresource::WindowsResource::new();
        res.set("ProductName", "Tunvia").set("FileDescription", "Tunvia helper service");
        if let Err(e) = res.compile() {
            println!("cargo:warning=no version resource: {e}");
        }
    }
}
