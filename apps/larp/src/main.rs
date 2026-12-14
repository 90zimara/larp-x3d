//! `larp`: the command-line front end.
//!
//! Every command reads the user's own files and writes only to stdout or to
//! the user's cache directory (outside the repository).

mod advisor;
mod agility;
mod census;
mod copyback;
mod fov;
mod graphics_menu;
mod hair;
mod heap_events;
mod hooks;
mod host_name;
// The icon is made by build.rs; here only for its tests.
#[cfg(test)]
mod icon;
mod inspect;
#[cfg(test)]
#[path = "../../../crates/larp-gpu/src/overlay/logo.rs"]
mod logo;
mod mips;
mod mods;
mod pieces;
mod precompile;
mod run;
mod shader;
mod subrender;
mod temporal_scale;
mod tintfix;
mod translate;
mod weather;
mod weather_pick;
mod ziplogs;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};

#[derive(Parser)]
#[command(
    name = "larp",
    version,
    about = "Run an Xbox Series title natively on Windows"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Summarise one PE image: headers, sections, imports, TLS, build id.
    Inspect {
        file: PathBuf,
        /// List every imported function.
        #[arg(long)]
        imports: bool,
        /// List every exported function.
        #[arg(long)]
        exports: bool,
    },
    /// Aggregate the imports of every PE image under the given paths and
    /// show which ones our runtime covers. Defaults to the game directory
    /// (`LARP_GAME_DIR`).
    Census {
        paths: Vec<PathBuf>,
        /// Do not count host pass-through as covered.
        #[arg(long)]
        strict: bool,
        /// List every missing `dll!function`, most used first.
        #[arg(long)]
        missing: bool,
    },
    /// List the `dll!export` pairs an import library describes.
    LibExports {
        lib: PathBuf,
        /// List every export, not just per-DLL counts.
        #[arg(long)]
        list: bool,
    },
    /// Find shader containers in files or directories (also inside engine
    /// archives, if uncompressed) and report their layout.
    ShaderInfo {
        paths: Vec<PathBuf>,
        /// Print one line per container found.
        #[arg(long)]
        verbose: bool,
        /// Also list the decoded native instructions (implies --verbose).
        #[arg(long)]
        disasm: bool,
    },
    /// Run every shader found (containers, SGD5 files) through the
    /// translator and report what it cannot handle yet.
    Translate {
        paths: Vec<PathBuf>,
        /// Check emitted DXIL with dxil.dll's validator (`LARP_DXIL`,
        /// else the newest Windows SDK's).
        #[arg(long)]
        validate: bool,
        /// Also create a host D3D12 pipeline for each emitted shader.
        #[arg(long)]
        pipelines: bool,
        /// Print one line per program and outcome.
        #[arg(long)]
        list: bool,
        /// Worker threads (default: every logical core).
        #[arg(long)]
        jobs: Option<usize>,
        /// Translate as the layer's retry after a host refusal does
        /// (`larp_shader::emit::translate_conservative`; with
        /// `LARP_HOST_MIN_WAVE` and `LARP_HOST_MAX_WAVE` for the host's waves).
        #[arg(long)]
        conservative: bool,
    },
    /// Prepare, map and bind a title executable; with --execute, run it.
    Run {
        exe: PathBuf,
        /// What unimplemented imports do when called.
        #[arg(long, value_enum, default_value_t = Unimplemented::Trap)]
        unimplemented: Unimplemented,
        /// Disable host pass-through (everything must be implemented by us).
        #[arg(long)]
        strict: bool,
        /// Actually start the title. Without it, stop after binding.
        #[arg(long)]
        execute: bool,
        /// The console model the title sees (device type, memory).
        #[arg(long, value_enum, default_value_t = Console::SeriesX)]
        console: Console,
        /// The title's budget for streamed memory (texture levels and
        /// geometry) in MB, in place of the one it sets for the console it
        /// sees: for a card with less memory than that console. Lower
        /// only; the title drops levels to fit.
        #[arg(long, value_name = "MB")]
        stream_budget: Option<u64>,
        /// The budget of the card's memory the layer goes by, in MB, in
        /// place of the system's where it is lower: for a card other
        /// programs share, or to run as a smaller card.
        #[arg(long, value_name = "MB")]
        card_budget: Option<u64>,
        /// Arguments for the title, after `--` (it reads the whole command
        /// line; a title that relaunches itself passes some).
        #[arg(last = true)]
        title_args: Vec<String>,
    },
    /// Show the paths the environment gives (`LARP_GAME_DIR`,
    /// `LARP_CACHE_DIR`, `LARP_DATA_DIR`) and check them.
    Config,
    /// Put NVIDIA's shader heap setting into this program's driver profile
    /// (`larp-gpu` `nvprofile.rs`). Exit code 0 set, 1 failed, 2 needs
    /// administrator rights, 3 nothing to do here.
    Nvprofile,
    /// Turn Windows Developer Mode on (`larp-gpu` `background.rs`): without
    /// it the D3D12 runtime will not switch the driver's background shader
    /// work off. Exit code 0 on, 1 failed, 2 needs administrator rights.
    WindowsDevMode,
    /// Put the newest logs, the game's settings.ini and crash notes and the
    /// launcher's settings into one .zip for a bug report, the Windows user
    /// name taken out of every path (`ziplogs.rs`).
    ZipLogs,
    /// List the connected controllers and exit: a line for SDL3.dll (`sdl ...`
    /// or `sdl missing ...`), then `pad <type> <source> <name>` for each pad.
    /// The launcher's Controls page runs it; no game, no GPU.
    Pads {
        /// Then rumble each pad (heavy, then light) and show the game's light
        /// bar colours on a PlayStation pad, saying each step.
        #[arg(long)]
        test: bool,
    },
    /// Delete what no run will use again from the cache folder
    /// (`LARP_CACHE_DIR`): shader sets of other translators and switch
    /// combinations, pipeline folders of other drivers, old pipelines and
    /// temporary files, by the rule a run's start uses (`larp_pipeline::prune`,
    /// `LARP_CACHE_MAX_GB`). Prints one line. The launcher's Clean old cache.
    CleanCache {
        /// Only say what would be deleted (as `LARP_CACHE_PRUNE=dry`).
        #[arg(long)]
        dry: bool,
    },
    /// Make the game's pipelines before play, outside the game: translate
    /// the shaders in the given files (the game's shaders.rpf, its exe and
    /// DLLs) and create every pipeline earlier runs listed, on every
    /// processor, into the caches the game loads (`LARP_CACHE_DIR`). Run it
    /// with the game's `LARP_*` switches; resumable.
    Precompile {
        /// Files or folders to translate the shaders of (none: only the listed pipelines).
        paths: Vec<PathBuf>,
        /// Only the pipelines runs drew with, and the compute pipelines.
        #[arg(long)]
        used_only: bool,
        /// Return at once when nothing changed since the last precompile.
        #[arg(long)]
        if_needed: bool,
        /// Threads (default: every logical processor).
        #[arg(long)]
        jobs: Option<usize>,
        /// Progress as lines on stdout (`progress <done>/<total> <phase> <seconds left>`), for the launcher.
        #[arg(long)]
        progress: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Unimplemented {
    Trap,
    Zero,
}

#[derive(Clone, Copy, ValueEnum)]
enum Console {
    SeriesX,
    SeriesS,
}

fn main() -> Result<()> {
    agility::choose();
    larp_core::logging::init();
    // SAFETY: no other thread runs yet.
    unsafe { larp_core::sense::scrub_env() };
    // SAFETY: no other thread runs yet.
    unsafe { larp_core::sense::fork_defaults() };
    larp_core::sense::say_dev();
    larp_core::sense::say_renamed();
    larp_tracy::thread_name("larp-main");
    larp_tracy::wait_for_profiler();
    let cli = Cli::parse();
    match cli.command {
        Command::Inspect {
            file,
            imports,
            exports,
        } => inspect::run(&file, imports, exports),
        Command::Census {
            paths,
            strict,
            missing,
        } => census::run(paths, strict, missing),
        Command::LibExports { lib, list } => inspect::lib_exports(&lib, list),
        Command::ShaderInfo {
            paths,
            verbose,
            disasm,
        } => shader::run(paths, verbose || disasm, disasm),
        Command::Translate {
            paths,
            validate,
            pipelines,
            list,
            jobs,
            conservative,
        } => {
            // `LARP_VIEW_LIMIT=<null slot>`: translate as on a host whose view heap is capped
            // there, with the end of the title's slots that follows from it.
            if let Some(n) = std::env::var("LARP_VIEW_LIMIT").ok().and_then(|v| v.parse().ok()) {
                larp_hle::translate_as_host(n);
            }
            translate::run(paths, validate, pipelines, list, jobs, conservative)
        }
        Command::Run {
            exe,
            unimplemented,
            strict,
            execute,
            console,
            stream_budget,
            card_budget,
            title_args,
        } => {
            let stream_budget = larp_core::sense::budget_mb("--stream-budget", stream_budget);
            let card_budget = larp_core::sense::budget_mb("--card-budget", card_budget);
            if execute {
                // Before anything that can pull a mod in (`host_name::apply`); MFG Unlocker
                // before the D3D12 device, NGX and Streamline are set up in `run`.
                let host = host_name::apply();
                mods::load_all(host);
            }
            run::run(&exe, unimplemented, strict, execute, console, stream_budget, card_budget, &title_args)
        }
        Command::Config => show_config(),
        Command::Nvprofile => std::process::exit(larp_hle::nvprofile::command()),
        Command::WindowsDevMode => std::process::exit(larp_hle::background::command()),
        Command::ZipLogs => ziplogs::run(),
        Command::Pads { test } => {
            if test {
                println!("testing your controller: rumble then light bar colours");
            }
            larp_hle::modules::gameinput::list_pads(test, &mut |line| println!("{line}"));
            Ok(())
        }
        Command::CleanCache { dry } => {
            let cfg = larp_core::Config::load()?;
            larp_core::ensure_outside_repo(&cfg.cache_dir)?;
            let dry = dry || larp_pipeline::prune::Mode::from_env() == larp_pipeline::prune::Mode::Dry;
            let options = larp_pipeline::prune::Options {
                dry,
                max_bytes: larp_pipeline::prune::max_bytes_from_env(),
                current: Vec::new(),
                now: std::time::SystemTime::now(),
            };
            println!("{}", larp_pipeline::prune::prune(&cfg.cache_dir, &options).line());
            Ok(())
        }
        Command::Precompile { paths, used_only, if_needed, jobs, progress } => precompile::run(paths, used_only, if_needed, jobs, progress),
    }
}

fn show_config() -> Result<()> {
    let cfg = larp_core::Config::load()?;
    let game = match &cfg.game_dir {
        Some(p) if p.exists() => format!("{}", p.display()),
        Some(p) => format!("{}  (does not exist)", p.display()),
        None => "(not set)".to_owned(),
    };
    println!("game_dir    : {game}");
    println!("cache_dir   : {}", cfg.cache_dir.display());
    println!("data_dir    : {}", cfg.data_dir.display());
    for p in cfg.game_dir.iter().chain([&cfg.cache_dir, &cfg.data_dir]) {
        if let Err(e) = larp_core::ensure_outside_repo(p) {
            println!("POLICY VIOLATION: {e}");
        }
    }
    Ok(())
}

/// Paths given on the command line, or the game directory (`LARP_GAME_DIR`).
pub(crate) fn default_paths(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    if !paths.is_empty() {
        return Ok(paths);
    }
    let game = larp_core::Config::load()?.game_dir;
    anyhow::ensure!(game.is_some(), "no paths given and LARP_GAME_DIR is not set");
    Ok(game.into_iter().collect())
}

#[cfg(test)]
mod pads_tests {
    use super::{Cli, Command};
    use clap::Parser;

    #[test]
    fn pads_takes_test() {
        assert!(matches!(Cli::try_parse_from(["larp", "pads"]).unwrap().command, Command::Pads { test: false }));
        assert!(matches!(Cli::try_parse_from(["larp", "pads", "--test"]).unwrap().command, Command::Pads { test: true }));
        assert!(Cli::try_parse_from(["larp", "pads", "--rumble"]).is_err());
    }
}
