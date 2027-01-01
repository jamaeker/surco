use anyhow::{Context, Result, bail};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

pub const SOLOIST_DEVICE_NAME: &str = "Surco";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SoloistState {
    NotInstalled,
    ExternalRunning,
    ManagedRunning,
    NeedsSetup(String),
}

pub struct SoloistGuard {
    child: Option<Child>,
    pub state: SoloistState,
}

impl SoloistGuard {
    /// Arranca Soloist en segundo plano si está instalado y configurado (y no hay ya otro corriendo).
    /// Se detiene automáticamente al hacer Drop (cuando cierras surco).
    pub fn start_if_ready() -> Self {
        let Some(bin) = find_soloist_bin() else {
            return Self {
                child: None,
                state: SoloistState::NotInstalled,
            };
        };

        // Si ya hay un daemon de soloist vivo, no lanzamos otro ni lo matamos al salir
        if is_daemon_running(&bin) {
            return Self {
                child: None,
                state: SoloistState::ExternalRunning,
            };
        }

        if !has_stored_api_key() && std::env::var("SPOTIFY_SOLOIST_KEY").is_err() {
            return Self {
                child: None,
                state: SoloistState::NeedsSetup(
                    t!("Ejecuta `surco soloist setup` y `surco soloist pair`", "Run `surco soloist setup` and `surco soloist pair`").into(),
                ),
            };
        }

        let mut cmd = Command::new(&bin);
        cmd.args([
            "-n",
            SOLOIST_DEVICE_NAME,
            "--integrator-name",
            "Surco",
            "-w",
            "127.0.0.1:0",
            "-i",
            "75",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

        if let Ok(key) = std::env::var("SPOTIFY_SOLOIST_KEY") {
            let trimmed = key.trim();
            if !trimmed.is_empty() {
                cmd.args(["-k", trimmed]);
            }
        }

        match cmd.spawn() {
            Ok(child) => Self {
                child: Some(child),
                state: SoloistState::ManagedRunning,
            },
            Err(e) => Self {
                child: None,
                state: SoloistState::NeedsSetup(tf!("No pude lanzar soloist: {e}", "Could not start soloist: {e}")),
            },
        }
    }
}

impl Drop for SoloistGuard {
    fn drop(&mut self) {
        if let Some(ref mut child) = self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub fn find_soloist_bin() -> Option<PathBuf> {
    for candidate in [
        "/opt/homebrew/bin/soloist",
        "/usr/local/bin/soloist",
        "soloist",
    ] {
        if Command::new(candidate)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
        {
            return Some(PathBuf::from(candidate));
        }
    }
    None
}

pub fn soloist_data_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("soloist"))
}

pub fn has_stored_api_key() -> bool {
    let Some(dir) = soloist_data_dir() else {
        return false;
    };
    if !dir.exists() {
        return false;
    }
    // Soloist stores its API key file inside data_dir (e.g. api_key or config files)
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if name.contains("key") || name.contains("auth") || name.contains("cred") {
                return true;
            }
        }
    }
    false
}

