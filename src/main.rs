mod auth;
mod config;
mod mcp;
mod media_keys;
mod models;
mod soloist;
mod spotify;
mod tui;

use anyhow::Result;
use clap::{Parser, Subcommand};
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

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Abre la interfaz interactiva en terminal (acción por defecto)
    Tui,
    /// Configura tu propio Client ID de Spotify e inicia sesión
    Setup,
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

fn main() -> Result<()> {
    let cli = Cli::parse();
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
            Err(_) => anyhow::bail!("El hilo del TUI terminó inesperadamente"),
        };
    }

    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(run_cli_command(client, command))
}

async fn run_cli_command(mut client: SpotifyClient, command: Commands) -> Result<()> {
    match command {
        Commands::Tui => unreachable!(),
        command @ (Commands::Setup | Commands::Login) => {
            if matches!(command, Commands::Setup) {
                client.setup().await?;
            } else {
                client.login().await?;
            }
            let me = client.get_me().await?;
            println!("Conectado como {} ({})", me.name(), me.id);
        }
        Commands::Me => {
            let me = client.get_me().await?;
            println!(
                "{} (id: {}, plan: {})",
                me.name(),
                me.id,
                me.product.as_deref().unwrap_or("desconocido")
            );
        }
        Commands::Playlists => {
            let playlists = client.list_playlists().await?;
            for (i, p) in playlists.iter().enumerate() {
                let vis = if p.public == Some(false) { "privada" } else { "pública" };
                println!(
                    "{:>3}. {} ({} canciones, {})  [{}]",
                    i + 1,
                    p.name,
                    p.total_tracks(),
                    vis,
                    p.id
                );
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
            println!("Playlist creada: {} [{}]", pl.name, pl.id);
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
            println!("Playlist {playlist_id} actualizada.");
        }
        Commands::DeletePlaylist { playlist_id } => {
            client.delete_playlist(&playlist_id).await?;
            println!("Playlist {playlist_id} eliminada de tu biblioteca.");
        }
        Commands::Add { playlist_id, uris } => {
            client.add_tracks_to_playlist(&playlist_id, &uris).await?;
            println!("Añadidas {} canciones a {playlist_id}.", uris.len());
        }
        Commands::Remove { playlist_id, uris } => {
            client
                .remove_tracks_from_playlist(&playlist_id, &uris)
                .await?;
            println!("Quitadas {} canciones de {playlist_id}.", uris.len());
        }
        Commands::Devices => {
            let devices = client.list_devices().await?;
            if devices.is_empty() {
                println!("No hay dispositivos Spotify Connect activos.");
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
                        d.id.as_deref().unwrap_or("sin-id")
                    );
                }
            }
        }
        Commands::Soloist { action } => match action {
            SoloistCmd::Setup { api_key } => {
                // Prompting keeps the key out of the shell history.
                let api_key = match api_key {
                    Some(key) => key,
                    None => config::prompt("Clave API de Soloist: ")?,
                };
                soloist::setup_api_key(&api_key)?;
                println!("✓ Clave API de Soloist guardada.");
            }
            SoloistCmd::Pair => soloist::pair_interactive()?,
            SoloistCmd::Status => soloist::print_status()?,
        },
        Commands::Mcp => mcp::run_mcp_server(client).await?,
    }

    Ok(())
}
