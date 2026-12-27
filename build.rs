//! Builds the part of Vein that is written in Blood, and links it.
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=blood");
    println!("cargo:rerun-if-env-changed=BLOOD");
    println!("cargo:rerun-if-env-changed=BLOOD_CPU");
    println!("cargo:rerun-if-env-changed=VEIN_PORTABLE");
    println!("cargo:rerun-if-env-changed=PATH");
    let (host, target) = (env::var("HOST").unwrap(), env::var("TARGET").unwrap());
    if host != target {
        println!("cargo:warning=The Blood part is only built on the system it runs on, so this can be checked but not linked");
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let home = PathBuf::from(env::var("HOME").unwrap_or_default()).join(".blood/bin/blood");
    let blood = env::var("BLOOD").unwrap_or_else(|_| if home.exists() { home.display().to_string() } else { "blood".into() });
    let mut c = Command::new(&blood);
    c.args(["build", ".", "--opt", "3", "--emit", "staticlib", "-o"]).arg(out.join("libveinkit.a")).current_dir("blood");
    if env::var_os("BLOOD_CPU").is_none() {
        c.env("BLOOD_CPU", if env::var_os("VEIN_PORTABLE").is_some() { "generic" } else { "native" });
    }
    match c.output() {
        Ok(o) if o.status.success() => {}
        Ok(o) => panic!("Blood could not build blood/:\n{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
        Err(e) => panic!("Vein needs Blood, and `{blood}` did not start: {e}. Set BLOOD to where it is"),
    }
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=veinkit");
}
