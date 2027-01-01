#[macro_use]
mod lang;
mod auth;
mod config;
mod mcp;
mod media_keys;
mod models;
mod soloist;
mod spotify;
mod tui;

use anyhow::Result;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use config::resolve_client_id;
use spotify::SpotifyClient;

#[derive(Parser)]
#[command(
    name = "surco",
    version,
    about = "CLI, TUI con portadas y servidor MCP en Rust para tu biblioteca de Spotify"
)]
struct Cli {
    /// Sobrescribe el Client ID de Spotify (por defecto usa SPOTIFY_CLIENT_ID o el guardado con `setup`)
    #[arg(long, global = true)]
    client_id: Option<String>,

    /// Idioma de la interfaz solo para esta ejecución
    #[arg(long, global = true, value_parser = ["es", "en"])]
    lang: Option<String>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Abre la interfaz interactiva en terminal (acción por defecto)
    Tui,
    /// Configura tu propio Client ID de Spotify e inicia sesión
    Setup,
    /// Muestra o cambia el idioma de la interfaz (es, en)
    Language {
        #[arg(value_parser = ["es", "en"])]
        language: Option<String>,
    },
    /// Autoriza tu cuenta de Spotify vía OAuth PKCE en el navegador
    Login,
    /// Muestra el usuario autenticado
    Me,
    /// Lista todas tus playlists
    Playlists,
    /// Lista las canciones de una playlist
    Tracks { playlist_id: String },
    /// Lista tus canciones que te gustan
    Liked {
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Busca canciones en Spotify
    Search {
        query: String,
        #[arg(long, default_value_t = 15)]
        limit: u32,
    },
    /// Crea una nueva playlist
    CreatePlaylist {
        name: String,
        #[arg(short, long, default_value = "")]
        description: String,
        #[arg(long)]
        public: bool,
    },
    /// Edita nombre, descripción o visibilidad de una playlist
    EditPlaylist {
        playlist_id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        public: Option<bool>,
    },
    /// Elimina/deja de seguir una playlist de tu biblioteca
    DeletePlaylist { playlist_id: String },
    /// Añade URIs de canciones (spotify:track:...) a una playlist
    Add {
        playlist_id: String,
        #[arg(required = true)]
        uris: Vec<String>,
    },
    /// Quita URIs de canciones de una playlist
    Remove {
        playlist_id: String,
        #[arg(required = true)]
        uris: Vec<String>,
    },
    /// Lista los dispositivos Spotify Connect disponibles
    Devices,
    /// Configura o empareja el motor oficial Spotify Soloist
    Soloist {
        #[command(subcommand)]
        action: SoloistCmd,
    },
    /// Ejecuta el servidor MCP por stdio (para Antigravity, Claude, etc.)
    Mcp,
}

#[derive(Subcommand)]
enum SoloistCmd {
    /// Guarda tu clave API de Spotify Soloist (si no la indicas, te la pide)
    Setup { api_key: Option<String> },
    /// Empareja Soloist una sola vez vía Spotify Connect
    Pair,
    /// Muestra el estado de instalación y daemon de Soloist
    Status,
}

/// English help for each command, by its path. `cli_help_is_translated` checks none is missing.
const ENGLISH_HELP: &[(&str, &str)] = &[
    ("", "CLI, TUI with cover art and MCP server in Rust for your Spotify library"),
    ("tui", "Opens the interactive terminal interface (default)"),
    ("setup", "Sets up your own Spotify Client ID and logs in"),
    ("language", "Shows or changes the interface language (es, en)"),
    ("login", "Authorizes your Spotify account via OAuth PKCE in the browser"),
    ("me", "Shows the logged-in user"),
    ("playlists", "Lists all your playlists"),
    ("tracks", "Lists the songs in a playlist"),
    ("liked", "Lists your Liked Songs"),
    ("search", "Searches songs on Spotify"),
    ("create-playlist", "Creates a playlist"),
    ("edit-playlist", "Edits a playlist's name, description or visibility"),
    ("delete-playlist", "Deletes/unfollows a playlist in your library"),
    ("add", "Adds song URIs (spotify:track:...) to a playlist"),
    ("remove", "Removes song URIs from a playlist"),
    ("devices", "Lists the available Spotify Connect devices"),
    ("soloist", "Sets up or pairs the official Spotify Soloist engine"),
    ("soloist setup", "Saves your Spotify Soloist API key (asks for it if omitted)"),
    ("soloist pair", "Pairs Soloist once via Spotify Connect"),
    ("soloist status", "Shows whether Soloist is installed and running"),
    ("mcp", "Runs the MCP server over stdio (for Antigravity, Claude, etc.)"),
];

fn cli_command() -> clap::Command {
    fn translate(mut cmd: clap::Command, path: &str) -> clap::Command {
        if let Some((_, help)) = ENGLISH_HELP.iter().find(|(p, _)| *p == path) {
            cmd = cmd.about(*help);
        }
        let names: Vec<String> = cmd.get_subcommands().map(|c| c.get_name().into()).collect();
        for name in names {
            let child = format!("{path} {name}").trim().to_string();
            cmd = cmd.mut_subcommand(name, |c| translate(c, &child));
        }
        cmd
    }
    let cmd = Cli::command();
    if !lang::is_english() {
        return cmd;
    }
    translate(cmd, "")
        .mut_arg("client_id", |a| {
            a.help("Overrides the Spotify Client ID (default: SPOTIFY_CLIENT_ID or the one saved by `setup`)")
        })
        .mut_arg("lang", |a| a.help("Interface language for this run only"))
}

/// `--lang` must be known before clap prints any help or error.
fn lang_flag(args: &[String]) -> Option<&str> {
    let i = args.iter().position(|a| a == "--lang" || a.starts_with("--lang="))?;
    let value = match args[i].strip_prefix("--lang=") {
        Some(v) => v,
        None => args.get(i + 1)?,
    };
    // Clap reports invalid values itself.
    lang::Lang::parse(value).ok().map(|_| value)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args_os()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    lang::set(lang::resolve(lang_flag(&args))?);
    let cli = Cli::from_arg_matches(&cli_command().get_matches())?;
    if let Some(Commands::Language { language }) = &cli.command {
        if let Some(code) = language {
            lang::save(lang::Lang::parse(code)?)?;
        }
        println!("{}", t!("Idioma: español (es)", "Language: English (en)"));
        return Ok(());
    }
    let client_id = resolve_client_id(cli.client_id.as_deref())?;
    let client = SpotifyClient::new(client_id)?;
    let command = cli.command.unwrap_or(Commands::Tui);

    if matches!(command, Commands::Tui) {
        // On macOS, MPRemoteCommandCenter (F7/F8/F9 & Control Center) must run on the main thread's CFRunLoop.
        let (update_tx, update_rx) = std::sync::mpsc::channel();
        let (action_tx, action_rx) = tokio::sync::mpsc::unbounded_channel();

        let update_tx_cleanup = update_tx.clone();
        let tui_handle = std::thread::spawn(move || -> Result<()> {
            let rt = tokio::runtime::Runtime::new()?;
            let res = rt.block_on(tui::run_tui_with_media(
                client,
                Some(update_tx),
                Some(action_rx),
            ));
            let _ = update_tx_cleanup.send(media_keys::MediaUpdate::Shutdown);
            res
        });

        media_keys::run_media_loop(update_rx, move |act| {
            let _ = action_tx.send(act);
        });

        return match tui_handle.join() {
            Ok(r) => r,
            Err(_) => anyhow::bail!("{}", tf!("El hilo del TUI terminó inesperadamente", "The TUI thread ended unexpectedly")),
        };
    }

    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(run_cli_command(client, command))
}

async fn run_cli_command(mut client: SpotifyClient, command: Commands) -> Result<()> {
    match command {
        Commands::Tui | Commands::Language { .. } => unreachable!(),
        command @ (Commands::Setup | Commands::Login) => {
            if matches!(command, Commands::Setup) {
                client.setup().await?;
            } else {
                client.login().await?;
            }
            let me = client.get_me().await?;
            println!("{}", tf!("Conectado como {} ({})", "Connected as {} ({})", me.name(), me.id));
        }
        Commands::Me => {
            let me = client.get_me().await?;
            println!(
                "{} (id: {}, plan: {})",
                me.name(),
                me.id,
                me.product.as_deref().unwrap_or(t!("desconocido", "unknown"))
            );
        }
        Commands::Playlists => {
            let playlists = client.list_playlists().await?;
            for (i, p) in playlists.iter().enumerate() {
                let vis = if p.public == Some(false) { t!("privada", "private") } else { t!("pública", "public") };
                println!(
                    "{}", tf!("{:>3}. {} ({} canciones, {})  [{}]", "{:>3}. {} ({} songs, {})  [{}]",
                    i + 1,
                    p.name,
                    p.total_tracks(),
                    vis,
                    p.id
                ));
            }
        }
        Commands::Tracks { playlist_id } => {
            let tracks = client.get_playlist_tracks(&playlist_id).await?;
            for (i, t) in tracks.iter().enumerate() {
                println!(
                    "{:>3}. {} — {} [{}] ({})  {}",
                    i + 1,
                    t.name,
                    t.artists_str(),
                    t.album_name(),
                    t.duration_str(),
                    t.uri
                );
            }
        }
        Commands::Liked { limit } => {
            let tracks = client.list_liked_tracks(limit).await?;
            for (i, t) in tracks.iter().enumerate() {
                println!(
                    "{:>3}. {} — {} [{}] ({})  {}",
                    i + 1,
                    t.name,
                    t.artists_str(),
                    t.album_name(),
                    t.duration_str(),
                    t.uri
                );
            }
        }
        Commands::Search { query, limit } => {
            let tracks = client
                .search_tracks_paginated(&query, limit as usize)
                .await?;
            for (i, t) in tracks.iter().enumerate() {
                println!(
                    "{:>2}. {} — {} [{}] ({})  {}",
                    i + 1,
                    t.name,
                    t.artists_str(),
                    t.album_name(),
                    t.duration_str(),
                    t.uri
                );
            }
        }
        Commands::CreatePlaylist {
            name,
            description,
            public,
        } => {
            let pl = client.create_playlist(&name, &description, public).await?;
            println!("{}", tf!("Playlist creada: {} [{}]", "Playlist created: {} [{}]", pl.name, pl.id));
        }
        Commands::EditPlaylist {
            playlist_id,
            name,
            description,
            public,
        } => {
            client
                .update_playlist(
                    &playlist_id,
                    name.as_deref(),
                    description.as_deref(),
                    public,
                )
                .await?;
            println!("{}", tf!("Playlist {playlist_id} actualizada.", "Playlist {playlist_id} updated."));
        }
        Commands::DeletePlaylist { playlist_id } => {
            client.delete_playlist(&playlist_id).await?;
            println!("{}", tf!("Playlist {playlist_id} eliminada de tu biblioteca.", "Playlist {playlist_id} removed from your library."));
        }
        Commands::Add { playlist_id, uris } => {
            client.add_tracks_to_playlist(&playlist_id, &uris).await?;
            println!("{}", tf!("Añadidas {} canciones a {playlist_id}.", "Added {} songs to {playlist_id}.", uris.len()));
        }
        Commands::Remove { playlist_id, uris } => {
            client
                .remove_tracks_from_playlist(&playlist_id, &uris)
                .await?;
            println!("{}", tf!("Quitadas {} canciones de {playlist_id}.", "Removed {} songs from {playlist_id}.", uris.len()));
        }
        Commands::Devices => {
            let devices = client.list_devices().await?;
            if devices.is_empty() {
                println!("{}", tf!("No hay dispositivos Spotify Connect activos.", "There are no active Spotify Connect devices."));
            } else {
                for d in devices {
                    let active = if d.is_active { "●" } else { " " };
                    let vol = d
                        .volume_percent
                        .map(|v| format!("{v}%"))
                        .unwrap_or_else(|| "—".into());
                    println!(
                        "{active} {} ({}) · vol {}  [{}]",
                        d.name,
                        d.device_type,
                        vol,
                        d.id.as_deref().unwrap_or(t!("sin-id", "no-id"))
                    );
                }
            }
        }
        Commands::Soloist { action } => match action {
            SoloistCmd::Setup { api_key } => {
                // Prompting keeps the key out of the shell history.
                let api_key = match api_key {
                    Some(key) => key,
                    None => config::prompt(t!("Clave API de Soloist: ", "Soloist API key: "))?,
                };
                soloist::setup_api_key(&api_key)?;
                println!("{}", tf!("✓ Clave API de Soloist guardada.", "✓ Soloist API key saved."));
            }
            SoloistCmd::Pair => soloist::pair_interactive()?,
            SoloistCmd::Status => soloist::print_status()?,
        },
        Commands::Mcp => mcp::run_mcp_server(client).await?,
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn abouts(cmd: &clap::Command, path: &str, out: &mut Vec<(String, String)>) {
        out.push((path.into(), cmd.get_about().map(|a| a.to_string()).unwrap_or_default()));
        for c in cmd.get_subcommands() {
            abouts(c, format!("{path} {}", c.get_name()).trim(), out);
        }
    }

    #[test]
    fn cli_help_is_translated() {
        let (mut es, mut en) = (Vec::new(), Vec::new());
        abouts(&cli_command(), "", &mut es);
        lang::set(lang::Lang::En);
        abouts(&cli_command(), "", &mut en);
        for ((path, es), (_, en)) in es.iter().zip(&en) {
            assert!(!es.is_empty() && es != en, "sin traducir: {path}");
        }
        assert_eq!(es.len(), ENGLISH_HELP.len());
        cli_command().debug_assert();
    }

    #[test]
    fn lang_flag_is_found_in_any_form() {
        let args = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        assert_eq!(lang_flag(&args("surco me --lang en")), Some("en"));
        assert_eq!(lang_flag(&args("surco --lang=es me")), Some("es"));
        assert_eq!(lang_flag(&args("surco --lang fr")), None);
        assert_eq!(lang_flag(&args("surco me --lang")), None);
    }
}
