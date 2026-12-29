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
#[command(version, about = "Inspects and exports battle maps, inspects and builds asset packs")]
struct Cli {
    /// Print JSON instead of text
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Inspect and export a map
    #[command(subcommand)]
    Map(MapCommand),
    /// Inspect and build asset packs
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
    /// Draw a level of the map into a PNG, JPEG or WebP file, or a Universal VTT file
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
    /// Build a pack from a folder of raw assets. Its pack.json keeps the id for later builds
    Create(CreatePack),
}

#[derive(clap::Args)]
struct CreatePack {
    /// Folder with textures/ and data/, as for the original
    folder: PathBuf,
    /// The pack file to write; an existing one is replaced
    #[arg(short, long)]
    output: PathBuf,
    /// Name of the pack; by default the one in pack.json
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    version: Option<String>,
    #[arg(long)]
    author: Option<String>,
    #[arg(long)]
    keywords: Option<String>,
    /// Allow other mapping software to read the pack
    #[arg(long)]
    third_party: bool,
    /// Leave out the thumbnails the original shows in its asset lists
    #[arg(long)]
    no_thumbnails: bool,
    /// Own thresholds for recolouring: minimum redness, redness tolerance, minimum saturation
    #[arg(long, value_name = "R,T,S", value_delimiter = ',')]
    color_overrides: Option<Vec<f64>>,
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
        Command::Pack(PackCommand::Create(arguments)) => pack_create(&arguments, cli.json),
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

fn pack_create(arguments: &CreatePack, json: bool) -> Outcome {
    use macdraft_core::pack::{ColorOverrides, PackSource};
    let source = PackSource::scan(&arguments.folder).map_err(|e| e.to_string())?;
    let mut form = source.form.clone();
    let fields = [
        (&mut form.name, &arguments.name),
        (&mut form.version, &arguments.version),
        (&mut form.author, &arguments.author),
        (&mut form.keywords, &arguments.keywords),
    ];
    for (field, given) in fields {
        if let Some(given) = given {
            field.clone_from(given);
        }
    }
    form.allows_third_party |= arguments.third_party;
    if let Some(values) = &arguments.color_overrides {
        let [min_redness, red_tolerance, min_saturation] = values.as_slice() else {
            return Err("--color-overrides needs three numbers".into());
        };
        form.overrides_color = true;
        form.color_overrides = ColorOverrides {
            min_redness: *min_redness,
            min_saturation: *min_saturation,
            red_tolerance: *red_tolerance,
        };
    }
    let request = macdraft_app::PackBuild {
        folder: arguments.folder.clone(),
        form,
        thumbnails: !arguments.no_thumbnails,
        target: arguments.output.clone(),
    };
    // Packs in the same folder as the new one keep their ids.
    let folder = arguments.output.parent().filter(|folder| folder.is_dir());
    let library = folder.map(|folder| Library::scan(&[folder]));
    let is_taken = |id: &str| library.as_ref().is_some_and(|library| library.pack(id).is_some());
    let outcome = macdraft_app::build_pack(&request, is_taken, &mut |_, _, _| true)
        .map_err(|e| e.to_string())?;
    let created = output::CreatedPack::new(outcome, source.notes);
    output::print(json, &created, output::created_pack)?;
    Ok(!created.notes.is_empty())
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
