use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_in_sdk(bin_root: &Path, arch: &str) -> Option<PathBuf> {
    let direct = bin_root.join(arch).join("rc.exe");
    if direct.is_file() {
        return Some(direct);
    }
    let mut versions: Vec<PathBuf> = fs::read_dir(bin_root)
        .ok()?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_dir())
        .collect();
    versions.sort();
    versions
        .into_iter()
        .rev()
        .map(|version| version.join(arch).join("rc.exe"))
        .find(|path| path.is_file())
}

fn find_resource_compiler(arch: &str) -> Option<PathBuf> {
    if let Some(path) = env::var_os("RC") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    for variable in ["WindowsSdkVerBinPath", "WindowsSdkBinPath"] {
        if let Some(root) = env::var_os(variable)
            && let Some(found) = find_in_sdk(Path::new(&root), arch)
        {
            return Some(found);
        }
    }
    if let Some(sdk) = env::var_os("WindowsSdkDir")
        && let Some(found) = find_in_sdk(&Path::new(&sdk).join("bin"), arch)
    {
        return Some(found);
    }
    if let Some(program_files) = env::var_os("ProgramFiles(x86)")
        && let Some(found) = find_in_sdk(
            &Path::new(&program_files).join("Windows Kits").join("10").join("bin"),
            arch,
        )
    {
        return Some(found);
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=packaging/Nova.rc");
    println!("cargo:rerun-if-changed=packaging/logo.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x64",
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => return,
    };
    let Some(rc) = find_resource_compiler(arch) else {
        println!(
            "cargo:warning=Windows resource compiler (rc.exe) was not found; Nova.exe will not have an embedded icon"
        );
        return;
    };
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let resource = out_dir.join("Nova.res");
    let status = Command::new(&rc)
        .current_dir(manifest_dir.join("packaging"))
        .arg("/nologo")
        .arg("/fo")
        .arg(&resource)
        .arg("Nova.rc")
        .status();
    match status {
        Ok(status) if status.success() => {
            println!("cargo:rustc-link-arg-bins={}", resource.display());
        }
        Ok(status) => println!(
            "cargo:warning=rc.exe exited with {status}; Nova.exe will not have an embedded icon"
        ),
        Err(error) => println!(
            "cargo:warning=could not run rc.exe ({error}); Nova.exe will not have an embedded icon"
        ),
    }
}
