use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

pub const DASHBOARD_URL: &str = "https://developer.spotify.com/dashboard";
pub const REDIRECT_URI: &str = "http://127.0.0.1:8888/callback";
pub const CALLBACK_ADDR: &str = "127.0.0.1:8888";

pub const SCOPES: &str = concat!(
    "playlist-read-private ",
    "playlist-read-collaborative ",
    "playlist-modify-private ",
    "playlist-modify-public ",
    "user-library-read ",
    "user-library-modify ",
    "user-read-private ",
    "user-read-playback-state ",
    "user-modify-playback-state ",
    "user-read-currently-playing ",
    "user-top-read ",
    "user-read-recently-played"
);

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppConfig {
    pub client_id: Option<String>,
    /// Interface language: "es" or "en".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

pub fn load_config() -> Result<AppConfig> {
    let path = config_path()?;
    if !path.exists() {
        return Ok(AppConfig::default());
    }
    serde_json::from_str(&fs::read_to_string(&path)?)
        .with_context(|| tf!("Configuración no válida en {}", "Invalid configuration in {}", path.display()))
}

pub fn save_config(cfg: &AppConfig) -> Result<()> {
    write_private(&config_path()?, &serde_json::to_string_pretty(cfg)?)
}

pub fn config_dir() -> Result<PathBuf> {
    let base = dirs::config_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join(".config")))
        .context(t!("No se pudo determinar el directorio de configuración", "Could not find the configuration directory"))?;
    let dir = base.join("surco");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn cache_dir() -> Result<PathBuf> {
    let base = dirs::cache_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join(".cache")))
        .context(t!("No se pudo determinar el directorio de caché", "Could not find the cache directory"))?;
    let dir = base.join("surco").join("covers");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn token_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("token.json"))
}

pub fn config_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("config.json"))
}

/// Each user brings their own Client ID: flag, then environment, then `config.json`.
pub fn resolve_client_id(cli_override: Option<&str>) -> Result<Option<String>> {
    let env_id = std::env::var("SPOTIFY_CLIENT_ID").ok();
    for candidate in [cli_override, env_id.as_deref()].into_iter().flatten() {
        if !candidate.trim().is_empty() {
            return parse_client_id(candidate).map(Some);
        }
    }
    match load_config()?.client_id {
        Some(id) if !id.trim().is_empty() => parse_client_id(&id).map(Some),
        _ => Ok(None),
    }
}

pub fn parse_client_id(raw: &str) -> Result<String> {
    let id = raw.trim();
    if id.len() != 32 || !id.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("{}", tf!("El Client ID de Spotify debe tener 32 caracteres hexadecimales (0-9, a-f)", "The Spotify Client ID must be 32 hexadecimal characters (0-9, a-f)"));
    }
    Ok(id.to_ascii_lowercase())
}

/// Guides the user through creating a Spotify app and stores its Client ID.
pub fn run_setup() -> Result<String> {
    if !std::io::stdin().is_terminal() {
        bail!(
            "{}", tf!("Falta el Client ID de Spotify. Ejecuta `surco setup` en una terminal \
             o define SPOTIFY_CLIENT_ID", "The Spotify Client ID is missing. Run `surco setup` in a terminal or set SPOTIFY_CLIENT_ID"
        ));
    }
    println!("{}", tf!("Configuración de Surco", "Surco setup"));
    println!("{}", tf!("Necesitas tu propia app de Spotify (gratuita, con una cuenta Premium):\n", "You need your own Spotify app (free, with a Premium account):\n"));
    println!("{}", tf!("  1. Entra en {DASHBOARD_URL} y pulsa «Create app».", "  1. Go to {DASHBOARD_URL} and click “Create app”."));
    println!("{}", tf!("  2. Pon el nombre y la descripción que quieras.", "  2. Enter any name and description."));
    println!("{}", tf!("  3. En «Redirect URIs» añade exactamente: {REDIRECT_URI}", "  3. Under “Redirect URIs”, add exactly: {REDIRECT_URI}"));
    println!("{}", tf!("  4. Si te pide elegir una API, marca «Web API». Acepta los términos y guarda.", "  4. If asked to choose an API, tick “Web API”. Accept the terms and save."));
    println!("{}", tf!("  5. Copia el «Client ID». No hace falta el «Client secret».\n", "  5. Copy the “Client ID”. You don't need the “Client secret”.\n"));
    let _ = open::that(DASHBOARD_URL);
    let client_id = loop {
        match parse_client_id(&prompt("Client ID: ")?) {
            Ok(id) => break id,
            Err(e) => eprintln!("{e}"),
        }
    };
    let path = config_path()?;
    // Keep the other settings. A broken file is replaced: this is how to repair it.
    let mut cfg = load_config().unwrap_or_default();
    cfg.client_id = Some(client_id.clone());
    save_config(&cfg)?;
    println!("{}", tf!("Guardado en {}\n", "Saved to {}\n", path.display()));
    Ok(client_id)
}

pub fn prompt(label: &str) -> Result<String> {
    print!("{label}");
    std::io::stdout().flush()?;
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line)? == 0 {
        bail!("{}", tf!("Configuración cancelada", "Setup cancelled"));
    }
    Ok(line.trim().to_string())
}

/// Writes a file only its owner can read, without exposing it even briefly.
pub fn write_private(path: &Path, data: &str) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(0o600);
        // `mode` only applies to new files.
        if path.exists() {
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        }
    }
    options.open(path)?.write_all(data.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_id_is_validated_and_normalized() {
        let id = "0123456789abcdef0123456789abcdef";
        assert_eq!(parse_client_id(&format!(" {}\n", id.to_uppercase())).unwrap(), id);
        for bad in ["", "tu_client_id", &id[1..], "0123456789abcdef0123456789abcdeg"] {
            assert!(parse_client_id(bad).is_err(), "{bad}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn private_files_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("surco-test-{}", std::process::id()));
        fs::write(&path, "un contenido anterior más largo").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        write_private(&path, "nuevo").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        let data = fs::read_to_string(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!((mode, data.as_str()), (0o600, "nuevo"));
    }
}
