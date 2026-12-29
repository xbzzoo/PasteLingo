use std::path::{Path, PathBuf};
use std::process::Command;

const SWIFT_SOURCE: &str = "swift/Translation.swift";

fn main() {
    println!("cargo:rustc-check-cfg=cfg(system_translation)");
    println!("cargo:rerun-if-changed={SWIFT_SOURCE}");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        build_translation();
    }
    tauri_build::build()
}

/// 编译系统翻译的 Swift 桥接。SDK 太老（低于 macOS 26）时跳过，App 照样能编译，只是没有这个引擎。
fn build_translation() {
    let sdk = output(Command::new("xcrun").args(["--sdk", "macosx", "--show-sdk-path"]));
    let version = output(Command::new("xcrun").args(["--sdk", "macosx", "--show-sdk-version"]));
    let major = version
        .split('.')
        .next()
        .and_then(|v| v.parse::<u32>().ok());
    if major.unwrap_or(0) < 26 {
        println!("cargo:warning=macOS SDK {version} 低于 26，这次编译不含苹果翻译");
        return;
    }

    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        _ => "x86_64",
    };
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let status = Command::new("xcrun")
        .args([
            "--sdk",
            "macosx",
            "swiftc",
            "-emit-library",
            "-static",
            "-O",
        ])
        .args(["-parse-as-library", "-module-name", "PasteLingoTranslation"])
        .args(["-target", &format!("{arch}-apple-macosx11.0"), "-sdk", &sdk])
        // 要链接什么由下面指定：老系统没有的库必须弱链接，否则 App 在那上面打不开
        .args(["-Xfrontend", "-disable-all-autolinking"])
        .args(["-runtime-compatibility-version", "none"])
        // 不把本机路径写进程序
        .args([
            "-file-prefix-map",
            &format!("{}=.", env!("CARGO_MANIFEST_DIR")),
        ])
        .arg("-o")
        .arg(out.join("libpaste_lingo_translation.a"))
        .arg(SWIFT_SOURCE)
        .status();
    if !status.is_ok_and(|status| status.success()) {
        println!("cargo:warning=Swift 桥接编译失败，这次编译不含苹果翻译");
        return;
    }

    println!("cargo:rustc-cfg=system_translation");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=paste_lingo_translation");
    println!(
        "cargo:rustc-link-search=native={}",
        Path::new(&sdk).join("usr/lib/swift").display()
    );
    println!("cargo:rustc-link-arg=-lswiftCore");
    for lib in [
        "Foundation",
        "NaturalLanguage",
        "CoreFoundation",
        "Dispatch",
        "IOKit",
        "ObjectiveC",
        "XPC",
        "_Builtin_float",
        "_Concurrency",
        "_StringProcessing",
    ] {
        println!("cargo:rustc-link-arg=-weak-lswift{lib}");
    }
    for arg in [
        "-weak_framework,Translation",
        "-framework,NaturalLanguage",
        "-framework,Foundation",
        "-rpath,/usr/lib/swift",
    ] {
        println!("cargo:rustc-link-arg=-Wl,{arg}");
    }
}

fn output(command: &mut Command) -> String {
    let output = command.output().map(|o| o.stdout).unwrap_or_default();
    String::from_utf8_lossy(&output).trim().to_owned()
}
