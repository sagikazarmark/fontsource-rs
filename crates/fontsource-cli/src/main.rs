use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Args, CommandFactory, Parser, Subcommand};
use fontsource::{
    Client, Font, Format, Project,
    project::{Layout, Mode, Output},
};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
    /// Override the Fontsource API origin.
    #[arg(long, global = true)]
    base_url: Option<String>,
    /// Root of a jsDelivr-compatible npm mirror for licenses.
    #[arg(long, global = true)]
    npm_base_url: Option<String>,
    /// Override the platform font cache.
    #[arg(long, global = true)]
    cache_dir: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Command {
    /// Search by family name or ID, optionally filtering the catalog.
    Search {
        query: Option<String>,
        #[command(flatten)]
        filters: Filters,
        /// Only include variable font families.
        #[arg(long)]
        variable: bool,
        /// Print complete matching catalog entries as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show details and available variants for one family.
    Info {
        id: String,
        /// Include all catalog data, including source URLs.
        #[arg(long)]
        json: bool,
    },
    /// Download font files for a single family without creating a lockfile.
    Download {
        #[command(flatten)]
        selection: Selection,
        #[command(flatten)]
        output: OutputArgs,
    },
    /// Append a selection to the manifest, creating it if needed.
    Add {
        #[command(flatten)]
        project: ManifestArgs,
        #[command(flatten)]
        selection: Selection,
        /// Skip the catalog check and validate locally only.
        #[arg(long)]
        offline: bool,
    },
    /// Remove all selections for a family from the manifest.
    Remove {
        #[command(flatten)]
        project: ManifestArgs,
        id: String,
    },
    /// Compare locked versions with promoted Fontsource packages.
    Outdated(ManifestArgs),
    /// Refresh the cache and lockfile, optionally for just one family.
    Update {
        #[command(flatten)]
        project: ManifestArgs,
        family: Option<String>,
    },
    /// Check Unicode coverage of local font files.
    Coverage(Coverage),
    /// Copy the selected fonts and create or reuse the project lockfile.
    Sync {
        #[command(flatten)]
        options: Options,
        #[command(flatten)]
        output: OutputArgs,
    },
    /// Print resolved families, variants and local cache paths as JSON.
    Metadata(Options),
    /// Inspect or clear the local cache.
    #[command(subcommand)]
    Cache(Cache),
    /// Write a shell completion script to stdout.
    Completions { shell: clap_complete::Shell },
}

#[derive(Subcommand)]
enum Cache {
    /// Show the absolute cache directory.
    Dir,
    /// Remove cached fonts, licenses and indices.
    Clean,
}

#[derive(Args)]
struct ManifestArgs {
    /// The lockfile uses the same path with a .lock extension.
    #[arg(short, long, default_value = "fontsource.toml")]
    manifest: PathBuf,
}

impl ManifestArgs {
    fn load(self) -> Result<Project> {
        Project::load(self.manifest)
    }
}

#[derive(Args)]
struct Options {
    #[command(flatten)]
    project: ManifestArgs,
    /// Require a matching lockfile, without modifying it.
    #[arg(long, conflicts_with = "update")]
    locked: bool,
    /// Use only local files and the cache. Implies --locked.
    #[arg(long, conflicts_with = "update")]
    offline: bool,
    /// Resolve promoted versions again.
    #[arg(long)]
    update: bool,
}

impl Options {
    fn load(self) -> Result<Project> {
        let mode = if self.update {
            Mode::Update
        } else if self.locked || self.offline {
            Mode::Locked
        } else {
            Mode::Normal
        };
        Ok(self.project.load()?.with_mode(mode))
    }
}

#[derive(Args)]
#[command(next_help_heading = "Output")]
struct OutputArgs {
    /// Output directory, relative to the working directory.
    #[arg(short = 'o', long = "output", alias = "export-dir")]
    dir: Option<PathBuf>,
    /// Group font files by family or keep them in one directory.
    #[arg(long, value_parser = ["flat", "family"])]
    layout: Option<String>,
}

impl OutputArgs {
    fn apply(self, output: &mut Output) {
        if let Some(dir) = self.dir {
            output.dir = dir;
        }
        if let Some(layout) = self.layout {
            output.layout = if layout == "family" {
                Layout::Family
            } else {
                Layout::Flat
            };
        }
    }
}

#[derive(Args)]
struct Coverage {
    #[command(flatten)]
    project: ManifestArgs,
    /// Restrict the check to one family ID instead of the full fallback set.
    #[arg(long)]
    family: Option<String>,
    /// Check the printable characters in this string.
    #[arg(long, group = "input")]
    text: Option<String>,
    /// Read the text to check from a UTF-8 file.
    #[arg(long, group = "input")]
    file: Option<PathBuf>,
    /// Check a language alphabet (including uppercase letters).
    #[arg(long, group = "input", value_parser = ["hu", "en"])]
    language: Option<String>,
    #[command(flatten)]
    output: OutputArgs,
}

impl Coverage {
    fn run(self) -> Result<()> {
        let mut project = self.project.load()?;
        self.output.apply(&mut project.manifest.output);
        let text = if let Some(path) = self.file {
            std::fs::read_to_string(path)?
        } else if let Some(lang) = self.language {
            let mut letters = String::from("abcdefghijklmnopqrstuvwxyz");
            if lang == "hu" {
                letters.push_str("áéíóöőúüű");
            }
            letters.clone() + &letters.to_uppercase()
        } else {
            self.text
                .or_else(|| project.manifest.coverage.take())
                .context("provide --text, --file, --language, or coverage in the manifest")?
        };
        let report = project.coverage(&text, self.family.as_deref())?;
        println!(
            "Covered {} distinct characters across {} files",
            report.characters, report.files
        );
        Ok(())
    }
}

#[derive(Args)]
struct Selection {
    id: String,
    #[command(flatten)]
    filters: Filters,
    /// Exact x.y.z package version.
    #[arg(long)]
    version: Option<String>,
    /// Variable font axis key, e.g. wght.
    #[arg(long, conflicts_with = "weights")]
    axis: Option<String>,
    #[arg(long, default_value = "woff2", value_parser = ["woff2", "woff", "ttf"])]
    format: String,
}

impl Selection {
    fn font(self) -> Font {
        let mut font = Font {
            version: self.version,
            axis: self.axis,
            weights: self.filters.weights,
            format: match self.format.as_str() {
                "woff" => Format::Woff,
                "ttf" => Format::Ttf,
                _ => Format::Woff2,
            },
            ..Font::new(self.id)
        };
        if !self.filters.styles.is_empty() {
            font.styles = self.filters.styles;
        }
        if !self.filters.subsets.is_empty() {
            font.subsets = self.filters.subsets;
        }
        font
    }
}

#[derive(Args)]
struct Filters {
    #[arg(long, value_delimiter = ',')]
    subsets: Vec<String>,
    #[arg(long, value_delimiter = ',')]
    styles: Vec<String>,
    #[arg(long, value_delimiter = ',')]
    weights: Vec<u16>,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let mut builder = Client::builder();
    if let Some(url) = cli.base_url {
        builder = builder.base_url(url);
    }
    if let Some(url) = cli.npm_base_url {
        builder = builder.npm_base_url(url);
    }
    if let Some(dir) = cli.cache_dir {
        builder = builder.cache_dir(Some(dir));
    }
    let offline = matches!(&cli.command, Command::Sync { options, .. } | Command::Metadata(options) if options.offline);
    let client = builder.offline(offline).build()?;
    match cli.command {
        Command::Completions { shell } => {
            clap_complete::generate(
                shell,
                &mut Cli::command(),
                "fontsource",
                &mut std::io::stdout(),
            );
        }
        Command::Cache(Cache::Dir) => {
            let dir = client
                .cache_dir()
                .context("cache unavailable; specify --cache-dir")?;
            println!("{}", std::path::absolute(dir)?.display());
        }
        Command::Cache(Cache::Clean) => println!("Removed {} cache files", client.clean_cache()?),
        Command::Info { id, json } => {
            let font = client
                .get_font(&id)
                .await
                .with_context(|| format!("looking up '{id}'"))?;
            if json {
                println!("{}", serde_json::to_string_pretty(&font)?);
            } else {
                println!(
                    "{}\n  ID:        {}\n  Category:  {}\n  License:   {}\n  Variable:  {}\n  Weights:   {}\n  Styles:    {}\n  Subsets:   {}",
                    font.family,
                    font.id,
                    font.category,
                    font.license,
                    if font.variable { "yes" } else { "no" },
                    font.weights
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", "),
                    font.styles.join(", "),
                    font.subsets.join(", ")
                );
            }
        }
        Command::Search {
            query,
            filters,
            variable,
            json,
        } => {
            let mut list = client
                .list_fonts()
                .subsets(filters.subsets)
                .weights(filters.weights)
                .styles(filters.styles);
            if variable {
                list = list.variable(true);
            }
            let query = query.unwrap_or_default().to_lowercase();
            let mut fonts = list.send().await?;
            fonts.retain(|f| f.id.contains(&query) || f.family.to_lowercase().contains(&query));
            if json {
                println!("{}", serde_json::to_string_pretty(&fonts)?);
            } else {
                for f in fonts {
                    let kind = if f.variable { "variable" } else { "static" };
                    println!(
                        "{}\t{}\t{kind}\t{:?}\t{}",
                        f.id, f.family, f.weights, f.license
                    );
                }
            }
        }
        Command::Download { selection, output } => {
            let mut target = Output::default();
            output.apply(&mut target);
            for path in target.download(&client, &selection.font()).await? {
                println!("{}", path.display());
            }
        }
        Command::Add {
            project,
            selection,
            offline,
        } => {
            let font = selection.font();
            if !offline {
                client
                    .validate_selection(&font)
                    .await
                    .with_context(|| format!("checking '{}'", font.id))?;
            }
            Project::add(project.manifest, font)?;
        }
        Command::Remove { project, id } => Project::remove(project.manifest, &id)?,
        Command::Outdated(project) => {
            for entry in project.load()?.outdated(&client).await? {
                let kind = if entry.variable { "variable" } else { "static" };
                let pinned = if entry.pinned { " (pinned)" } else { "" };
                println!(
                    "{}\t{kind}\t{} -> {}{pinned}",
                    entry.id,
                    entry.version,
                    entry.latest.as_deref().unwrap_or("unavailable")
                );
            }
        }
        Command::Update { project, family } => {
            project.load()?.update(&client, family.as_deref()).await?
        }
        Command::Coverage(options) => options.run()?,
        Command::Sync { options, output } => {
            let mut project = options.load()?;
            output.apply(&mut project.manifest.output);
            for path in project.sync(&client).await? {
                println!("{}", path.display());
            }
        }
        Command::Metadata(options) => println!(
            "{}",
            serde_json::to_string_pretty(&options.load()?.metadata(&client).await?)?
        ),
    }
    Ok(())
}
