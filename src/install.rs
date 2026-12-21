use crate::config::load_config;
use crate::package::{BuildSystem, Package, fetch_package, parse_package, interpolate_cmd};
use crate::index;
use crate::version::{self, PackageSpec};
use crate::meta::{write_meta, find_dependents};
use crate::spill;
use crate::verbosity::is_verbose;
use colored::Colorize;
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs as unix_fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::io;
use std::fmt;
use std::time::Duration;
use indicatif::{ProgressBar, ProgressStyle};
use sha2::{Digest, Sha256};

#[derive(Debug)]
pub struct InstallError(pub String);

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for InstallError {}

fn fail<T>(msg: impl Into<String>) -> Result<T, Box<dyn std::error::Error>> {
    Err(Box::new(InstallError(msg.into())))
}

pub fn report_unprinted(e: &(dyn std::error::Error + 'static)) {
    if e.downcast_ref::<InstallError>().is_none() {
        eprintln!("[rad] {} {}", "Error:".red(), e);
    }
}

fn spinner(msg: &str, verbose: bool) -> Option<ProgressBar> {
    if is_verbose() || verbose {
        return None;
    }
    let pb = ProgressBar::new_spinner();
    pb.set_style(
        ProgressStyle::with_template("[{spinner:}] [rad] {msg}")
            .unwrap()
            .tick_chars(r"\|/- "),
    );
    pb.set_message(msg.to_string());
    pb.enable_steady_tick(Duration::from_millis(150));
    Some(pb)
}

fn ask_to_install() -> io::Result<()> {
    print!("[rad] Are you sure that you want install this package? [Y/n]: ");
    io::stdout().flush().unwrap();
    let mut buffer = String::new();
    match io::stdin().read_line(&mut buffer) {
        Ok(_) => {},
        Err(error) => println!("[rad] {} {}", "Error:".red(), error),
    }
    match buffer.trim() {
        "y" | "Y" => {
            println!("[rad] Ok, Comrade, continuing");
            return Ok(()); 
        }
        "n" | "N" => {
            println!("[rad] Ok, Comrade, aborting");
            std::process::exit(0);     
        }
        _ => {
            eprintln!("[rad] I don't understand you");
            let _ = ask_to_install();
            return Ok(()); 
        }
    }
}

pub fn install_package(pkg_name: &str, prefix: &str, force: bool, askable: bool, going_install: bool, local: bool, processing: &mut HashSet<String>) -> Result<(), Box<dyn std::error::Error>> {
    let config = load_config();

    // `name@version` (a local toml path is taken as it is)
    let spec = if local {
        PackageSpec { name: pkg_name, version: None }
    } else {
        PackageSpec::parse(pkg_name)
    };
    let pkg_name = spec.name;

    let rad_path = if local {
        let path = if pkg_name.ends_with(".toml") { pkg_name.to_string() } else { format!("{}.toml", pkg_name) };
        if !Path::new(&path).exists() {
            eprintln!("[rad] {} local package file not found: {}", "Error:".red(), path);
            return fail("local package file not found");
        }
        path
    } else {
        match fetch_package(pkg_name) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("[rad] {} {}", "Error:".red(), e);
                return fail(format!("cannot fetch package '{}'", pkg_name));
            }
        }
    };

    let pkg = match parse_package(&rad_path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("[rad] {} {}", "Parse error:".red(), e);
            return fail(format!("cannot parse package '{}'", pkg_name));
        }
    };
    let (atom, origin_str) = if local {
        (
            format!("local/{}", pkg.name),
            format!("local file ({})", rad_path),
        )
    } else {
        match index::resolve_with_source(pkg_name, &config) {
            Ok((a, source)) => {
                let desc = if source.is_local {
                    format!("local overlay ({})", source.base)
                } else if source.base == config.repo.url {
                    "main repository".to_string()
                } else {
                    format!("remote overlay ({})", source.base)
                };
                (a, desc)
            }
            Err(e) => {
                eprintln!("[rad] {} {}", "Error:".red(), e);
                processing.remove(pkg_name);
                return fail(format!("cannot resolve package '{}'", pkg_name));
            }
        }
    };

    let category = atom.rsplit_once('/').map(|(c, _)| c).unwrap_or("");
    let use_flags = config.use_cfg.effective(&atom);

    let installed_meta = crate::meta::read_meta(&atom);

    // You can specify package version with '@<ver>'
    let _requested_pkg_name = match pkg_name.split_once('@') {
        Some((name, ver)) => (name, Some(ver.to_string())),
        None => (pkg_name, None),
    };

    let target_version = match spec.version {
        Some(req_ver) => {
            
            // We will look up if the specified version is available
            if pkg.version.contains(&req_ver.to_string()) {
                req_ver.to_string()
            } else {
                eprintln!(
                    "[rad] {} version '{}' is not available for package '{}'. Available: {}",
                    "Error:".red(),
                    req_ver,
                    pkg.name,
                    pkg.version.join(", ")
                );
                processing.remove(pkg_name);
                return fail(format!("cannot resolve package '{}'", pkg_name));
            }
        }
        None => {
            // If no specified version, we will take the newest one
            version::latest(&pkg.version)
                .cloned()
                .unwrap_or_default()
        }
    };

    // We need to have the correct source for the version
    let target_source = pkg.get_source_for_version(&target_version);
    let installed_version = installed_meta.as_ref().map(|m| &m.version);
    let has_same_version = installed_version.map_or(false, |ver| pkg.version.contains(ver));

    // We look if there is the newest version
    let newest = version::latest(&pkg.version);
    let needs_upgrade = match (installed_version, newest) {
        (Some(curr), Some(latest)) => curr != latest,
        _ => false,
    };

    // Checking before building
    if has_same_version && !needs_upgrade && !force {
        println!(
            "[rad] {} is already up to date ({})",
            atom.yellow(),
            target_version
        );
        processing.remove(pkg_name);
        return Ok(());
    } else if installed_version.is_some() && needs_upgrade {
        if let Some(latest) = newest {
            println!(
                "[rad] {} {} is already installed, newer version available: {} {}",
                atom.yellow(),
                installed_version.unwrap(),
                latest.green(),
                "[U]".green().bold()
            );
        }
    }
    // Package information
    println!("[rad] Building package {} ({})\n  \
        - {}\n  \
        - Package origin: {}\n\
        {}\n{}",
        atom.yellow(), 
        target_version.yellow(), 
        pkg.description, 
        origin_str, 
        if !pkg.unfree {
            format!("  - Package source: {}", target_source)
        }
        else {
            format!("{}", "  - Package is proprietary".red())
        },
        if is_installed(&atom) && going_install {
            format!("  - Installed version: {}", installed_meta.clone().unwrap().version)
        }
        else {
            format!("  - Package is not installed")
        }
    );

    if !config.build.allow_unfree && pkg.unfree {
        println!(" \
            [rad] {} This package is marked as proprietary! You install this at your own risk,\n  \
            to allow rad installing proprietary packages, change the next option in {} to true:\n\n    \
            {}\n    \
            {} = true\n\n  \
            You was warned, that you have no warranty for this. You are on your own, good luck", "Error:".red(), "/etc/rad/config.toml".bold(), "[build]".bold(), "allow_unfree".blue()
        );

        std::process::exit(1);
    }
    if config.build.ask && askable && going_install {
        let _ = ask_to_install();
    }

    if processing.contains(&pkg.name) {
        eprintln!(
            "[rad] {} circular dependency detected: {}!",
            "Error:".red(),
            atom.yellow()
        );
        return fail(format!("circular dependency: {}", atom));
    }

    processing.insert(pkg.name.clone());

    for dep in &pkg.effective_depends(&use_flags) {
        let dep_atom = index::resolve_with_source(dep, &config)
            .map(|(a, _)| a)
            .unwrap_or_else(|_| dep.clone());
        if !is_installed(&dep_atom) {
            println!("[rad] resolving dependency: {}", dep);
            if let Err(e) = install_package(dep, prefix, false, false, true, false, processing) {
                report_unprinted(e.as_ref());
                eprintln!(
                    "[rad] {} dependency {} failed, so {} was not built",
                    "Error:".red(),
                    dep.yellow(),
                    atom.yellow()
                );
                processing.remove(&pkg.name);
                return fail(format!("dependency {} of {} failed", dep, atom));
            }
        }
    }

    let src_dir = match download_and_extract(&pkg, &target_version) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("[rad] {} {}", "Error:".red(), e);
            processing.remove(&pkg.name);
            return fail(format!("cannot get sources of {}", atom));
        }
    };

    // 64 bit build
    let dest_dir = format!("/var/tmp/rad/build/image/{}", pkg.name);
    let _ = fs::remove_dir_all(&dest_dir);
    fs::create_dir_all(&dest_dir).unwrap();

    if let Err(e) = build_and_install(&pkg, &src_dir, prefix, &dest_dir, false, &use_flags) {
        eprintln!("[rad] {} {}", "build error:".red(), e);
        spill::release(&pkg.name);
        processing.remove(&pkg.name);
        return fail(format!("build of {} failed", atom));
    }

    // 32 bit build if needed
    if config.arch.multilib && pkg.multilib_support {
        println!("[rad] This package is multilib, so i build 32-bit version now");
        if let Err(e) = build_and_install(&pkg, &src_dir, prefix, &dest_dir, true, &use_flags) {
            eprintln!("[rad] {} {}", "multilib build error:".red(), e);
            processing.remove(&pkg.name);
            return fail(format!("32-bit build of {} failed", atom));
        }
    }

    // Read the old manifest before overwriting it
    let db_manifest = format!("/var/lib/rad/installed/{}", atom);
    let old_files: HashSet<String> = fs::read_to_string(&db_manifest)
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();

        
    // Now go register
    if going_install {
        let pb = spinner(&format!("Registering files for {}...", pkg.name), pkg.verbose);
        if let Err(e) = register_package_files(&atom, &dest_dir) {
            eprintln!("[rad] Registration error: {}", e);
        }
        if let Err(e) = write_meta(&atom, &target_version, category, &pkg.effective_depends(&use_flags), &use_flags) {
            eprintln!("[rad] Error writing meta: {}", e);
        }
        if let Some(pb) = pb {
            pb.finish_and_clear();
        }
    
        // And now merging
        if let Err(e) = merge(&dest_dir, "/", pkg.verbose) {
            eprintln!("[rad] {} {}", "merge error:".red(), e);
            processing.remove(&pkg.name);
            return fail(format!("installing files of {} failed", atom));
        }
    }
    else{
        if let Err(e) = merge(&dest_dir, &format!("{}/{}", &config.build.bin_cache_dir, pkg.name), pkg.verbose) {
            eprintln!("[rad] {} {}", "merge error:".red(), e);
            processing.remove(&pkg.name);
            return fail(format!("installing files of {} failed", atom));
        }
    }

    // Post-installation
    let post_install = &pkg.post_install;

    let current_libdir = format!("{}/lib", prefix);
    let cores = std::thread::available_parallelism()
        .map(|n| n.get().to_string())
        .unwrap_or_else(|_| "1".to_string());

    if going_install {
        for (i, cmd_str) in post_install.iter().enumerate() {
            let expanded_cmd = interpolate_cmd(cmd_str, &pkg, &target_version, &use_flags);
            let mut cmd = Command::new("sh");
            cmd.arg("-c").arg(&expanded_cmd);
            cmd.env("LIBDIR", &current_libdir)
            .env("RAD_CORES", &cores)
            .env("RAD_VERSION", &target_version);

            if Path::new(&src_dir).exists() {
                cmd.current_dir(&src_dir);
            }

            run_cmd(
                cmd,
                &format!("post-installation step {}/{}: {}", i + 1, post_install.len(), cmd_str),
                pkg.verbose,
            )?;
        }
    }

    // Remove outdated files, which weren't installed in new version of package
    if (force || needs_upgrade) && !old_files.is_empty() {
        cleanup_orphaned_files(&atom, &old_files);
    }

    let _ = fs::remove_dir_all(&dest_dir);
    spill::release(&pkg.name);
    let build_dir = format!("/var/tmp/rad/build/{}", pkg_name);
    let _ = fs::remove_dir_all(&build_dir);

    processing.remove(&pkg.name);
    if going_install {
        println!("[rad] Installation of {} finished successfully", atom.yellow());
    }
    else {
        println!("[rad] Building binary of {} finished successfully", atom.yellow());
    }

    if needs_upgrade && going_install {
        let mut failed_dependents = Vec::new();
        for dependent in find_dependents(&pkg.name) {
            println!("[rad] {} depends on updated {}, rebuilding", dependent, atom);
            let target = rebuild_target(&dependent);
            if let Err(e) = install_package(&target, prefix, true, false, true, false, processing) {
                report_unprinted(e.as_ref());
                failed_dependents.push(dependent);
            }
        }
        if !failed_dependents.is_empty() {
            eprintln!(
                "[rad] {} {} was installed, but rebuilding these packages failed: {}",
                "Error:".red(),
                atom.yellow(),
                failed_dependents.join(", ")
            );
            return fail("rebuilding dependents failed");
        }
    }

    Ok(())
}

