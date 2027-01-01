use crate::auth::AuthManager;
use crate::config::cache_dir;
use crate::models::{
    CurrentlyPlaying, DevicesResponse, Paging, PlaylistItemEntry, PlaylistSummary,
    RecentlyPlayedResponse, SavedAlbumEntry, SavedTrackEntry, SearchResponse, SpotifyAlbum,
    SpotifyArtist, SpotifyDevice, SpotifyTrack, UserProfile,
};
use anyhow::{Context, Result, bail};
use reqwest::{Client, Method, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct SearchBundle {
    pub tracks: Vec<SpotifyTrack>,
    pub albums: Vec<SpotifyAlbum>,
    pub artists: Vec<SpotifyArtist>,
}

const API_BASE: &str = "https://api.spotify.com/v1";

#[derive(Clone)]
pub struct SpotifyClient {
    http: Client,
    auth: AuthManager,
}

impl SpotifyClient {
    pub fn new(client_id: Option<String>) -> Result<Self> {
        let http = Client::builder()
            .user_agent("Surco/0.1 (Rust)")
            .timeout(Duration::from_secs(30))
            .build()?;
        let auth = AuthManager::new(client_id, http.clone());
        Ok(Self { http, auth })
    }

    pub fn auth(&self) -> &AuthManager {
        &self.auth
    }

    /// Logs in, asking for the Client ID first if there is none yet.
    pub async fn login(&mut self) -> Result<()> {
        if !self.auth.has_client_id() {
            self.auth.set_client_id(crate::config::run_setup()?);
        }
        self.auth.login().await?;
        Ok(())
    }

    /// Replaces the stored Client ID and logs in with it.
    pub async fn setup(&mut self) -> Result<()> {
        self.auth.set_client_id(crate::config::run_setup()?);
        self.auth.login().await?;
        Ok(())
    }

    async fn request_raw(
        &self,
        method: Method,
        path_or_url: &str,
        query: &[(&str, String)],
        body: Option<Value>,
    ) -> Result<(StatusCode, String)> {
        let url = if path_or_url.starts_with("http://") || path_or_url.starts_with("https://") {
            path_or_url.to_string()
        } else {
            format!("{API_BASE}{path_or_url}")
        };

        for attempt in 0..3 {
            let token = self.auth.access_token().await?;
            let mut req = self
                .http
                .request(method.clone(), &url)
                .bearer_auth(&token);

            if !query.is_empty() {
                req = req.query(query);
            }
            if let Some(ref b) = body {
                req = req.json(b);
            } else if matches!(method, Method::PUT | Method::POST | Method::DELETE) {
                req = req.header(reqwest::header::CONTENT_LENGTH, 0);
            }

            let resp = req
                .send()
                .await
                .with_context(|| tf!("Error de red llamando a {method} {url}", "Network error calling {method} {url}"))?;
            let status = resp.status();

            if status == StatusCode::TOO_MANY_REQUESTS && attempt < 2 {
                let wait = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(2)
                    .min(10);
                tokio::time::sleep(Duration::from_secs(wait)).await;
                continue;
            }

            let text = resp.text().await.unwrap_or_default();
            return Ok((status, text));
        }

        bail!("{}", tf!("Demasiados intentos (429) en {url}", "Too many attempts (429) at {url}"))
    }

    async fn api_json<T: DeserializeOwned>(
        &self,
        method: Method,
        path_or_url: &str,
        query: &[(&str, String)],
        body: Option<Value>,
    ) -> Result<T> {
        let (status, text) = self.request_raw(method.clone(), path_or_url, query, body).await?;
        if !status.is_success() {
            bail!("{}", format_spotify_error(status, path_or_url, &text));
        }
        serde_json::from_str(&text)
            .with_context(|| tf!("No pude parsear la respuesta de {method} {path_or_url}", "Could not parse the response from {method} {path_or_url}"))
    }

    async fn api_empty(
        &self,
        method: Method,
        path_or_url: &str,
        query: &[(&str, String)],
        body: Option<Value>,
    ) -> Result<()> {
        let (status, text) = self.request_raw(method, path_or_url, query, body).await?;
        if !status.is_success() {
            bail!("{}", format_spotify_error(status, path_or_url, &text));
        }
        Ok(())
    }

    pub async fn get_me(&self) -> Result<UserProfile> {
        self.api_json(Method::GET, "/me", &[], None).await
    }

    pub async fn list_playlists(&self) -> Result<Vec<PlaylistSummary>> {
        let mut all = Vec::new();
        let mut next: Option<String> = Some(format!("{API_BASE}/me/playlists?limit=50"));
        while let Some(url) = next {
            let page: Paging<Option<PlaylistSummary>> =
                self.api_json(Method::GET, &url, &[], None).await?;
            all.extend(page.items.into_iter().flatten());
            next = page.next;
        }
        Ok(all)
    }

    pub async fn get_playlist_tracks(&self, playlist_id: &str) -> Result<Vec<SpotifyTrack>> {
        let mut all = Vec::new();
        let mut next: Option<String> = Some(format!(
            "{API_BASE}/playlists/{playlist_id}/items?limit=100"
        ));
        let mut tried_fallback = false;

        while let Some(url) = next {
            let (status, text) = self.request_raw(Method::GET, &url, &[], None).await?;
            if (status == StatusCode::NOT_FOUND || status == StatusCode::BAD_REQUEST)
                && !tried_fallback
                && url.contains("/items")
            {
                tried_fallback = true;
                next = Some(format!(
                    "{API_BASE}/playlists/{playlist_id}/tracks?limit=100"
                ));
                continue;
            }
            if !status.is_success() {
                bail!("{}", format_spotify_error(status, &url, &text));
            }
            let page: Paging<PlaylistItemEntry> = serde_json::from_str(&text)
                .with_context(|| tf!("Error parseando canciones de playlist {playlist_id}", "Could not parse the songs in playlist {playlist_id}"))?;
            for entry in page.items {
                if let Some(track) = entry.track {
                    if !track.uri.is_empty() {
                        all.push(track);
                    }
                }
            }
            next = page.next;
        }
        Ok(all)
    }

    pub async fn create_playlist(
        &self,
        name: &str,
        description: &str,
        public: bool,
    ) -> Result<PlaylistSummary> {
        let payload = json!({
            "name": name,
            "description": description,
            "public": public,
        });
        self.api_json(Method::POST, "/me/playlists", &[], Some(payload))
            .await
    }

    pub async fn update_playlist(
        &self,
        playlist_id: &str,
        name: Option<&str>,
        description: Option<&str>,
        public: Option<bool>,
    ) -> Result<()> {
        let mut map = serde_json::Map::new();
        if let Some(n) = name {
            map.insert("name".into(), json!(n));
        }
        if let Some(d) = description {
            map.insert("description".into(), json!(d));
        }
        if let Some(p) = public {
            map.insert("public".into(), json!(p));
        }
        self.api_empty(
            Method::PUT,
            &format!("/playlists/{playlist_id}"),
            &[],
            Some(Value::Object(map)),
        )
        .await
    }

    /// En la API de Spotify 2026 borrar/dejar de seguir una playlist se hace vía DELETE /v1/me/library.
    pub async fn delete_playlist(&self, playlist_id: &str) -> Result<()> {
        let uri = if playlist_id.starts_with("spotify:playlist:") {
            playlist_id.to_string()
        } else {
            format!("spotify:playlist:{playlist_id}")
        };
        self.remove_from_library(&[uri]).await
    }

    pub async fn add_tracks_to_playlist(
        &self,
        playlist_id: &str,
        uris: &[String],
    ) -> Result<()> {
        for chunk in uris.chunks(100) {
            let body = json!({ "uris": chunk });
            let path = format!("/playlists/{playlist_id}/items");
            let (status, text) = self
                .request_raw(Method::POST, &path, &[], Some(body.clone()))
                .await?;
            if status == StatusCode::NOT_FOUND {
                self.api_empty(
                    Method::POST,
                    &format!("/playlists/{playlist_id}/tracks"),
                    &[],
                    Some(body),
                )
                .await?;
            } else if !status.is_success() {
                bail!("{}", format_spotify_error(status, &path, &text));
            }
        }
        Ok(())
    }

    pub async fn remove_tracks_from_playlist(
        &self,
        playlist_id: &str,
        uris: &[String],
    ) -> Result<()> {
        for chunk in uris.chunks(100) {
            let items: Vec<Value> = chunk.iter().map(|u| json!({ "uri": u })).collect();
            let path = format!("/playlists/{playlist_id}/items");
            let (status, text) = self
                .request_raw(
                    Method::DELETE,
                    &path,
                    &[],
                    Some(json!({ "items": items })),
                )
                .await?;
            if status == StatusCode::NOT_FOUND {
                let tracks: Vec<Value> = chunk.iter().map(|u| json!({ "uri": u })).collect();
                self.api_empty(
                    Method::DELETE,
                    &format!("/playlists/{playlist_id}/tracks"),
                    &[],
                    Some(json!({ "tracks": tracks })),
                )
                .await?;
            } else if !status.is_success() {
                bail!("{}", format_spotify_error(status, &path, &text));
            }
        }
        Ok(())
    }

    pub async fn reorder_playlist_tracks(
        &self,
        playlist_id: &str,
        range_start: usize,
        insert_before: usize,
        range_length: usize,
    ) -> Result<()> {
        let body = json!({
            "range_start": range_start,
            "insert_before": insert_before,
            "range_length": range_length,
        });
        let path = format!("/playlists/{playlist_id}/items");
        let (status, text) = self
            .request_raw(Method::PUT, &path, &[], Some(body.clone()))
            .await?;
        if status == StatusCode::NOT_FOUND {
            self.api_empty(
                Method::PUT,
                &format!("/playlists/{playlist_id}/tracks"),
                &[],
                Some(body),
            )
            .await?;
        } else if !status.is_success() {
            bail!("{}", format_spotify_error(status, &path, &text));
        }
        Ok(())
    }

    pub async fn list_liked_tracks(&self, max_items: usize) -> Result<Vec<SpotifyTrack>> {
        let mut all = Vec::new();
        let mut next: Option<String> = Some(format!("{API_BASE}/me/tracks?limit=50"));
        while let Some(url) = next {
            if all.len() >= max_items {
                break;
            }
            let page: Paging<SavedTrackEntry> =
                self.api_json(Method::GET, &url, &[], None).await?;
            all.extend(page.items.into_iter().map(|e| e.track));
            next = page.next;
        }
        all.truncate(max_items);
        Ok(all)
    }

    pub async fn list_saved_albums(&self, max_items: usize) -> Result<Vec<SpotifyAlbum>> {
        let mut all = Vec::new();
        let mut next: Option<String> = Some(format!("{API_BASE}/me/albums?limit=50"));
        while let Some(url) = next {
            if all.len() >= max_items {
                break;
            }
            let page: Paging<SavedAlbumEntry> =
                self.api_json(Method::GET, &url, &[], None).await?;
            all.extend(page.items.into_iter().map(|e| e.album));
            next = page.next;
        }
        all.truncate(max_items);
        Ok(all)
    }

    pub async fn get_album_tracks(&self, album: &SpotifyAlbum) -> Result<Vec<SpotifyTrack>> {
        let album_id = album
            .id
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("{}", tf!("El álbum no tiene ID", "The album has no ID")))?;
        let mut all = Vec::new();
        let mut next: Option<String> =
            Some(format!("{API_BASE}/albums/{album_id}/tracks?limit=50"));
        while let Some(url) = next {
            let page: Paging<SpotifyTrack> = self.api_json(Method::GET, &url, &[], None).await?;
            for mut t in page.items {
                if t.album.is_none() {
                    t.album = Some(album.clone());
                }
                all.push(t);
            }
            next = page.next;
        }
        Ok(all)
    }

    pub async fn get_album_tracks_by_id(&self, album_id: &str) -> Result<Vec<SpotifyTrack>> {
        let album: SpotifyAlbum = self
            .api_json(Method::GET, &format!("/albums/{album_id}"), &[], None)
            .await?;
        self.get_album_tracks(&album).await
    }

    pub async fn save_to_library(&self, uris: &[String]) -> Result<()> {
        for chunk in uris.chunks(40) {
            let joined = chunk.join(",");
            self.api_empty(Method::PUT, "/me/library", &[("uris", joined)], None)
                .await?;
        }
        Ok(())
    }

    pub async fn remove_from_library(&self, uris: &[String]) -> Result<()> {
        for chunk in uris.chunks(40) {
            let joined = chunk.join(",");
            self.api_empty(Method::DELETE, "/me/library", &[("uris", joined)], None)
                .await?;
        }
        Ok(())
    }

    /// Comprueba en bloque (hasta 40 URIs por petición) qué ítems están guardados en la biblioteca del usuario.
    pub async fn check_library_contains(&self, uris: &[String]) -> Result<Vec<(String, bool)>> {
        let mut results = Vec::with_capacity(uris.len());
        for chunk in uris.chunks(40) {
            let joined = chunk.join(",");
            let flags: Vec<bool> = self
                .api_json(
                    Method::GET,
                    "/me/library/contains",
                    &[("uris", joined)],
                    None,
                )
                .await?;
            for (uri, saved) in chunk.iter().zip(flags.into_iter()) {
                results.push((uri.clone(), saved));
            }
        }
        Ok(results)
    }

    pub async fn search(
        &self,
        query: &str,
        types: &str,
        limit: u32,
        offset: u32,
    ) -> Result<SearchResponse> {
        // Spotify Web API 2026 caps /search limit to 10 items per request
        let lim = limit.clamp(1, 10).to_string();
        let off = offset.to_string();
        self.api_json(
            Method::GET,
            "/search",
            &[
                ("q", query.to_string()),
                ("type", types.to_string()),
                ("limit", lim),
                ("offset", off),
            ],
            None,
        )
        .await
    }

    pub async fn search_tracks_paginated(
        &self,
        query: &str,
        max_results: usize,
    ) -> Result<Vec<SpotifyTrack>> {
        let mut all = Vec::new();
        let mut seen = HashSet::new();
        let mut offset = 0u32;
        while all.len() < max_results && offset < 40 {
            let remaining = (max_results - all.len()).min(10) as u32;
            let sr = self.search(query, "track", remaining, offset).await?;
            let Some(page) = sr.tracks else {
                break;
            };
            let got = page.items.len();
            for t in page.items {
                if !t.uri.is_empty() && seen.insert(t.uri.clone()) {
                    all.push(t);
                }
            }
            if got < remaining as usize || page.next.is_none() {
                break;
            }
            offset += got as u32;
        }
        all.truncate(max_results);
        Ok(all)
    }

    /// Busca simultáneamente canciones, álbumes y grupos/artistas paginando en bloques de 10 (API 2026).
    pub async fn search_all_paginated(
        &self,
        query: &str,
        max_per_type: usize,
    ) -> Result<SearchBundle> {
        let mut bundle = SearchBundle::default();
        let mut seen_tracks = HashSet::new();
        let mut seen_albums = HashSet::new();
        let mut seen_artists = HashSet::new();
        let mut offset = 0u32;
        let pages = max_per_type.div_ceil(10).min(3);

        for _ in 0..pages {
            let sr = self
                .search(query, "track,album,artist", 10, offset)
                .await?;

            let mut any_next = false;

            if let Some(tp) = sr.tracks {
                if tp.next.is_some() {
                    any_next = true;
                }
                for t in tp.items {
                    if bundle.tracks.len() < max_per_type
                        && !t.uri.is_empty()
                        && seen_tracks.insert(t.uri.clone())
                    {
                        bundle.tracks.push(t);
                    }
                }
            }

            if let Some(ap) = sr.albums {
                if ap.next.is_some() {
                    any_next = true;
                }
                for a in ap.items {
                    let key = a
                        .id
                        .clone()
                        .or_else(|| a.uri.clone())
                        .unwrap_or_else(|| a.name.clone());
                    if bundle.albums.len() < max_per_type && seen_albums.insert(key) {
                        bundle.albums.push(a);
                    }
                }
            }

            if let Some(arp) = sr.artists {
                if arp.next.is_some() {
                    any_next = true;
                }
                for ar in arp.items {
                    let key = ar
                        .id
                        .clone()
                        .or_else(|| ar.uri.clone())
                        .unwrap_or_else(|| ar.name.clone());
                    if bundle.artists.len() < max_per_type && seen_artists.insert(key) {
                        bundle.artists.push(ar);
                    }
                }
            }

            if !any_next {
                break;
            }
            offset += 10;
        }

        Ok(bundle)
    }

    pub async fn get_artist_albums(
        &self,
        artist_id: &str,
        max_items: usize,
    ) -> Result<Vec<SpotifyAlbum>> {
        let mut all = Vec::new();
        let mut seen = HashSet::new();
        let mut next: Option<String> = Some(format!(
            "{API_BASE}/artists/{artist_id}/albums?limit=10&include_groups=album,single"
        ));
        while let Some(url) = next {
            if all.len() >= max_items {
                break;
            }
            let page: Paging<SpotifyAlbum> = self.api_json(Method::GET, &url, &[], None).await?;
            for a in page.items {
                let key = a.id.clone().unwrap_or_else(|| a.name.clone());
                if seen.insert(key) {
                    all.push(a);
                }
            }
            next = page.next;
        }
        all.truncate(max_items);
        Ok(all)
    }

    pub async fn list_recently_played(
        &self,
        limit: u32,
    ) -> Result<(Vec<SpotifyTrack>, Vec<SpotifyAlbum>)> {
        let lim = limit.clamp(1, 50).to_string();
        let resp: RecentlyPlayedResponse = self
            .api_json(
                Method::GET,
                "/me/player/recently-played",
                &[("limit", lim)],
                None,
            )
            .await?;

        let mut tracks = Vec::new();
        let mut seen_tracks = HashSet::new();
        let mut albums = Vec::new();
        let mut seen_albums = HashSet::new();

        for entry in resp.items {
            let t = entry.track;
            if let Some(ref album) = t.album {
                let akey = album
                    .id
                    .clone()
                    .or_else(|| album.uri.clone())
                    .unwrap_or_else(|| album.name.clone());
                if !akey.is_empty() && seen_albums.insert(akey) {
                    albums.push(album.clone());
                }
            }
            if !t.uri.is_empty() && seen_tracks.insert(t.uri.clone()) {
                tracks.push(t);
            }
        }
        Ok((tracks, albums))
    }

    /// time_range: "short_term" (4 semanas), "medium_term" (6 meses), "long_term" (siempre)
    pub async fn get_top_tracks(
        &self,
        time_range: &str,
        limit: u32,
    ) -> Result<Vec<SpotifyTrack>> {
        let lim = limit.clamp(1, 50).to_string();
        let page: Paging<SpotifyTrack> = self
            .api_json(
                Method::GET,
                "/me/top/tracks",
                &[("time_range", time_range.to_string()), ("limit", lim)],
                None,
            )
            .await?;
        Ok(page.items)
    }

    pub async fn get_top_artists(
        &self,
        time_range: &str,
        limit: u32,
    ) -> Result<Vec<SpotifyArtist>> {
        let lim = limit.clamp(1, 50).to_string();
        let page: Paging<SpotifyArtist> = self
            .api_json(
                Method::GET,
                "/me/top/artists",
                &[("time_range", time_range.to_string()), ("limit", lim)],
                None,
            )
            .await?;
        Ok(page.items)
    }

    /// Radar de novedades propio: reúne los lanzamientos más recientes de tus artistas top,
    /// deduplicados y ordenados por fecha de publicación descendente.
    pub async fn build_release_radar(&self) -> Result<Vec<SpotifyAlbum>> {
        let (short_res, med_res) = tokio::join!(
            self.get_top_artists("short_term", 15),
            self.get_top_artists("medium_term", 15),
        );

        let mut artist_ids = Vec::new();
        let mut seen_artists = HashSet::new();
        for artist in short_res
            .unwrap_or_default()
            .into_iter()
            .chain(med_res.unwrap_or_default())
        {
            if let Some(id) = artist.id {
                if seen_artists.insert(id.clone()) {
                    artist_ids.push(id);
                    if artist_ids.len() >= 18 {
                        break;
                    }
                }
            }
        }

        // Fetch latest 5 releases per artist in batches of 6 to be fast and respectful of rate limits
        let mut albums = Vec::new();
        let mut seen_albums = HashSet::new();
        for batch in artist_ids.chunks(6) {
            let futs = batch.iter().map(|aid| {
                let client = self.clone();
                let id = aid.clone();
                async move {
                    let url = format!(
                        "{API_BASE}/artists/{id}/albums?limit=5&include_groups=album,single"
                    );
                    client
                        .api_json::<Paging<SpotifyAlbum>>(Method::GET, &url, &[], None)
                        .await
                        .map(|p| p.items)
                        .unwrap_or_default()
                }
            });
            let results = futures::future::join_all(futs).await;
            for list in results {
                for album in list {
                    let key = album
                        .id
                        .clone()
                        .unwrap_or_else(|| format!("{}|{}", album.name, album.artists_str()));
                    if seen_albums.insert(key) {
                        albums.push(album);
                    }
                }
            }
        }

        // Sort newest release date first (YYYY-MM-DD lexical sort works cleanly!)
        albums.sort_by(|a, b| {
            let da = a.release_date.as_deref().unwrap_or("");
            let db = b.release_date.as_deref().unwrap_or("");
            db.cmp(da)
        });
        albums.truncate(60);
        Ok(albums)
    }

    pub async fn get_currently_playing(&self) -> Result<Option<CurrentlyPlaying>> {
        // Prefer /me/player so we also get active device name and volume in one call
        let (status, text) = self
            .request_raw(Method::GET, "/me/player", &[], None)
            .await?;
        if status == StatusCode::NO_CONTENT || text.trim().is_empty() {
            return Ok(None);
        }
        if status.is_success() {
            let cp: CurrentlyPlaying = serde_json::from_str(&text)?;
            return Ok(Some(cp));
        }
        // Fallback to /me/player/currently-playing
        let (status2, text2) = self
            .request_raw(Method::GET, "/me/player/currently-playing", &[], None)
            .await?;
        if status2 == StatusCode::NO_CONTENT || text2.trim().is_empty() {
            return Ok(None);
        }
        if !status2.is_success() {
            bail!(
                "{}",
                format_spotify_error(status2, "/me/player/currently-playing", &text2)
            );
        }
        let cp: CurrentlyPlaying = serde_json::from_str(&text2)?;
        Ok(Some(cp))
    }

    pub async fn playback_queue(&self) -> Result<Vec<SpotifyTrack>> {
        #[derive(serde::Deserialize)]
        struct Queue {
            queue: Vec<SpotifyTrack>,
        }
        let response: Queue = self
            .api_json(Method::GET, "/me/player/queue", &[], None)
            .await?;
        Ok(response.queue)
    }

    pub async fn list_devices(&self) -> Result<Vec<SpotifyDevice>> {
        let resp: DevicesResponse = self
            .api_json(Method::GET, "/me/player/devices", &[], None)
            .await?;
        Ok(resp.devices)
    }

    pub async fn transfer_playback(&self, device_id: &str, play: bool) -> Result<()> {
        self.api_empty(
            Method::PUT,
            "/me/player",
            &[],
            Some(json!({
                "device_ids": [device_id],
                "play": play,
            })),
        )
        .await
    }

    pub async fn set_volume(&self, volume_percent: u8, device_id: Option<&str>) -> Result<()> {
        let vol = volume_percent.min(100).to_string();
        let mut query = vec![("volume_percent", vol)];
        if let Some(did) = device_id {
            query.push(("device_id", did.to_string()));
        }
        self.api_empty(Method::PUT, "/me/player/volume", &query, None)
            .await
    }

    pub async fn set_shuffle(&self, enabled: bool, device_id: Option<&str>) -> Result<()> {
        let mut query = vec![("state", if enabled { "true" } else { "false" }.to_string())];
        if let Some(did) = device_id {
            query.push(("device_id", did.to_string()));
        }
        self.api_empty(Method::PUT, "/me/player/shuffle", &query, None)
            .await
    }

    /// state: "off", "context" (repetir lista/álbum), "track" (repetir 1 canción)
    pub async fn set_repeat(&self, state: &str, device_id: Option<&str>) -> Result<()> {
        let mut query = vec![("state", state.to_string())];
        if let Some(did) = device_id {
            query.push(("device_id", did.to_string()));
        }
        self.api_empty(Method::PUT, "/me/player/repeat", &query, None)
            .await
    }

    pub async fn seek(&self, position_ms: u64, device_id: Option<&str>) -> Result<()> {
        let mut query = vec![("position_ms", position_ms.to_string())];
        if let Some(did) = device_id {
            query.push(("device_id", did.to_string()));
        }
        self.api_empty(Method::PUT, "/me/player/seek", &query, None)
            .await
    }

    /// Resuelve un device_id óptimo: preferido explícito → activo → "Surco" (Soloist) → primero disponible.
    pub async fn resolve_device_id(&self, preferred: Option<&str>) -> Option<String> {
        if let Some(did) = preferred {
            if !did.is_empty() {
                return Some(did.to_string());
            }
        }
        let devices = self.list_devices().await.ok()?;
        if let Some(active) = devices.iter().find(|d| d.is_active && !d.is_restricted) {
            return active.id.clone();
        }
        if let Some(ek) = devices
            .iter()
            .find(|d| d.name.eq_ignore_ascii_case("Surco") && !d.is_restricted)
        {
            return ek.id.clone();
        }
        devices
            .iter()
            .find(|d| !d.is_restricted)
            .and_then(|d| d.id.clone())
    }

    pub async fn playback_play(
        &self,
        device_id: Option<&str>,
        context_uri: Option<&str>,
        offset_uri: Option<&str>,
        uris: Option<&[String]>,
    ) -> Result<()> {
        let mut map = serde_json::Map::new();
        if let Some(ctx) = context_uri {
            map.insert("context_uri".into(), json!(ctx));
            if let Some(off) = offset_uri {
                map.insert("offset".into(), json!({ "uri": off }));
            }
        } else if let Some(list) = uris {
            map.insert("uris".into(), json!(list));
        }
        let body = if map.is_empty() {
            None
        } else {
            Some(Value::Object(map))
        };
        let query: Vec<(&str, String)> = match device_id {
            Some(did) if !did.is_empty() => vec![("device_id", did.to_string())],
            _ => Vec::new(),
        };
        self.api_empty(Method::PUT, "/me/player/play", &query, body)
            .await
    }

    pub async fn playback_pause(&self, device_id: Option<&str>) -> Result<()> {
        let query: Vec<(&str, String)> = match device_id {
            Some(did) if !did.is_empty() => vec![("device_id", did.to_string())],
            _ => Vec::new(),
        };
        self.api_empty(Method::PUT, "/me/player/pause", &query, None)
            .await
    }

    pub async fn playback_next(&self, device_id: Option<&str>) -> Result<()> {
        let query: Vec<(&str, String)> = match device_id {
            Some(did) if !did.is_empty() => vec![("device_id", did.to_string())],
            _ => Vec::new(),
        };
        self.api_empty(Method::POST, "/me/player/next", &query, None)
            .await
    }

    pub async fn playback_previous(&self, device_id: Option<&str>) -> Result<()> {
        let query: Vec<(&str, String)> = match device_id {
            Some(did) if !did.is_empty() => vec![("device_id", did.to_string())],
            _ => Vec::new(),
        };
        self.api_empty(Method::POST, "/me/player/previous", &query, None)
            .await
    }

    /// Descarga una portada con caché en disco (~/.cache/surco/covers).
    pub async fn fetch_cover_bytes(&self, url: &str) -> Result<Vec<u8>> {
        let hash = format!("{:x}", Sha256::digest(url.as_bytes()));
        let path = cache_dir()?.join(format!("{hash}.img"));
        if path.exists() {
            if let Ok(bytes) = fs::read(&path) {
                if !bytes.is_empty() {
                    return Ok(bytes);
                }
            }
        }
        let resp = self.http.get(url).send().await?;
        if !resp.status().is_success() {
            bail!("{}", tf!("HTTP {} descargando portada", "HTTP {} downloading cover", resp.status()));
        }
        let bytes = resp.bytes().await?.to_vec();
        let _ = fs::write(&path, &bytes);
        Ok(bytes)
    }
}

fn format_spotify_error(status: StatusCode, endpoint: &str, body: &str) -> String {
    if let Ok(val) = serde_json::from_str::<Value>(body) {
        if let Some(msg) = val
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
        {
            return tf!("Spotify HTTP {status} en {endpoint}: {msg}", "Spotify HTTP {status} at {endpoint}: {msg}");
        }
    }
    let snippet: String = body.chars().take(200).collect();
    tf!("Spotify HTTP {status} en {endpoint}: {snippet}", "Spotify HTTP {status} at {endpoint}: {snippet}")
}
