//! Command line tool to inspect maps and packs (REQ-012).

mod export;
mod measure;
mod output;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use macdraft_core::library::Library;
use macdraft_core::map::MapFile;
use macdraft_core::pack::Pack;
use macdraft_core::report;

#[derive(Parser)]
#[command(version, about = "Inspects battle maps and asset packs")]
struct Cli {
    /// Print JSON instead of text
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Inspect a map
    #[command(subcommand)]
    Map(MapCommand),
    /// Inspect asset packs
    #[command(subcommand)]
    Pack(PackCommand),
}

#[derive(Subcommand)]
enum MapCommand {
    /// Show levels, elements, used packs and problems
    Info {
        map: PathBuf,
        /// Folder with packs, to find missing textures. Can be given more than once
        #[arg(long = "packs", value_name = "FOLDER")]
        packs: Vec<PathBuf>,
    },
    /// Draw a level of the map into a PNG or WebP file
    Export(export::Arguments),
    /// Measure how long opening, moving and zooming take
    Measure(measure::Arguments),
    /// Check that the map would be written back unchanged. The file is not modified
    Check { map: PathBuf },
}

#[derive(Subcommand)]
enum PackCommand {
    /// Show the description and contents of a pack
    Info { pack: PathBuf },
    /// List all packs in a folder and its subfolders
    List { folder: PathBuf },
}

/// `Ok(true)` means that problems were found.
type Outcome = Result<bool, String>;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let outcome = match cli.command {
        Command::Map(MapCommand::Info { map, packs }) => map_info(&map, &packs, cli.json),
        Command::Map(MapCommand::Export(arguments)) => export::run(&arguments, cli.json),
        Command::Map(MapCommand::Measure(arguments)) => measure::run(&arguments, cli.json),
        Command::Map(MapCommand::Check { map }) => map_check(&map, cli.json),
        Command::Pack(PackCommand::Info { pack }) => pack_info(&pack, cli.json),
        Command::Pack(PackCommand::List { folder }) => pack_list(&folder, cli.json),
    };
    match outcome {
        Ok(false) => ExitCode::SUCCESS,
        Ok(true) => ExitCode::from(1),
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(2)
        }
    }
}

fn map_info(file: &Path, packs: &[PathBuf], json: bool) -> Outcome {
    let map = MapFile::open(file).map_err(|e| e.to_string())?;
    let library = (!packs.is_empty()).then(|| Library::scan(packs));
    for line in library.iter().flat_map(output::library_problems) {
        eprintln!("warning: {line}");
    }
    let report = report::describe(&map, library.as_ref());
    output::print(json, &report, output::map_info)?;
    Ok(!report.issues.is_empty() || report.missing.is_some_and(|m| !m.is_empty()))
}

fn map_check(file: &Path, json: bool) -> Outcome {
    let bytes = std::fs::read(file).map_err(|e| format!("the file cannot be read: {e}"))?;
    let map = MapFile::from_bytes(&bytes).map_err(|e| e.to_string())?;
    let check = output::Check::new(&bytes, &map);
    output::print(json, &check, output::map_check)?;
    Ok(!check.identical)
}

fn pack_info(file: &Path, json: bool) -> Outcome {
    let pack = Pack::open(file).map_err(|e| e.to_string())?;
    let info = output::PackInfo::new(&pack);
    output::print(json, &info, output::pack_info)?;
    Ok(!info.problems.is_empty())
}

fn pack_list(folder: &Path, json: bool) -> Outcome {
    if !folder.is_dir() {
        return Err(format!("{} is not a folder", folder.display()));
    }
    let library = Library::scan(&[folder]);
    let list = output::PackList::new(&library);
    output::print(json, &list, output::pack_list)?;
    Ok(!list.problems.is_empty())
}
