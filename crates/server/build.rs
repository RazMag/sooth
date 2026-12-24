//! A release build has the interface inside. Without this, cargo wouldn't
//! notice that it was built anew.

fn main() {
    println!("cargo:rerun-if-changed=../../web/dist");
}