pub fn is_daemon_running(bin: &PathBuf) -> bool {
    Command::new(bin)
        .args(["ctl", "status"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn run_ctl(args: &[&str]) -> Result<String> {
    let bin = find_soloist_bin()
        .ok_or_else(|| anyhow::anyhow!("{}", tf!("Soloist no está instalado (brew install --cask spotify-soloist)", "Soloist is not installed (brew install --cask spotify-soloist)")))?;
    let output = Command::new(&bin)
        .arg("ctl")
        .args(args)
        .output()
        .context(t!("Error ejecutando soloist ctl", "Could not run soloist ctl"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let out = String::from_utf8_lossy(&output.stdout);
        bail!(
            "{}", tf!("soloist ctl {:?} falló: {}{}", "soloist ctl {:?} failed: {}{}",
            args,
            err.trim(),
            if err.trim().is_empty() { out.trim() } else { "" }
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub fn ctl_activate() -> Result<()> {
    let _ = run_ctl(&["activate"])?;
    Ok(())
}

pub fn ctl_play(uri: Option<&str>) -> Result<()> {
    match uri {
        Some(u) => {
            let _ = run_ctl(&["play", u])?;
        }
        None => {
            let _ = run_ctl(&["play"])?;
        }
    }
    Ok(())
}

pub fn ctl_volume(vol: u8) -> Result<()> {
    let v = vol.min(100).to_string();
    let _ = run_ctl(&["volume", &v])?;
    Ok(())
}

pub fn ctl_shuffle(enabled: bool) -> Result<()> {
    let _ = run_ctl(&["shuffle", if enabled { "on" } else { "off" }])?;
    Ok(())
}

pub fn ctl_repeat(state: &str) -> Result<()> {
    let _ = run_ctl(&["repeat", state])?;
    Ok(())
}

pub fn setup_api_key(key: &str) -> Result<()> {
    let bin = find_soloist_bin()
        .ok_or_else(|| anyhow::anyhow!("{}", tf!("Soloist no está instalado (brew install --cask spotify-soloist)", "Soloist is not installed (brew install --cask spotify-soloist)")))?;
    let mut child = Command::new(&bin)
        .arg("setup-api-key")
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .context(t!("Error lanzando soloist setup-api-key", "Could not start soloist setup-api-key"))?;
    if let Some(mut stdin) = child.stdin.take() {
        writeln!(stdin, "{}", key.trim())?;
    }
    let status = child.wait()?;
    if !status.success() {
        bail!("{}", tf!("soloist setup-api-key terminó con código {}", "soloist setup-api-key exited with code {}", status));
    }
    Ok(())
}

pub fn pair_interactive() -> Result<()> {
    let bin = find_soloist_bin()
        .ok_or_else(|| anyhow::anyhow!("{}", tf!("Soloist no está instalado (brew install --cask spotify-soloist)", "Soloist is not installed (brew install --cask spotify-soloist)")))?;
    println!("{}", tf!("Iniciando emparejamiento de Soloist como dispositivo «{SOLOIST_DEVICE_NAME}»...", "Pairing Soloist as device “{SOLOIST_DEVICE_NAME}”..."));
    println!("{}", tf!("Abre Spotify en tu móvil o navegador en la misma red Wi-Fi, pulsa el icono de dispositivos (Spotify Connect) y selecciona «{SOLOIST_DEVICE_NAME}» una sola vez.\n", "Open Spotify on your phone or browser on the same Wi-Fi network, tap the devices icon (Spotify Connect) and choose “{SOLOIST_DEVICE_NAME}” once.\n"));
    let status = Command::new(&bin)
        .args([
            "-n",
            SOLOIST_DEVICE_NAME,
            "--integrator-name",
            "Surco",
            "--pair",
        ])
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .context(t!("Error ejecutando soloist --pair", "Could not run soloist --pair"))?;
    if !status.success() {
        bail!("{}", tf!("El emparejamiento de Soloist falló (código {status})", "Soloist pairing failed (code {status})"));
    }
    println!("{}", tf!("\n✓ Soloist emparejado correctamente. Ya puedes reproducir desde `surco` sin abrir Spotify.", "\n✓ Soloist paired. You can now play from `surco` without opening Spotify."));
    Ok(())
}

pub fn print_status() -> Result<()> {
    match find_soloist_bin() {
        None => {
            println!("{}", tf!("Soloist: NO instalado (instala con: brew install --cask spotify-soloist)", "Soloist: NOT installed (install with: brew install --cask spotify-soloist)"));
        }
        Some(bin) => {
            let ver = Command::new(&bin)
                .arg("--version")
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_default();
            println!("{}", tf!("Binario: {} ({})", "Binary: {} ({})", bin.display(), ver));
            println!(
                "{}", tf!("API Key guardada: {}", "API key saved: {}",
                if has_stored_api_key() { t!("sí", "yes") } else { "no" }
            ));
            match run_ctl(&["status"]) {
                Ok(out) => println!("{}", tf!("Daemon activo:\n{out}", "Daemon running:\n{out}")),
                Err(_) => println!("{}", tf!("Daemon activo: no (surco lo arranca automáticamente al abrirse)", "Daemon running: no (surco starts it automatically when opened)")),
            }
        }
    }
    Ok(())
}
