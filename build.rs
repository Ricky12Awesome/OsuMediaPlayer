use std::{env, path::PathBuf, process::Command};

fn run(command: &mut Command) {
    let status = command.status().expect("could not run CMake");
    assert!(status.success(), "Realm Core build failed: {command:?}");
}

fn main() {
    println!("cargo:rerun-if-changed=native/realm/CMakeLists.txt");
    println!("cargo:rerun-if-changed=native/realm/reader.cpp");
    println!("cargo:rerun-if-env-changed=OSU_REALM_CORE_SOURCE");
    println!("cargo:rerun-if-env-changed=CMAKE_GENERATOR");
    let build = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("realm");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let mut configure = Command::new("cmake");
    configure.args(["-S", "native/realm", "-B"]).arg(&build);
    configure.args([
        "-DCMAKE_BUILD_TYPE=Release",
        "-DCMAKE_POLICY_VERSION_MINIMUM=3.5",
    ]);
    if target_os == "windows" {
        assert_eq!(
            env::var("CARGO_CFG_TARGET_ENV").as_deref(),
            Ok("msvc"),
            "Realm requires MSVC on Windows"
        );
        let generator = env::var("CMAKE_GENERATOR").unwrap_or_default();
        if generator.is_empty() || generator.starts_with("Visual Studio") {
            let platform = match target_arch.as_str() {
                "x86" => "Win32",
                "x86_64" => "x64",
                "aarch64" => "ARM64",
                _ => panic!("Unsupported Windows architecture: {target_arch}"),
            };
            configure.args(["-A", platform]);
        }
        let features = env::var("CARGO_CFG_TARGET_FEATURE").unwrap_or_default();
        let runtime = if features.split(',').any(|feature| feature == "crt-static") {
            "MultiThreaded"
        } else {
            "MultiThreadedDLL"
        };
        configure.arg(format!("-DCMAKE_MSVC_RUNTIME_LIBRARY={runtime}"));
    } else if target_os == "macos" {
        let arch = if target_arch == "aarch64" {
            "arm64"
        } else {
            &target_arch
        };
        configure.arg(format!("-DCMAKE_OSX_ARCHITECTURES={arch}"));
    }
    if let Some(source) = env::var_os("OSU_REALM_CORE_SOURCE") {
        let source = std::path::absolute(source).expect("invalid Realm Core source path");
        assert!(
            source.is_dir(),
            "Invalid Realm Core source path: {source:?}"
        );
        configure.arg(format!(
            "-DFETCHCONTENT_SOURCE_DIR_REALM_CORE={}",
            source.display()
        ));
    } else {
        configure.arg("-DFETCHCONTENT_SOURCE_DIR_REALM_CORE=");
    }
    run(&mut configure);
    let jobs = env::var("NUM_JOBS")
        .ok()
        .and_then(|jobs| jobs.parse::<usize>().ok())
        .unwrap_or(2)
        .clamp(1, 8);
    run(Command::new("cmake").arg("--build").arg(&build).args([
        "--target",
        "osu_realm",
        "--config",
        "Release",
        "--parallel",
        &jobs.to_string(),
    ]));
    println!(
        "cargo:rustc-link-search=native={}",
        build.join("lib").display()
    );
    println!("cargo:rustc-link-lib=static=osu_realm");
    println!("cargo:rustc-link-lib=static=realm");
    if target_os == "windows" {
        println!("cargo:rustc-link-lib=static=osu_realm_zlib");
        for library in ["version", "psapi", "bcrypt"] {
            println!("cargo:rustc-link-lib={library}");
        }
    } else if target_os == "macos" {
        println!("cargo:rustc-link-lib=z");
        println!("cargo:rustc-link-lib=c++");
        println!("cargo:rustc-link-lib=compression");
        println!("cargo:rustc-link-lib=framework=Foundation");
    } else {
        println!("cargo:rustc-link-lib=z");
        println!("cargo:rustc-link-lib=stdc++");
    }
}
