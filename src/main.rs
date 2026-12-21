use colored::Colorize;
use rad::config::*;
use rad::install::*;
use rad::package::*;
use rad::remove::*;
use std::collections::HashSet;
use std::process::{Command, Stdio};
use std::env;

fn is_there(name: &str) -> Result<(), String> {
    let status = Command::new("which")
        .arg(name)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| format!("{}", "install which first".blue()))?;

    if status.success() { Ok(()) } else { Err(format!("not found")) }
}

// Exit with a non-zero status if the installation failed
fn run_install(result: Result<(), Box<dyn std::error::Error>>) {
    if let Err(e) = result {
        report_unprinted(e.as_ref());
        std::process::exit(1);
    }
}

fn main()  {
    let config = load_config();
    let version = option_env!("CARGO_PKG_VERSION").unwrap_or("unknown");
    let prefix = "/usr";
    let overlays_formatted = config.repo.overlays
        .iter()
        .map(|s| format!("\n      {}", s.yellow()))
        .collect::<String>();

    let deps = vec!["cargo", "make", "cmake", "meson", "ninja", "pip", "tar", "unzip", "git", "wget", "sh"];

    let mut pargs = pico_args::Arguments::from_env();

    if env::args().len() < 2 {
        eprintln!(
            "[rad] Comrade, please specify a valid argument\nTry 'rad --help' for more information"
        );
        return;
    }

    let mut help = false;
    while pargs.contains(["-h", "--help"]) {
        help = true;
    }

    let mut ver = false;
    while pargs.contains(["-V", "--version"]) {
        ver = true;
    }

    let mut sync = false;
    while pargs.contains(["-s", "--sync"]) {
        sync = true;
    }

    let mut list = false;
    while pargs.contains(["-L", "--list"]) {
        list = true;
    }

    let mut info = false;
    while pargs.contains(["-I", "--info"]) {
        info = true;
    }

    let mut clear = false;
    while pargs.contains(["-C", "--clear"]) {
        clear = true;
    }

    let mut local = false;
    while pargs.contains(["-l", "--local"]) {
        local = true;
    }

    let mut verbose = false;
    while pargs.contains(["-v", "--verbose"]) {
        verbose = true;
    }
    let mut hello = false;
    while pargs.contains("--hello") {
        hello = true;
    }
    rad::set_verbose(verbose);
    let force_pkg: Option<String> = pargs.opt_value_from_str(["-f", "--force"]).ok().flatten();
    let build_pkg: Option<String> = pargs.opt_value_from_str(["-b", "--build"]).ok().flatten();
    let pkg_info: Option<String> = pargs.opt_value_from_str(["-P", "--pkg-info"]).ok().flatten();
    let remove_pkg: Option<String> = pargs.opt_value_from_str(["-C", "--clear"]).ok().flatten();
    let old_install_pkg: Option<String> = pargs.opt_value_from_str(["-i", "--install"]).ok().flatten();
    let mut install_pkg: Option<String> = None;

    for arg in pargs.finish() {
    let s = arg.to_string_lossy();

    if s.starts_with('-') {
        eprintln!("[rad] {} unknown option: {}. Try --help", "Error:".red(), s);
        std::process::exit(1);
    }

    if install_pkg.is_none() {
        install_pkg = Some(s.into_owned());
    }
}

    if help {
        println!(
            "{} v{}\n\n  \
            Usage: rad (Argument) (Package)\n\n  \
            Arguments (don't specify to install package):\n    \
                -h, --help              print this menu\n    \
                -V, --version           print rad version\n    \
                -s, --sync              sync package index of current repository\n    \
                -L, --list              list installed packages\n    \
                -I, --info              info about rad on your system\n    \
                -C, --clear (Pkg)       clear rad cache or package files if specified\n    \
                -b, --build Pkg         build package source without installing\n    \
                -f, --force Pkg         force package installation\n    \
                -P, --pkg-info Pkg      info about specific package (also Pkg@Version)\n\n  \
            Options:\n    \
                -l, --local             use path of local toml package (with -i, -f, -b and -P)\n    \
                -v, --verbose           show full build command output instead of a progress bar\n\n  \
            Packages are searched in main repository and overlays\n    \
            Choose a version with <pkg>@<version>, a prefix picks the newest match: rad -i linux@6.18\n    \
            Main repository: {}\n    \
            Overlays: {}",
            "Radian Automated TOML-packages Handler".bold(), version.yellow(), config.repo.url.yellow(), overlays_formatted.yellow()
        );
    } else if info {
        println!("[rad] Info:\nDEPENDENCIES");
        let status = Command::new("which").arg("which").stdout(Stdio::null()).stderr(Stdio::null()).status();
        match status {
            Ok(s) if s.success() => println!("  - which: {}", "found".green()),
            _ => println!("  - which: {}", "not found".red()),
        }   
        for i in deps {
            match is_there(i) {
                Ok(_) => println!("  - {}: {}", i, "found".green()),
                Err(e) => eprintln!("  - {}: {}", i, e.red()),
            }
        }
        println!("CONFIG\n  ARCH\n    - multilib: {}\n  BUILD\n    - cores: {}\n    - ask: {}\n    - bin cache directory: {}\n    - allow unfree: {}\n    - spill directory: {}\n  REPO\n    - url: {}\n    - overlays: {:?}",
            config.arch.multilib, config.build.cores, config.build.ask, config.build.bin_cache_dir, config.build.allow_unfree, config.build.spill_dir, config.repo.url, config.repo.overlays
        );
    } else if ver {
        println!(
            "rad - {}\n  version: {}",
            "Radian Automated TOML-packages Handler".bold(),
            version.yellow()
        );
    } else if sync {
        println!("[rad] Updating package index");
        let mut all_sources = vec![config.repo.url.clone()];
        all_sources.extend(config.repo.overlays.iter().cloned());

        for src in all_sources {
            if src.starts_with("http://") || src.starts_with("https://") {
                match rad::index::refresh_overlay_index(&src) {
                    Ok(_) => println!("[rad] Index updated: {}", src),
                    Err(e) => eprintln!("[rad] {} {} ({})", "Error:".red(), e, src),
                }
            } else {
                println!("[rad] {} is local, nothing to sync", src);
            }
        }
    } else if let Some(ref name) = remove_pkg {
        if let Err(e) = remove_package(&name) {
            eprintln!("[rad] {} {}", "removal error:".red(), e);
        }
    } else if clear {
        if let Some(ref pkg) = install_pkg {
            if let Err(e) = remove_package(pkg) {
                eprintln!("[rad] {} {}", "removal error:".red(), e);
                std::process::exit(1);
            }
        } else {
            println!("[rad] Clearing cache and build remains");
            clear_cache();
        }

    } else if list {
        let db_path = "/var/lib/rad/installed";

        fn collect_packages(dir: &std::path::Path, prefix: &str, list: &mut Vec<String>) {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if let Some(name) = entry.file_name().to_str() {
                        if path.is_dir() {
                            let new_prefix = if prefix.is_empty() { name.to_string() } else { format!("{}/{}", prefix, name) };
                            collect_packages(&path, &new_prefix, list);
                        } else if path.is_file() {
                            let package_name = if prefix.is_empty() { name.to_string() } else { format!("{}/{}", prefix, name) };
                            list.push(package_name);
                        }
                    }
                }
            }
        }

        let mut names: Vec<String> = Vec::new();
        collect_packages(std::path::Path::new(db_path), "", &mut names);
        names.sort();

        if names.is_empty() {
            println!("[rad] no packages installed yet.");
        } else {
            println!("[rad] installed packages:");
            for (i, name) in names.iter().enumerate() {
                println!("{}. {}", i + 1, name);
            }
            println!("[rad] Total packages installed: {}", names.len());
        }
    } else if hello {
        println!("Hei, Comrade");

    } else if let Some(name) = force_pkg {
        let mut processing = HashSet::new();
        run_install(install_package(&name, prefix, true, true, true, local, &mut processing));
    } 
    else if let Some(name) = build_pkg {
        let mut processing = HashSet::new();
        run_install(install_package(&name, prefix, true, true, false, local, &mut processing));
    } else if let Some(name) = pkg_info {
        let mut processing = HashSet::new();
        package_info(&name, local, &mut processing);
    } else if let Some(name) = install_pkg {
        let mut processing = HashSet::new();
        run_install(install_package(&name, prefix, false, true, true, local, &mut processing));
    } else if let Some(name) = old_install_pkg {
        let mut processing = HashSet::new();
        println!("[rad] {} '-i' option does nothing, you could write it just as 'rad {}'", "Warning:".purple(), name);
        run_install(install_package(&name, prefix, false, true, true, local, &mut processing));
    }
    else {
        eprintln!(
            "[rad] {} i don't know what to do, Comrade!",
            "Error:".red()
        );
    }
}
