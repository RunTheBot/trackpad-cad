#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::{io::BufRead, path::PathBuf};
use trackpad_cad::{
    config::{self, Store},
    gesture::{Engine, Sample},
    server::{self, App},
};

#[derive(Parser)]
#[command(
    version,
    about = "Native six-axis trackpad navigation for Onshape, Fusion, Inventor and SolidWorks"
)]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,
    #[arg(long)]
    config_dir: Option<PathBuf>,
    #[arg(long)]
    device: Option<String>,
    #[arg(long)]
    headless: bool,
    /// Start in the system tray; opening the app again shows settings.
    #[arg(long, conflicts_with = "headless")]
    background: bool,
    /// Run without reading any input device (useful for verification).
    #[arg(long)]
    no_capture: bool,
}
#[derive(Subcommand)]
enum Command {
    /// Install the bundled Fusion add-in for the current user.
    InstallFusion {
        /// Override the TrackpadCAD add-in folder.
        #[arg(long)]
        directory: Option<PathBuf>,
    },
    /// Install the bundled Inventor add-in for the current user.
    InstallInventor,
    /// Install the bundled SolidWorks add-in for the current user.
    InstallSolidworks,
    /// Remove the Fusion, Inventor and SolidWorks add-ins installed for the current user. Used by the uninstaller.
    UninstallAddins,
    /// Replay JSONL contact samples without opening input devices or sending camera motion.
    Replay { file: PathBuf },
    /// Render a Rune UI preview using temporary preferences, without capture or a server.
    #[cfg(any(debug_assertions, feature = "ui-tooling"))]
    UiPreview {
        /// PNG path. Omit to inspect the native frame and system glass in a live window.
        output: Option<PathBuf>,
        #[arg(long)]
        tree: Option<PathBuf>,
        #[arg(long, default_value="motion", value_parser=["motion","pan","zoom","roll","connection","desktop","advanced"])]
        page: String,
        #[arg(long, default_value_t=940, value_parser=clap::value_parser!(u32).range(620..=3000))]
        width: u32,
        #[arg(long, default_value_t=680, value_parser=clap::value_parser!(u32).range(620..=3000))]
        height: u32,
    },
}
fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("trackpad_cad=info".parse()?),
        )
        .init();
    let args = Args::parse();
    if let Some(Command::InstallFusion { directory }) = &args.command {
        let path = trackpad_cad::fusion::install(directory.clone())?;
        println!("Installed Fusion add-in: {}", path.display());
        println!(
            "In Fusion, open Utilities > Add-Ins > Scripts and Add-Ins, run TrackpadCAD, and enable Run on Startup."
        );
        return Ok(());
    }
    if let Some(Command::InstallInventor) = &args.command {
        let path = trackpad_cad::inventor::install(None, None, None)?;
        println!("Installed Inventor add-in: {}", path.display());
        println!(
            "Restart Inventor. If it is listed as blocked, open Tools > Add-Ins, clear Block and tick Loaded/Unloaded."
        );
        return Ok(());
    }
    if let Some(Command::InstallSolidworks) = &args.command {
        let target = trackpad_cad::solidworks::Target::current_user()?;
        trackpad_cad::solidworks::install(
            &target,
            &trackpad_cad::solidworks::payload_directory()?,
        )?;
        println!(
            "Installed SolidWorks add-in: {}",
            target.directory.display()
        );
        println!("Keep TrackPad CAD running. It loads the add-in whenever SolidWorks is open.");
        return Ok(());
    }
    if let Some(Command::UninstallAddins) = &args.command {
        // Best effort: an uninstaller must finish even when an add-in is locked or was never installed.
        match trackpad_cad::fusion::uninstall(None) {
            Ok(true) => println!("Removed the Fusion add-in."),
            Ok(false) => {}
            Err(e) => eprintln!("Fusion add-in: {e:#}"),
        }
        match trackpad_cad::inventor::uninstall(None, None) {
            Ok(true) => println!("Removed the Inventor add-in."),
            Ok(false) => {}
            Err(e) => eprintln!("Inventor add-in: {e:#}"),
        }
        match trackpad_cad::solidworks::Target::current_user()
            .and_then(|target| trackpad_cad::solidworks::uninstall(&target))
        {
            Ok(true) => println!("Removed the SolidWorks add-in."),
            Ok(false) => {}
            Err(e) => eprintln!("SolidWorks add-in: {e:#}"),
        }
        if let Some(data) = dirs::data_local_dir() {
            let _ = std::fs::remove_dir_all(data.join("TrackPad CAD").join("fusion"));
        }
        return Ok(());
    }
    #[cfg(any(debug_assertions, feature = "ui-tooling"))]
    if let Some(Command::UiPreview {
        output,
        tree,
        page,
        width,
        height,
    }) = &args.command
    {
        let directory = tempfile::tempdir()?;
        let app = App::new(Store::open(directory.path(), None)?, true);
        let Some(output) = output else {
            return trackpad_cad::desktop::preview(
                app,
                Vec::new(),
                (*width as f32, *height as f32),
            );
        };
        let mut ui_args = vec![
            "--snap".into(),
            output.to_string_lossy().into_owned(),
            "--scene".into(),
            page.clone(),
            "--scale".into(),
            "1".into(),
        ];
        if let Some(tree) = tree {
            ui_args.extend(["--tree".into(), tree.to_string_lossy().into_owned()]);
        }
        return trackpad_cad::desktop::preview(app, ui_args, (*width as f32, *height as f32));
    }
    if let Some(Command::Replay { file }) = args.command {
        let mut engine = Engine::default();
        let file = std::io::BufReader::new(std::fs::File::open(file)?);
        for (index, line) in file.lines().enumerate() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let sample: Sample = serde_json::from_str(&line)
                .with_context(|| format!("Invalid sample on line {}", index + 1))?;
            let ms = sample.ms;
            engine.feed(sample);
            println!("{}", serde_json::to_string(&engine.tick(ms))?);
        }
        return Ok(());
    }
    // Claim before starting capture or binding the bridge. A second launch reopens settings.
    if !args.headless && !rune::single_instance("app.trackpadcad.desktop") {
        return Ok(());
    }
    let directory = args.config_dir.unwrap_or(config::default_directory()?);
    let legacy = dirs::data_local_dir().map(|p| p.join("TrackPad CAD/runtime/TrackPad CAD.json"));
    let mut store = Store::open(&directory, legacy.as_deref())?;
    if let Some(device) = args.device {
        store.settings.linux_device = device;
        store.settings.validate()?;
    }
    let app = App::new(store, args.no_capture);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    if args.headless {
        return runtime.block_on(server::serve(app));
    }
    let service_app = app.clone();
    runtime.spawn(async move {
        if let Err(error) = server::serve(service_app.clone()).await {
            service_app.set_enabled(false);
            *service_app.service_error.lock().unwrap() = Some(format!("{error:#}"));
        }
    });
    let result = trackpad_cad::desktop::run(app.clone(), args.background);
    app.shutdown();
    runtime.shutdown_timeout(std::time::Duration::from_secs(2));
    result
}