fn rebuild_target(atom: &str) -> String {
    let Some(installed) = crate::meta::read_meta(atom) else {
        return atom.to_string();
    };
    let still_offered = fetch_package(atom)
        .ok()
        .and_then(|path| parse_package(&path).ok())
        .is_some_and(|p| p.version.contains(&installed.version));
    if still_offered {
        format!("{}@{}", atom, installed.version)
    } else {
        atom.to_string()
    }
}
fn sha256_file(path: &str) -> io::Result<String> {
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}
// Mismatch is always an error and a missing hash is only a warning for now
fn verify_archive(pkg: &Package, path: &str, target_version: &str) -> Result<(), String> {
    let Some(expected) = pkg.get_sha256_for_version(target_version) else {
        eprintln!("[rad] {} {} has no sha256, source is not verified", "Warning:".purple(), pkg.name);
        return Ok(());
    };
    let got = sha256_file(path).map_err(|e| format!("cannot hash {}: {}", path, e))?;
    if got != expected {
        let _ = fs::remove_file(path);
        return Err(format!(
            "sha256 mismatch for {}\n  expected: {}\n  got:      {}",
            pkg.name, expected, got
        ));
    }
    println!("[rad] Source is verified, good Comrade");
    Ok(())
}
pub fn download_and_extract(pkg: &Package, target_version: &str) -> Result<String, String> {
    let work_dir = format!("/var/tmp/rad/build/{}", pkg.name);

    // drop a stale spill mount from an earlier failed run
    spill::release(&pkg.name);
    fs::create_dir_all(&work_dir).map_err(|e| format!("cannot create build dir: {}", e))?;

    // Skip downloading if no source
    if pkg.source.is_empty() {
        println!("[rad] {} {} is proprietary and has no specified sha256, source is not verified", "Warning:".purple(), pkg.name);
        return Ok(work_dir);
    }

    let target_source = pkg.get_source_for_version(&target_version);
    let version_str = pkg.version.first().cloned().unwrap_or_default();

    if target_source.ends_with(".git")
        || (target_source.contains("github.com") && !target_source.contains(".tar"))
    {
        let mut git_cmd = std::process::Command::new("git");
        git_cmd.args(["clone", "--recursive", &target_source, &work_dir]);
        run_cmd(git_cmd, &format!("Cloning {}", target_source), pkg.verbose)?;
    } else {
        let archive_name = target_source.split('/').next_back().unwrap_or("source.tar.gz");
        let archive_path = format!("{}/{}", work_dir, archive_name);

        let mut wget_cmd = std::process::Command::new("wget");
        wget_cmd.args(["-c", &target_source, "-O", &archive_path]);
        run_cmd(wget_cmd, &format!("Downloading {}", target_source), pkg.verbose)?;
        verify_archive(pkg, &archive_path, target_version)?;

        let extract_cmd = if archive_path.ends_with(".zip") {
            let mut c = std::process::Command::new("unzip");
            c.args([&archive_path, "-d", &work_dir]);
            c
        } else {
            let mut c = std::process::Command::new("tar");
            c.args(["-xf", &archive_path, "-C", &work_dir]);
            c
        };

        run_cmd(extract_cmd, &format!("Extracting {}", archive_name), pkg.verbose)?;
    }
    let versioned = format!("{}/{}-{}", work_dir, pkg.name, version_str);
    let plain = format!("{}/{}", work_dir, pkg.name);
    if Path::new(&versioned).exists() {
        return Ok(versioned);
    }
    if Path::new(&plain).exists() {
        return Ok(plain);
    }

    fs::read_dir(&work_dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .find(|e| e.path().is_dir())
        .map(|e| e.path().to_string_lossy().to_string())
        .ok_or_else(|| "Could not find extracted source directory".to_string())
}

pub fn build_and_install(
    pkg: &Package,
    src_dir: &str,
    prefix: &str,
    dest_dir: &str,
    is_m32: bool,
    use_flags: &[String],
) -> Result<(), String> {
    fs::create_dir_all(dest_dir).unwrap();
    let mut current_configure_args = pkg.configure_args.clone();
    let mut current_libdir = format!("{}/lib", prefix);
    let config = load_config();
    let cores = if config.build.cores == 0 {
        num_cpus::get().to_string()
    } else {
        config.build.cores.to_string()
    };

    if is_m32 {
        println!("[rad] Building 32-bit version of {}", pkg.name);
        current_libdir = format!("{}/lib32", prefix);
        current_configure_args.push("--libdir=/usr/lib32".into());
        current_configure_args.push("CFLAGS=-m32".into());
        current_configure_args.push("CXXFLAGS=-m32".into());
        current_configure_args.push("LDFLAGS=-m32".into());
        current_configure_args.push("--host=i686-pc-linux-gnu".into());
        current_configure_args.extend(pkg.multilib_configure_args.clone());
    }

    match &pkg.build_system {
        BuildSystem::Autotools => {
            if is_verbose() || pkg.verbose {
                println!("[rad] Build system compiler: autotools");
            }
            let mut cmd = Command::new("./configure");
            cmd.arg(format!("--prefix={}", prefix))
                .arg(format!("--libdir={}", current_libdir))
                .current_dir(src_dir);
            for arg in &current_configure_args {
                cmd.arg(arg);
            }
            run_cmd(cmd, "Configure", pkg.verbose)?;
            run_cmd(make_cmd(src_dir, &[&format!("-j{}", cores)]), "Make", pkg.verbose)?;
            run_cmd(make_cmd(src_dir, &[&format!("DESTDIR={}", dest_dir), "install"]), "Install", pkg.verbose)?;
        }

        BuildSystem::Make => {
            if is_verbose() || pkg.verbose {
                println!("[rad] Build system compiler: make");
            }
            let mut args: Vec<String> = vec![format!("-j{}", cores)];
            for arg in &current_configure_args {
                args.push(arg.clone());
            }
            let args_ref: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
            run_cmd(make_cmd(src_dir, &args_ref), "Make", pkg.verbose)?;
            run_cmd(
                make_cmd(
                    src_dir,
                    &[
                        &format!("DESTDIR={}", dest_dir),
                        &format!("PREFIX={}", prefix),
                        "install",
                    ],
                ),
                "Install",
                pkg.verbose,
            )?;
        }

        BuildSystem::Cmake => {
            if is_verbose() || pkg.verbose {
                println!("[rad] Build system compiler: cmake/ninja");
            }
            let build_dir = format!("{}/build", src_dir);
            let _ = fs::remove_dir_all(&build_dir);
            fs::create_dir_all(&build_dir).unwrap();
            let mut cmd = Command::new("cmake");
            cmd.arg("..")
                .arg("-GNinja")
                .arg(format!("-DCMAKE_INSTALL_PREFIX={}", prefix))
                .arg(format!("-DCMAKE_INSTALL_LIBDIR={}", current_libdir))
                .current_dir(&build_dir);
            if is_m32 {
                cmd.arg("-DCMAKE_C_FLAGS=-m32");
                cmd.arg("-DCMAKE_CXX_FLAGS=-m32");
            }
            for arg in &current_configure_args {
                cmd.arg(arg);
            }
            run_cmd(cmd, "Cmake", pkg.verbose)?;
            run_cmd(ninja_cmd(&build_dir, &["-j", &cores]), "Ninja", pkg.verbose)?;
            run_cmd(ninja_install_cmd(&build_dir, dest_dir), "Install", pkg.verbose)?;
        }

        BuildSystem::Meson => {
            if is_verbose() || pkg.verbose {
                println!("[rad] Build system compiler: meson/ninja");
            }
            let build_dir = format!("{}/build", src_dir);
            let mut cmd = Command::new("meson");
            cmd.arg("setup")
                .arg(&build_dir)
                .arg(format!("--prefix={}", prefix))
                .arg(format!("--libdir={}", current_libdir))
                .current_dir(src_dir);
            for arg in &current_configure_args {
                cmd.arg(arg);
            }
            run_cmd(cmd, "Meson", pkg.verbose)?;
            run_cmd(ninja_cmd(&build_dir, &["-j", &cores]), "Ninja", pkg.verbose)?;
            run_cmd(ninja_install_cmd(&build_dir, dest_dir), "Install", pkg.verbose)?;
        }

        BuildSystem::Cargo => {
            if is_verbose() || pkg.verbose {
                println!("[rad] Build system compiler: cargo");
            }
            let mut cmd = Command::new("cargo");
            cmd.arg("build")
                .arg("--release")
                .arg("--jobs")
                .arg(cores)
                .current_dir(src_dir);
            run_cmd(cmd, "Build", pkg.verbose)?;
            let bin_dest = format!("{}{}/bin", dest_dir, prefix);
            fs::create_dir_all(&bin_dest).unwrap();
            let bin_src = format!("{}/target/release/{}", src_dir, pkg.name);
            fs::copy(&bin_src, format!("{}/{}", bin_dest, pkg.name))
                .map_err(|e| format!("copy binary failed: {}", e))?;
        }

        BuildSystem::Python => {
            if is_verbose() || pkg.verbose {
                println!("[rad] Build system compiler: python");
            }
            let mut cmd = Command::new("pip");
            cmd.args(["install", "--prefix", prefix, "--root", dest_dir, "."])
                .current_dir(src_dir);
            run_cmd(cmd, "Install", pkg.verbose)?;
        }

        BuildSystem::Manual {
            build_commands,
            install_commands,
        } => {
            if is_verbose() || pkg.verbose {
                println!("[rad] Build system: manual");
            }
            let target_version = version::latest(&pkg.version)
                .cloned()
                .unwrap_or_default();
            for (i, cmd_str) in build_commands.iter().enumerate() {
                let expanded_cmd = interpolate_cmd(cmd_str, &pkg, &target_version, &use_flags);
                let mut cmd = Command::new("sh");
                cmd.arg("-c").arg(&expanded_cmd);
                if Path::new(src_dir).exists() {
                    cmd.current_dir(src_dir);
                }

                cmd.env("PREFIX", prefix)
                    .env("RAD_VERSION", &target_version)
                    .env("LIBDIR", &current_libdir)
                    .env("IS_M32", if is_m32 { "1" } else { "0" })
                    .env("RAD_MULTILIB", if config.arch.multilib { "1" } else { "0" })
                    .env("RAD_CORES", &cores);
                run_cmd(
                    cmd,
                    &format!("Build step {}/{}: {}", i + 1, build_commands.len(), expanded_cmd),
                    pkg.verbose,
                )?;
            }
            for (i, cmd_str) in install_commands.iter().enumerate() {
                let expanded_cmd = interpolate_cmd(cmd_str, &pkg, &target_version, &use_flags);
                let mut cmd = Command::new("sh");
                cmd.arg("-c").arg(&expanded_cmd);

                if Path::new(src_dir).exists() {
                    cmd.current_dir(src_dir);
                }

                cmd.env("DESTDIR", dest_dir)
                    .env("PREFIX", prefix)
                    .env("RAD_VERSION", &target_version)
                    .env("LIBDIR", &current_libdir)
                    .env("IS_M32", if is_m32 { "1" } else { "0" })
                    .env("RAD_MULTILIB", if config.arch.multilib { "1" } else { "0" })
                    .env("RAD_CORES", &cores);
                run_cmd(
                    cmd,
                    &format!("Install step {}/{}: {}", i + 1, install_commands.len(), expanded_cmd),
                    pkg.verbose,
                )?;
            }
        }
    }

    if is_verbose() || pkg.verbose {
        println!("[rad] Build finished");
    }
    Ok(())
}

struct RunFail {
    msg: String,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    captured: bool,
    enospc: bool,
}

impl RunFail {
    fn plain(msg: String) -> Self {
        RunFail { msg, stdout: vec![], stderr: vec![], captured: false, enospc: false }
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn run_once(cmd: &mut Command, label: &str, verbose: bool) -> Result<(), RunFail> {
    if is_verbose() || verbose {
        println!("[rad] {}...", label);
        let status = cmd
            .status()
            .map_err(|e| RunFail::plain(format!("{} failed to start: {}", label, e)))?;
        if !status.success() {
            return Err(RunFail::plain(format!("{} exited with status: {}", label, status)));
        }
        return Ok(());
    }

    let pb = spinner(&format!("{}...", label), verbose);
    let output = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| RunFail::plain(format!("{} failed to start: {}", label, e)))?;

    if let Some(pb) = pb {
        pb.finish_and_clear();
    }
    if output.status.success() {
        println!("[rad] {} - done", label);
        return Ok(());
    }
    let needle = b"No space left on device";
    Err(RunFail {
        msg: format!("{} exited with status: {}", label, output.status),
        enospc: contains(&output.stdout, needle) || contains(&output.stderr, needle),
        stdout: output.stdout,
        stderr: output.stderr,
        captured: true,
    })
}

pub fn run_cmd(mut cmd: Command, label: &str, verbose: bool) -> Result<(), String> {
    let mut fail = match run_once(&mut cmd, label, verbose) {
        Ok(()) => return Ok(()),
        Err(f) => f,
    };

    // Build dir (tmpfs) full? Move the build tree to disk and retry this step once
    if let Some(root) = cmd.get_current_dir().and_then(spill::build_root_of) {
        if (fail.enospc || spill::low_on_space(&root)) && spill::try_spill(&root) {
            println!("[rad] {} - retrying with the build tree on disk", label);
            fail = match run_once(&mut cmd, label, verbose) {
                Ok(()) => return Ok(()),
                Err(f) => f,
            };
        }
    }

    if fail.captured {
        println!("[rad] {} - failed", label);
        
        // On failure we still want the logs, even without -v
        io::Write::write_all(&mut io::stdout(), &fail.stdout).ok();
        io::Write::write_all(&mut io::stderr(), &fail.stderr).ok();
    }
    Err(fail.msg)
}

pub fn make_cmd(dir: &str, args: &[&str]) -> Command {
    let mut c = Command::new("make");
    for a in args {
        c.arg(a);
    }
    c.current_dir(dir);
    c
}

pub fn ninja_cmd(dir: &str, args: &[&str]) -> Command {
    let mut c = Command::new("ninja");
    for a in args {
        c.arg(a);
    }
    c.current_dir(dir);
    c
}

pub fn ninja_install_cmd(build_dir: &str, dest_dir: &str) -> Command {
    let mut c = Command::new("ninja");
    c.arg("install")
        .env("DESTDIR", dest_dir)
        .current_dir(build_dir);
    c
}

pub fn register_package_files(atom: &str, dest_dir: &str) -> std::io::Result<()> {
    let manifest_path = format!("/var/lib/rad/installed/{}", atom);
    if let Some(parent) = Path::new(&manifest_path).parent() {
        fs::create_dir_all(parent)?;
    }
    let mut manifest = fs::File::create(&manifest_path)?;
    let dest_path = Path::new(dest_dir);
    collect_files(dest_path, dest_path, &mut manifest)
}

pub fn cleanup_orphaned_files(pkg_name: &str, old_files: &HashSet<String>) {
    let db_manifest = format!("/var/lib/rad/installed/{}", pkg_name);
    let new_files: HashSet<String> = fs::read_to_string(&db_manifest)
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();

    // Files owned by other packages, never touch these
    let shared = crate::remove::files_owned_by_others(pkg_name)
        .unwrap_or_default();

    let orphans: Vec<&String> = old_files
        .iter()
        .filter(|f| !new_files.contains(*f) && !shared.contains(*f))
        .collect();

    if orphans.is_empty() {
        return;
    }

    println!("[rad] Cleaning {} orphaned file(s) from previous install", orphans.len());
    for path_str in orphans {
        let path = Path::new(path_str);
        if path.exists() {
            match fs::remove_file(path) {
                Ok(_) => {
                    crate::remove::prune_empty_dirs(path);
                }
                Err(e) => eprintln!("[rad] {} could not remove orphan {}: {}", "Error:".red(), path_str, e),
            }
        }
    }
}

pub fn collect_files(root: &Path, current: &Path, manifest: &mut fs::File) -> std::io::Result<()> {
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_files(root, &path, manifest)?;
        } else {
            let relative = path.strip_prefix(root).unwrap();
            writeln!(manifest, "/{}", relative.display())?;
        }
    }
    Ok(())
}

