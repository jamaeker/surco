use crate::config::{CALLBACK_ADDR, REDIRECT_URI, SCOPES, token_path, write_private};
use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::RngCore;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use url::Url;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredToken {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub token_type: Option<String>,
    pub scope: Option<String>,
    pub expires_in: Option<u64>,
    pub expires_at: u64,
    #[serde(default)]
    pub client_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    token_type: Option<String>,
    scope: Option<String>,
    expires_in: Option<u64>,
}

#[derive(Clone)]
pub struct AuthManager {
    /// `None` until the user runs `surco setup`.
    client_id: Option<String>,
    http: Client,
    lock: Arc<Mutex<()>>,
}

impl AuthManager {
    pub fn new(client_id: Option<String>, http: Client) -> Self {
        Self {
            client_id,
            http,
            lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn has_token(&self) -> bool {
        token_path().map(|p| p.exists()).unwrap_or(false)
    }

    pub fn has_client_id(&self) -> bool {
        self.client_id.is_some()
    }

    pub fn set_client_id(&mut self, client_id: String) {
        self.client_id = Some(client_id);
    }

    pub async fn login(&self) -> Result<StoredToken> {
        let client_id = self
            .client_id
            .as_deref()
            .ok_or_else(|| anyhow!("{}", tf!("Falta el Client ID de Spotify. Ejecuta: surco setup", "The Spotify Client ID is missing. Run: surco setup")))?;
        let verifier = random_url_safe(64);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let state = random_url_safe(24);

        let mut auth_url = Url::parse("https://accounts.spotify.com/authorize")?;
        auth_url
            .query_pairs_mut()
            .append_pair("client_id", client_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", REDIRECT_URI)
            .append_pair("scope", SCOPES)
            .append_pair("code_challenge_method", "S256")
            .append_pair("code_challenge", &challenge)
            .append_pair("state", &state);

        let listener = TcpListener::bind(CALLBACK_ADDR)
            .await
            .with_context(|| tf!("No pude abrir el puerto local {CALLBACK_ADDR} para OAuth", "Could not open local port {CALLBACK_ADDR} for OAuth"))?;

        eprintln!("{}", tf!("Abriendo el navegador para autorizar Surco en Spotify...", "Opening your browser to authorize Surco on Spotify..."));
        eprintln!("{}", tf!("Si no se abre automáticamente, entra aquí:\n{}\n", "If it doesn't open automatically, go to:\n{}\n", auth_url));
        let _ = open::that(auth_url.as_str());

        let params = wait_for_callback(listener).await?;
        if let Some(err) = params.get("error") {
            bail!("{}", tf!("Spotify devolvió un error en la autorización: {err}", "Spotify returned an authorization error: {err}"));
        }
        if params.get("state").map(|s| s.as_str()) != Some(state.as_str()) {
            bail!("{}", tf!("State OAuth no coincide; abortando por seguridad.", "OAuth state mismatch; stopping for safety."));
        }
        let code = params
            .get("code")
            .ok_or_else(|| anyhow!("{}", tf!("No se recibió el código de autorización", "No authorization code was received")))?;

        let resp = self
            .http
            .post("https://accounts.spotify.com/api/token")
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", code.as_str()),
                ("redirect_uri", REDIRECT_URI),
                ("client_id", client_id),
                ("code_verifier", verifier.as_str()),
            ])
            .send()
            .await
            .context(t!("Error al pedir token a Spotify", "Could not request a token from Spotify"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            bail!("{}", tf!("Error intercambiando el código ({status}): {body}", "Could not exchange the code ({status}): {body}"));
        }

        let tr: TokenResponse = resp.json().await?;
        let stored = self.persist_token(tr, None, client_id)?;
        eprintln!("{}", tf!("Sesión guardada en {}", "Session saved to {}", token_path()?.display()));
        Ok(stored)
    }

    pub async fn access_token(&self) -> Result<String> {
        let _guard = self.lock.lock().await;
        let path = token_path()?;
        if !path.exists() {
            bail!("{}", tf!("No hay sesión de Spotify. Ejecuta primero: surco login", "You are not logged in to Spotify. First run: surco login"));
        }
        let raw = fs::read_to_string(&path)?;
        let current: StoredToken = serde_json::from_str(&raw)
            .with_context(|| tf!("Token corrupto en {}", "Corrupt token in {}", path.display()))?;

        if now_secs() < current.expires_at {
            return Ok(current.access_token);
        }

        let refresh_token = current
            .refresh_token
            .clone()
            .ok_or_else(|| anyhow!("{}", tf!("El token caducó y no tiene refresh_token. Ejecuta: surco login", "The token expired and has no refresh_token. Run: surco login")))?;

        let cid = current
            .client_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(self.client_id.as_deref())
            .ok_or_else(|| anyhow!("{}", tf!("Falta el Client ID de Spotify. Ejecuta: surco setup", "The Spotify Client ID is missing. Run: surco setup")))?
            .to_string();

        let resp = self
            .http
            .post("https://accounts.spotify.com/api/token")
            .form(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token.as_str()),
                ("client_id", cid.as_str()),
            ])
            .send()
            .await
            .context(t!("Error refrescando token de Spotify", "Could not refresh the Spotify token"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            bail!(
                "{}", tf!("No se pudo refrescar el token ({status}): {body}. Ejecuta: surco login", "Could not refresh the token ({status}): {body}. Run: surco login"
            ));
        }

        let tr: TokenResponse = resp.json().await?;
        let updated = self.persist_token(tr, Some(current), &cid)?;
        Ok(updated.access_token)
    }

    fn persist_token(
        &self,
        tr: TokenResponse,
        previous: Option<StoredToken>,
        client_id: &str,
    ) -> Result<StoredToken> {
        let expires_in = tr.expires_in.unwrap_or(3600);
        let expires_at = now_secs() + expires_in.saturating_sub(60);
        let stored = StoredToken {
            access_token: tr.access_token,
            refresh_token: tr
                .refresh_token
                .or_else(|| previous.as_ref().and_then(|p| p.refresh_token.clone())),
            token_type: tr
                .token_type
                .or_else(|| previous.as_ref().and_then(|p| p.token_type.clone())),
            scope: tr
                .scope
                .or_else(|| previous.as_ref().and_then(|p| p.scope.clone())),
            expires_in: Some(expires_in),
            expires_at,
            // A refresh token only works with the Client ID that issued it.
            client_id: Some(client_id.to_string()),
        };

        let path = token_path()?;
        let data = serde_json::to_string_pretty(&stored)?;
        write_private(&path, &data)?;

        Ok(stored)
    }
}

async fn wait_for_callback(listener: TcpListener) -> Result<HashMap<String, String>> {
    loop {
        let (mut stream, _) = listener.accept().await?;
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            continue;
        }
        let req = String::from_utf8_lossy(&buf[..n]);
        let first_line = req.lines().next().unwrap_or("");
        let path = first_line.split_whitespace().nth(1).unwrap_or("/");
        if !path.starts_with("/callback") {
            let not_found = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
            let _ = stream.write_all(not_found.as_bytes()).await;
            continue;
        }

        let full = format!("http://127.0.0.1:8888{path}");
        let parsed = Url::parse(&full)?;
        let params: HashMap<String, String> = parsed.query_pairs().into_owned().collect();

        let ok = params.contains_key("code");
        let html = if ok {
            t!("<!doctype html><html><head><meta charset='utf-8'><title>Surco</title></head>\
            <body style='font-family:system-ui;background:#121212;color:#fff;display:flex;height:100vh;align-items:center;justify-content:center;margin:0'>\
            <div style='text-align:center'><h1 style='color:#1DB954'>✓ Surco conectado</h1>\
            <p>Ya puedes cerrar esta pestaña y volver al terminal.</p></div></body></html>", "<!doctype html><html><head><meta charset='utf-8'><title>Surco</title></head><body style='font-family:system-ui;background:#121212;color:#fff;display:flex;height:100vh;align-items:center;justify-content:center;margin:0'><div style='text-align:center'><h1 style='color:#1DB954'>✓ Surco connected</h1><p>You can close this tab and go back to the terminal.</p></div></body></html>")
        } else {
            t!("<!doctype html><html><head><meta charset='utf-8'><title>Surco</title></head>\
            <body style='font-family:system-ui;background:#121212;color:#fff;display:flex;height:100vh;align-items:center;justify-content:center;margin:0'>\
            <div style='text-align:center'><h1 style='color:#e74c3c'>Error en la autorización</h1>\
            <p>Vuelve al terminal para ver los detalles.</p></div></body></html>", "<!doctype html><html><head><meta charset='utf-8'><title>Surco</title></head><body style='font-family:system-ui;background:#121212;color:#fff;display:flex;height:100vh;align-items:center;justify-content:center;margin:0'><div style='text-align:center'><h1 style='color:#e74c3c'>Authorization failed</h1><p>Go back to the terminal for details.</p></div></body></html>")
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            html.len(),
            html
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;
        return Ok(params);
    }
}

fn random_url_safe(num_bytes: usize) -> String {
    let mut bytes = vec![0u8; num_bytes];
    rand::rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