pub fn merge(dest_dir: &str, install_path: &str, verbose: bool) -> Result<(), String> {
    let pb = spinner("Merging files...", verbose);
    let dest_path = Path::new(dest_dir);
    let result = merge_dir(dest_path, dest_path, Path::new(install_path))
        .map_err(|e| format!("Merge failed: {}", e));
    match &pb {
        Some(pb) => pb.finish_and_clear(),
        None => println!("[rad] Merge - done"),
    }
    result
}

pub fn merge_dir(root: &Path, current: &Path, target_base: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let src_path = entry.path();
        let relative = src_path.strip_prefix(root).unwrap();
        let dest_path = target_base.join(relative);
        if file_type.is_dir() {
            fs::create_dir_all(&dest_path)?;
            merge_dir(root, &src_path, target_base)?;
        } else {
            atomic_install(&src_path, &dest_path)?;
        }
    }
    Ok(())
}

// Atomic install
pub fn atomic_install(src: &Path, dest: &Path) -> std::io::Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(src)?;
        if dest.exists() {
            let _ = fs::remove_file(dest);
        }
        unix_fs::symlink(target, dest)?;
    } else {
        let tmp_name = match dest.file_name() {
            Some(name) => {
                let mut n = name.to_os_string();
                n.push(".rad_new");
                n
            }
            None => return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "destination path has no file name",
            )),
        };
        let tmp = dest.with_file_name(tmp_name);
        fs::copy(src, &tmp)?;
        let _ = fs::set_permissions(&tmp, meta.permissions());
        fs::rename(&tmp, dest)?;
    }
    Ok(())
}

pub fn is_installed(name: &str) -> bool {
    Path::new(&format!("/var/lib/rad/installed/{}", name)).exists()
}