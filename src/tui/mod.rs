mod lyrics;
pub mod ui;

use crate::lang::{self, Lang};
use crate::media_keys::{MediaKeyAction, MediaUpdate};
use crate::models::{
    CurrentlyPlaying, PlaylistSummary, SpotifyAlbum, SpotifyArtist, SpotifyDevice, SpotifyTrack,
    UserProfile,
};
use crate::soloist::{self, SoloistGuard, SoloistState};
use crate::spotify::{SearchBundle, SpotifyClient};
use anyhow::Result;
use crossterm::{
    event::{
        DisableMouseCapture, EnableMouseCapture, Event, EventStream, KeyCode, KeyEvent,
        KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    },
    execute,
    style::Print,
    terminal::{
        EnterAlternateScreen, LeaveAlternateScreen, SetTitle, disable_raw_mode, enable_raw_mode,
    },
};
use futures::StreamExt;
use image::DynamicImage;
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    layout::Rect,
    widgets::{ListState, TableState},
};
use ratatui_image::{picker::Picker, protocol::StatefulProtocol};
use std::collections::{HashMap, HashSet};
use std::io;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Sidebar,
    Content,
    Filter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarEntry {
    NowPlaying,
    Recent,
    TopMusic,
    ReleaseRadar,
    LikedSongs,
    SavedAlbums,
    Search,
    Playlist(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchTab {
    Tracks,
    Albums,
    Artists,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecentTab {
    Tracks,
    Albums,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopTab {
    Tracks,
    Artists,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopRange {
    Short,
    Medium,
    Long,
}

impl TopRange {
    pub fn as_api(self) -> &'static str {
        match self {
            TopRange::Short => "short_term",
            TopRange::Medium => "medium_term",
            TopRange::Long => "long_term",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TopRange::Short => t!("4 semanas", "4 weeks"),
            TopRange::Medium => t!("6 meses", "6 months"),
            TopRange::Long => t!("Siempre", "All time"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewTabAction {
    Search(SearchTab),
    Recent(RecentTab),
    Top(TopTab),
    TopPeriod(TopRange),
}

#[derive(Debug, Clone)]
pub struct SearchResultsState {
    pub query: String,
    pub tab: SearchTab,
    pub tracks: Vec<SpotifyTrack>,
    pub albums: Vec<SpotifyAlbum>,
    pub artists: Vec<SpotifyArtist>,
}

struct PreviousView {
    mode: ContentMode,
    table: TableState,
    filter: String,
    sort: Option<(TrackColumn, bool)>,
    tracks: Vec<SpotifyTrack>,
    artist_albums: Vec<SpotifyAlbum>,
    focus: Focus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrackLink {
    Artist,
    Album,
}

#[derive(Debug, Clone)]
pub enum ContentMode {
    Tracks,
    Albums,
    Recent,
    TopMusic,
    ReleaseRadar,
    AlbumTracks { album: SpotifyAlbum },
    ArtistAlbums { artist: SpotifyArtist },
    SearchResults,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackColumn {
    Original,
    Favorite,
    Title,
    Artist,
    Album,
    Year,
    Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarAction {
    Queue,
    Lyrics,
    Filter,
    NewPlaylist,
    AddToPlaylist,
    EditPlaylist,
    Delete,
    Search,
    Refresh,
    NowPlayingFavorite,
    NowPlayingAddToPlaylist,
    PlaybackPrev,
    PlaybackToggle,
    PlaybackNext,
    ShuffleToggle,
    RepeatCycle,
    Devices,
    VolumeDown,
    VolumeUp,
    Help,
}

/// The queue can change from other devices, so the docked panel polls it.
const QUEUE_REFRESH: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Default)]
pub struct LayoutAreas {
    links: Vec<(Rect, TrackLink, bool)>,
    artist_choices: Vec<(Rect, usize)>,
    pub progress: Rect,
    pub player: Rect,
    pub headers: Vec<(Rect, TrackColumn)>,
    pub sidebar: Rect,
    /// Docked queue, only laid out in large windows.
    pub queue: Rect,
    /// Clickable tracks of whichever queue view is on top.
    queue_rows: Vec<(Rect, usize)>,
    pub filter: Rect,
    pub content: Rect,
    pub view_tabs: Vec<(Rect, ViewTabAction)>,
    pub buttons: Vec<(Rect, ToolbarAction)>,
}

#[derive(Debug, Clone)]
pub struct PlaylistFormState {
    pub editing_id: Option<String>,
    pub name: String,
    pub description: String,
    pub public: bool,
    pub active_field: usize, // 0 = name, 1 = description, 2 = public
}

#[derive(Debug, Clone)]
pub struct AddToPlaylistState {
    pub track_uris: Vec<String>,
    pub label: String,
    pub filter: String,
    pub selected: usize,
}

#[derive(Debug, Clone)]
pub enum DeleteTarget {
    Playlist {
        id: String,
        name: String,
    },
    PlaylistTrack {
        playlist_id: String,
        playlist_name: String,
        uri: String,
        title: String,
    },
    LikedTrack {
        uri: String,
        title: String,
    },
    SavedAlbum {
        uri: String,
        name: String,
    },
}

#[derive(Debug, Clone)]
pub struct DevicesModalState {
    pub devices: Vec<SpotifyDevice>,
    pub selected: usize,
}

#[derive(Debug, Clone)]
pub enum Modal {
    Artists(Vec<SpotifyArtist>, usize),
    Queue,
    Lyrics,
    CreateOrEditPlaylist(PlaylistFormState),
    AddToPlaylist(AddToPlaylistState),
    ConfirmDelete(DeleteTarget),
    SearchInput(String),
    Devices(DevicesModalState),
    Help,
}

#[derive(Debug, Clone)]
pub struct InspectorInfo {
    pub kind: String,
    pub title: String,
    pub subtitle: String,
    pub album_or_extra: String,
    pub meta_lines: Vec<String>,
    pub image_url: Option<String>,
}

pub enum AppEvent {
    QueueLoaded(u64, Result<Vec<SpotifyTrack>, String>),
    QueueJumped(Result<Option<CurrentlyPlaying>, String>),
    SeekError(String),
    ProfileLoaded(Result<UserProfile, String>),
    PlaylistsLoaded(Result<Vec<PlaylistSummary>, String>),
    TracksLoaded {
        source_key: String,
        result: Result<Vec<SpotifyTrack>, String>,
    },
    AlbumsLoaded {
        source_key: String,
        result: Result<Vec<SpotifyAlbum>, String>,
    },
    SearchLoaded {
        query: String,
        result: Result<SearchBundle, String>,
    },
    RecentLoaded(Result<(Vec<SpotifyTrack>, Vec<SpotifyAlbum>), String>),
    TopLoaded {
        range: TopRange,
        result: Result<(Vec<SpotifyTrack>, Vec<SpotifyArtist>), String>,
    },
    RadarLoaded(Result<Vec<SpotifyAlbum>, String>),
    NowPlayingLoaded(Option<CurrentlyPlaying>),
    DevicesLoaded(Result<Vec<SpotifyDevice>, String>),
    LikedStatusLoaded(Vec<(String, bool)>),
    CoverLoaded {
        url: String,
        image: Result<DynamicImage, String>,
    },
    MutationDone {
        message: String,
        refresh_playlists: bool,
        refresh_current: bool,
    },
    FallbackStepTrack(isize),
    MediaKey(MediaKeyAction),
    Error(String),
}

/// How many skips lead to `uri`. Picks the repeat nearest to where the user saw it.
fn skips_to(queue: &[SpotifyTrack], uri: &str, seen_at: usize) -> Option<usize> {
    (0..queue.len())
        .filter(|&i| queue[i].uri == uri)
        .min_by_key(|i| i.abs_diff(seen_at))
        .map(|i| i + 1)
}

/// Spotify can't jump to a queued track, so skip up to it: that keeps the playlist
/// or album going afterwards. If that fails, play the visible tracks explicitly.
async fn jump_in_queue(
    client: &SpotifyClient,
    device: Option<String>,
    target: &SpotifyTrack,
    seen_at: usize,
    uris: &[String],
    has_soloist: bool,
) -> Result<Option<CurrentlyPlaying>> {
    let did = client.resolve_device_id(device.as_deref()).await;
    // The queue on screen may be a few seconds old.
    let fresh = client.playback_queue().await.unwrap_or_default();
    if let Some(skips) = skips_to(&fresh, &target.uri, seen_at) {
        let mut skipped = true;
        for _ in 0..skips {
            if client.playback_next(did.as_deref()).await.is_err() {
                skipped = false;
                break;
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        if skipped {
            for wait in [450, 900] {
                tokio::time::sleep(Duration::from_millis(wait)).await;
                // Without an answer, trust the skips rather than restart playback.
                let Ok(cp) = client.get_currently_playing().await else {
                    return Ok(None);
                };
                let item = cp.as_ref().and_then(|c| c.item.as_ref());
                // Names too: Spotify may relink a track to another URI.
                if item.is_some_and(|t| {
                    t.uri == target.uri
                        || (t.name == target.name && t.artists_str() == target.artists_str())
                }) {
                    return Ok(cp);
                }
            }
        }
    }
    if let Err(e) = client.playback_play(did.as_deref(), None, None, Some(uris)).await {
        if !has_soloist {
            return Err(e);
        }
        let uri = target.uri.clone();
        tokio::task::spawn_blocking(move || {
            let _ = soloist::ctl_activate();
            soloist::ctl_play(Some(&uri))
        })
        .await??;
    }
    tokio::time::sleep(Duration::from_millis(450)).await;
    client.get_currently_playing().await
}

#[cfg(not(test))]
use crate::lang::save as save_language;
/// Tests must not touch the user's configuration.
#[cfg(test)]
fn save_language(_: Lang) -> Result<()> {
    Ok(())
}

pub struct App {
    pub client: SpotifyClient,
    pub tx: mpsc::UnboundedSender<AppEvent>,
    pub user: Option<UserProfile>,
    pub now_playing: Option<CurrentlyPlaying>,
    pub now_playing_fetched_at: Instant,
    bar_correction_ms: f64,
    pub soloist_state: SoloistState,
    pub preferred_device_id: Option<String>,
    pub current_volume: u8,
    pub shuffle_enabled: bool,
    pub repeat_mode: String, // "off", "context", "track"
    pub liked_status: HashMap<String, bool>,
    pub media_update_tx: Option<std::sync::mpsc::Sender<MediaUpdate>>,

    pub focus: Focus,
    pub playlists: Vec<PlaylistSummary>,
    pub sidebar_entries: Vec<SidebarEntry>,
    pub sidebar_state: ListState,
    pub active_sidebar: SidebarEntry,

    history: Vec<PreviousView>,
    pub content_mode: ContentMode,
    pub tracks: Vec<SpotifyTrack>,
    pub albums: Vec<SpotifyAlbum>,
    pub artist_albums: Vec<SpotifyAlbum>,
    pub recent_tab: RecentTab,
    pub recent_tracks: Vec<SpotifyTrack>,
    pub recent_albums: Vec<SpotifyAlbum>,
    pub top_tab: TopTab,
    pub top_range: TopRange,
    pub top_tracks: Vec<SpotifyTrack>,
    pub top_artists: Vec<SpotifyArtist>,
    pub radar_albums: Vec<SpotifyAlbum>,
    pub search_results: Option<SearchResultsState>,
    pub filter_query: String,
    pub table_state: TableState,

    pub modal: Option<Modal>,
    pub loading_count: usize,
    pub status_msg: String,
    pub status_is_error: bool,
    pub status_updated: Instant,

    pub picker: Picker,
    pub cover_cache: HashMap<String, DynamicImage>,
    pub cover_inflight: HashSet<String>,
    pub current_cover_url: Option<String>,
    pub current_cover_proto: Option<StatefulProtocol>,

    pub areas: LayoutAreas,
    sort: Option<(TrackColumn, bool)>,
    selection_tick: usize,
    selection_uri: Option<String>,
    player_tick: usize,
    queue_request: u64,
    queue: Option<Result<Vec<SpotifyTrack>, String>>,
    queue_cursor: usize,
    /// First visible track of the docked queue.
    queue_scroll: usize,
    /// When the docked queue should be fetched again.
    queue_due: Instant,
    queue_jumping: bool,
    lyrics: Result<lyrics::Lyrics, String>,
    pub should_quit: bool,
    pub spinner_tick: usize,
}

impl App {
    pub fn new(
        client: SpotifyClient,
        tx: mpsc::UnboundedSender<AppEvent>,
        picker: Picker,
        soloist_state: SoloistState,
        media_update_tx: Option<std::sync::mpsc::Sender<MediaUpdate>>,
    ) -> Self {
        let mut sidebar_state = ListState::default();
        sidebar_state.select(Some(4)); // Start on Liked Songs
        let mut table_state = TableState::default();
        table_state.select(Some(0));

        let mut app = Self {
            client,
            tx,
            user: None,
            now_playing: None,
            now_playing_fetched_at: Instant::now(),
            bar_correction_ms: 0.0,
            soloist_state,
            preferred_device_id: None,
            current_volume: 75,
            shuffle_enabled: false,
            repeat_mode: "off".to_string(),
            liked_status: HashMap::new(),
            media_update_tx,
            focus: Focus::Content,
            playlists: Vec::new(),
            sidebar_entries: vec![
                SidebarEntry::NowPlaying,
                SidebarEntry::Recent,
                SidebarEntry::TopMusic,
                SidebarEntry::ReleaseRadar,
                SidebarEntry::LikedSongs,
                SidebarEntry::SavedAlbums,
                SidebarEntry::Search,
            ],
            sidebar_state,
            active_sidebar: SidebarEntry::LikedSongs,
            history: Vec::new(),
            content_mode: ContentMode::Tracks,
            tracks: Vec::new(),
            albums: Vec::new(),
            artist_albums: Vec::new(),
            recent_tab: RecentTab::Tracks,
            recent_tracks: Vec::new(),
            recent_albums: Vec::new(),
            top_tab: TopTab::Tracks,
            top_range: TopRange::Short,
            top_tracks: Vec::new(),
            top_artists: Vec::new(),
            radar_albums: Vec::new(),
            search_results: None,
            filter_query: String::new(),
            table_state,
            modal: None,
            loading_count: 0,
            status_msg: t!("Cargando tu biblioteca de Spotify…", "Loading your Spotify library…").to_string(),
            status_is_error: false,
            status_updated: Instant::now(),
            picker,
            cover_cache: HashMap::new(),
            cover_inflight: HashSet::new(),
            current_cover_url: None,
            current_cover_proto: None,
            areas: LayoutAreas::default(),
            sort: None,
            selection_tick: 0,
            selection_uri: None,
            player_tick: 0,
            queue_request: 0,
            queue: None,
            queue_cursor: 0,
            queue_scroll: 0,
            queue_due: Instant::now(),
            queue_jumping: false,
            lyrics: Ok(Vec::new()),
            should_quit: false,
            spinner_tick: 0,
        };
        app.rebuild_sidebar();
        app
    }

    pub fn set_status(&mut self, msg: impl Into<String>, is_error: bool) {
        self.status_msg = msg.into();
        self.status_is_error = is_error;
        self.status_updated = Instant::now();
    }

    pub fn rebuild_sidebar(&mut self) {
        let mut entries = vec![
            SidebarEntry::NowPlaying,
            SidebarEntry::Recent,
            SidebarEntry::TopMusic,
            SidebarEntry::ReleaseRadar,
            SidebarEntry::LikedSongs,
            SidebarEntry::SavedAlbums,
            SidebarEntry::Search,
        ];
        for i in 0..self.playlists.len() {
            entries.push(SidebarEntry::Playlist(i));
        }
        self.sidebar_entries = entries;
        let max_idx = self.sidebar_entries.len().saturating_sub(1);
        let sel = self.sidebar_state.selected().unwrap_or(0).min(max_idx);
        self.sidebar_state.select(Some(sel));
    }

    pub fn current_source_key(&self) -> String {
        match &self.content_mode {
            ContentMode::AlbumTracks { album, .. } => {
                format!("album:{}", album.id.as_deref().unwrap_or(""))
            }
            ContentMode::ArtistAlbums { artist, .. } => {
                format!("artist:{}", artist.id.as_deref().unwrap_or(""))
            }
            ContentMode::SearchResults => "search".to_string(),
            ContentMode::Recent => "recent".to_string(),
            ContentMode::TopMusic => format!("top:{}", self.top_range.as_api()),
            ContentMode::ReleaseRadar => "radar".to_string(),
            ContentMode::Albums => "saved_albums".to_string(),
            ContentMode::Tracks => match self.active_sidebar {
                SidebarEntry::NowPlaying => "now_playing".to_string(),
                SidebarEntry::Recent => "recent".to_string(),
                SidebarEntry::TopMusic => format!("top:{}", self.top_range.as_api()),
                SidebarEntry::ReleaseRadar => "radar".to_string(),
                SidebarEntry::LikedSongs => "liked".to_string(),
                SidebarEntry::SavedAlbums => "saved_albums".to_string(),
                SidebarEntry::Search => "search".to_string(),
                SidebarEntry::Playlist(idx) => self
                    .playlists
                    .get(idx)
                    .map(|p| format!("pl:{}", p.id))
                    .unwrap_or_else(|| "none".to_string()),
            },
        }
    }

    pub fn load_initial(&mut self) {
        self.spawn_load_profile();
        self.spawn_load_playlists();
        self.spawn_load_liked();
        self.spawn_load_now_playing();
    }

    fn spawn_load_profile(&mut self) {
        self.loading_count += 1;
        let client = self.client.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let res = client.get_me().await.map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::ProfileLoaded(res));
        });
    }

    fn spawn_load_playlists(&mut self) {
        self.loading_count += 1;
        let client = self.client.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let res = client.list_playlists().await.map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::PlaylistsLoaded(res));
        });
    }

    fn spawn_load_liked(&mut self) {
        self.loading_count += 1;
        let client = self.client.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let res = client.list_liked_tracks(250).await.map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::TracksLoaded {
                source_key: "liked".to_string(),
                result: res,
            });
        });
    }

    fn spawn_load_saved_albums(&mut self) {
        self.loading_count += 1;
        let client = self.client.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let res = client.list_saved_albums(200).await.map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::AlbumsLoaded {
                source_key: "saved_albums".to_string(),
                result: res,
            });
        });
    }

    fn spawn_load_playlist_tracks(&mut self, playlist_id: String) {
        self.loading_count += 1;
        let client = self.client.clone();
        let tx = self.tx.clone();
        let key = format!("pl:{playlist_id}");
        tokio::spawn(async move {
            let res = client
                .get_playlist_tracks(&playlist_id)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::TracksLoaded {
                source_key: key,
                result: res,
            });
        });
    }

    fn spawn_load_album_tracks(&mut self, album: SpotifyAlbum) {
        self.loading_count += 1;
        let client = self.client.clone();
        let tx = self.tx.clone();
        let key = format!("album:{}", album.id.as_deref().unwrap_or(""));
        tokio::spawn(async move {
            let res = client
                .get_album_tracks(&album)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::TracksLoaded {
                source_key: key,
                result: res,
            });
        });
    }

    fn spawn_load_artist_albums(&mut self, artist: SpotifyArtist) {
        let Some(aid) = artist.id.clone() else {
            self.set_status(t!("Este grupo no tiene ID de Spotify.", "This artist has no Spotify ID."), true);
            return;
        };
        self.loading_count += 1;
        let client = self.client.clone();
        let tx = self.tx.clone();
        let key = format!("artist:{aid}");
        tokio::spawn(async move {
            let res = client
                .get_artist_albums(&aid, 30)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::AlbumsLoaded {
                source_key: key,
                result: res,
            });
        });
    }

    fn spawn_search(&mut self, query: String) {
        self.loading_count += 1;
        let client = self.client.clone();
        let tx = self.tx.clone();
        let q = query.clone();
        tokio::spawn(async move {
            let res = client
                .search_all_paginated(&q, 20)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::SearchLoaded {
                query: q,
                result: res,
            });
        });
    }

    fn spawn_load_recent(&mut self) {
        self.loading_count += 1;
        let client = self.client.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let res = client
                .list_recently_played(50)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::RecentLoaded(res));
        });
    }

    fn spawn_load_top(&mut self, range: TopRange) {
        self.loading_count += 1;
        let client = self.client.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let range_str = range.as_api();
            let (tr, ar) = tokio::join!(
                client.get_top_tracks(range_str, 50),
                client.get_top_artists(range_str, 25),
            );
            let res = match (tr, ar) {
                (Ok(tracks), Ok(artists)) => Ok((tracks, artists)),
                (Err(e), _) | (_, Err(e)) => Err(e.to_string()),
            };
            let _ = tx.send(AppEvent::TopLoaded { range, result: res });
        });
    }

    fn spawn_load_radar(&mut self) {
        self.loading_count += 1;
        let client = self.client.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let res = client
                .build_release_radar()
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::RadarLoaded(res));
        });
    }

    pub fn spawn_load_now_playing(&mut self) {
        let client = self.client.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            if let Ok(cp) = client.get_currently_playing().await {
                let _ = tx.send(AppEvent::NowPlayingLoaded(cp));
            }
        });
    }

    pub fn is_liked(&self, uri: &str) -> bool {
        *self.liked_status.get(uri).unwrap_or(&false)
    }

    pub fn is_now_playing_liked(&self) -> bool {
        self.now_playing_track()
            .map(|t| self.is_liked(&t.uri))
            .unwrap_or(false)
    }

    /// Si la canción en reproducción está en la tabla actual, la selecciona y sincroniza su portada.
    pub fn select_now_playing_in_table(&mut self) -> bool {
        if !self.is_showing_tracks() {
            return false;
        }
        let Some(np_uri) = self.now_playing_track().map(|t| t.uri.clone()) else {
            return false;
        };
        if np_uri.is_empty() {
            return false;
        }
        let indices = self.filtered_track_indices();
        let slice = self.active_tracks_slice();
        if let Some(pos) = indices
            .iter()
            .position(|&idx| slice.get(idx).map(|t| t.uri == np_uri).unwrap_or(false))
        {
            self.table_state.select(Some(pos));
            self.sync_cover_for_selection();
            return true;
        }
        false
    }

    pub fn spawn_check_liked(&self, uris: Vec<String>, force: bool) {
        let to_check: Vec<String> = uris
            .into_iter()
            .filter(|u| u.starts_with("spotify:track:"))
            .filter(|u| force || !self.liked_status.contains_key(u))
            .collect();
        if to_check.is_empty() {
            return;
        }
        let client = self.client.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            if let Ok(pairs) = client.check_library_contains(&to_check).await {
                let _ = tx.send(AppEvent::LikedStatusLoaded(pairs));
            }
        });
    }

    pub fn now_playing_track(&self) -> Option<&SpotifyTrack> {
        self.now_playing.as_ref().and_then(|cp| cp.item.as_ref())
    }

    // Terminal tab title. Control characters are dropped so a track name can't inject escape codes.
    fn terminal_title(&self) -> String {
        let Some((cp, track)) = self.now_playing.as_ref().and_then(|cp| Some((cp, cp.item.as_ref()?))) else {
            return "♫ Surco".into();
        };
        // U+FE0E asks for the text glyph instead of the emoji.
        let icon = if cp.is_playing { "♫" } else { "⏸\u{fe0e}" };
        format!("{icon} {} · {}", track.name, track.artists_str())
            .chars()
            .filter(|c| !c.is_control())
            .collect()
    }

    pub fn now_playing_progress_ms(&self) -> u64 {
        let Some(cp) = &self.now_playing else {
            return 0;
        };
        let base = cp.progress_ms.unwrap_or(0);
        let duration = cp.item.as_ref().map(|t| t.duration_ms).unwrap_or(0);
        if cp.is_playing {
            let elapsed = self.now_playing_fetched_at.elapsed().as_millis() as u64;
            if duration > 0 {
                (base + elapsed).min(duration)
            } else {
                base + elapsed
            }
        } else {
            base
        }
    }

    // Ease small polling discrepancies only for the bar. Lyrics and time stay exact.
    fn bar_position_ms(&self, progress_ms: u64) -> f64 {
        let elapsed = self.now_playing_fetched_at.elapsed().as_secs_f64();
        progress_ms as f64 + self.bar_correction_ms * (1.0 - elapsed / 2.0).max(0.0)
    }

    fn now_playing_inspector(&self) -> InspectorInfo {
        if let Some(cp) = &self.now_playing {
            if let Some(track) = &cp.item {
                let state_str = if cp.is_playing {
                    t!("\u{f040a} Reproduciendo", "\u{f040a} Playing")
                } else {
                    t!("\u{f03e4} En pausa", "\u{f03e4} Paused")
                };
                let prog = crate::models::format_duration(self.now_playing_progress_ms());
                let mut meta = vec![
                    tf!("Estado: {state_str} ({prog} / {})", "Status: {state_str} ({prog} / {})", track.duration_str()),
                    tf!("Autor: {}", "Artist: {}", track.artists_str()),
                    tf!("Disco: {}", "Album: {}", track.album_name()),
                    tf!("Año: {}", "Year: {}", track.release_date().unwrap_or("—")),
                    if self.is_liked(&track.uri) {
                        t!("Favoritos: \u{f02d1} En Canciones que te gustan", "Favorites: \u{f02d1} In Liked Songs").into()
                    } else {
                        t!("Favoritos: \u{f02d5} No guardada ([f] añadir)", "Favorites: \u{f02d5} Not saved ([f] add)").into()
                    },
                    t!("[f] Favorito (alternar)  ·  [A] Añadir a lista", "[f] Toggle favorite  ·  [A] Add to playlist").into(),
                ];
                if track.explicit {
                    meta.push(t!("Etiqueta: Explícita [E]", "Label: Explicit [E]").into());
                }
                return InspectorInfo {
                    kind: t!("SONANDO AHORA", "NOW PLAYING").into(),
                    title: track.name.clone(),
                    subtitle: track.artists_str(),
                    album_or_extra: format!("{} ({})", track.album_name(), track.release_year()),
                    meta_lines: meta,
                    image_url: track.best_image_url().map(str::to_string),
                };
            }
        }
        InspectorInfo {
            kind: t!("SONANDO AHORA", "NOW PLAYING").into(),
            title: t!("Sin reproducción activa", "Nothing playing").into(),
            subtitle: t!("Abre Spotify en cualquier dispositivo", "Open Spotify on any device").into(),
            album_or_extra: String::new(),
            meta_lines: vec![
                t!("Se actualiza automáticamente cada 5 s", "Updates automatically every 5 s").into(),
                t!("[Espacio] Reanudar · [r] Recargar", "[Space] Resume · [r] Reload").into(),
            ],
            image_url: None,
        }
    }

    pub fn active_tracks_slice(&self) -> &[SpotifyTrack] {
        match self.content_mode {
            ContentMode::SearchResults => self
                .search_results
                .as_ref()
                .map(|s| s.tracks.as_slice())
                .unwrap_or(&[]),
            ContentMode::Recent => &self.recent_tracks,
            ContentMode::TopMusic => &self.top_tracks,
            _ => &self.tracks,
        }
    }

    pub fn active_albums_slice(&self) -> &[SpotifyAlbum] {
        match self.content_mode {
            ContentMode::SearchResults => self
                .search_results
                .as_ref()
                .map(|s| s.albums.as_slice())
                .unwrap_or(&[]),
            ContentMode::Recent => &self.recent_albums,
            ContentMode::ReleaseRadar => &self.radar_albums,
            ContentMode::ArtistAlbums { .. } => &self.artist_albums,
            _ => &self.albums,
        }
    }

    pub fn active_artists_slice(&self) -> &[SpotifyArtist] {
        match self.content_mode {
            ContentMode::SearchResults => self
                .search_results
                .as_ref()
                .map(|s| s.artists.as_slice())
                .unwrap_or(&[]),
            ContentMode::TopMusic => &self.top_artists,
            _ => &[],
        }
    }

    pub fn filtered_track_indices(&self) -> Vec<usize> {
        let slice = self.active_tracks_slice();
        let q = self.filter_query.trim().to_lowercase();
        let mut indices: Vec<_> = (0..slice.len())
            .filter(|&i| {
                let t = &slice[i];
                q.is_empty()
                    || t.name.to_lowercase().contains(&q)
                    || t.artists_str().to_lowercase().contains(&q)
                    || t.album_name().to_lowercase().contains(&q)
                    || t.release_year().contains(&q)
            })
            .collect();
        if let Some((column, descending)) = self.sort {
            use TrackColumn::*;
            match column {
                Original => {}
                Favorite => indices.sort_by_key(|&i| !self.is_liked(&slice[i].uri)),
                Duration => indices.sort_by_key(|&i| slice[i].duration_ms),
                Title => indices.sort_by_cached_key(|&i| slice[i].name.to_lowercase()),
                Artist => indices.sort_by_cached_key(|&i| slice[i].artists_str().to_lowercase()),
                Album => indices.sort_by_cached_key(|&i| slice[i].album_name().to_lowercase()),
                Year => indices.sort_by_cached_key(|&i| slice[i].release_year()),
            }
            if descending {
                indices.reverse();
            }
        }
        indices
    }

    fn sort_tracks(&mut self, column: TrackColumn) {
        let selected = self
            .table_state
            .selected()
            .and_then(|pos| self.filtered_track_indices().get(pos).copied());
        self.sort = match (column, self.sort) {
            (TrackColumn::Original, _) => None,
            (_, Some((prev, true))) if prev == column => None,
            (_, Some((prev, false))) if prev == column => Some((column, true)),
            _ => Some((column, false)),
        };
        let pos =
            selected.and_then(|idx| self.filtered_track_indices().iter().position(|&i| i == idx));
        self.table_state.select(pos);
        self.focus = Focus::Content;
    }

    fn refresh_panel(&mut self) {
        match self.modal {
            Some(Modal::Queue) => {
                self.queue = None;
                self.queue_cursor = 0;
                self.spawn_load_queue();
            }
            Some(Modal::Lyrics) => {
                self.lyrics = self
                    .now_playing_track()
                    .ok_or_else(|| t!("Sin reproducción activa", "Nothing playing").to_string())
                    .and_then(|t| lyrics::load(t).map_err(|e| e.to_string()));
            }
            _ => {}
        }
    }

    fn spawn_load_queue(&mut self) {
        self.queue_request += 1;
        self.queue_due = Instant::now() + QUEUE_REFRESH;
        let id = self.queue_request;
        let client = self.client.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = client.playback_queue().await.map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::QueueLoaded(id, result));
        });
    }

    fn queue_row_at(&self, col: u16, row: u16) -> Option<usize> {
        self.areas
            .queue_rows
            .iter()
            .find(|(rect, _)| rect_contains(*rect, col, row))
            .map(|&(_, i)| i)
    }

    /// Plays a queued track, keeping what comes after it.
    fn play_queue_track(&mut self, index: usize) {
        let Some(Ok(tracks)) = &self.queue else { return };
        let Some(target) = tracks.get(index).filter(|t| !t.uri.is_empty()).cloned() else {
            return;
        };
        // Overlapping jumps would add up their skips.
        if self.queue_jumping {
            return;
        }
        let mut uris = vec![target.uri.clone()];
        uris.extend(
            tracks[index + 1..]
                .iter()
                .filter(|t| t.uri.starts_with("spotify:track:"))
                .map(|t| t.uri.clone()),
        );
        self.queue_jumping = true;
        self.loading_count += 1;
        self.set_status(tf!("Saltando a «{}»…", "Skipping to “{}”…", target.name), false);
        let client = self.client.clone();
        let tx = self.tx.clone();
        let pref = self.preferred_device_id.clone();
        let has_soloist = matches!(
            self.soloist_state,
            SoloistState::ManagedRunning | SoloistState::ExternalRunning
        );
        tokio::spawn(async move {
            let result = jump_in_queue(&client, pref, &target, index, &uris, has_soloist)
                .await
                .map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::QueueJumped(result));
        });
    }

    fn docked_queue_needs_refresh(&self) -> bool {
        !self.areas.queue.is_empty()
            && !matches!(self.modal, Some(Modal::Queue))
            && self.now_playing_track().is_some()
            && Instant::now() >= self.queue_due
    }

    fn move_queue(&mut self, delta: isize) {
        if let Some(Ok(tracks)) = &self.queue {
            self.queue_cursor = self
                .queue_cursor
                .saturating_add_signed(delta)
                .min(tracks.len().saturating_sub(1));
        }
    }

    pub fn filtered_album_indices(&self) -> Vec<usize> {
        let slice = self.active_albums_slice();
        let q = self.filter_query.trim().to_lowercase();
        if q.is_empty() {
            return (0..slice.len()).collect();
        }
        slice
            .iter()
            .enumerate()
            .filter(|(_, a)| {
                a.name.to_lowercase().contains(&q)
                    || a.artists_str().to_lowercase().contains(&q)
                    || a.release_year().contains(&q)
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub fn filtered_artist_indices(&self) -> Vec<usize> {
        let slice = self.active_artists_slice();
        let q = self.filter_query.trim().to_lowercase();
        if q.is_empty() {
            return (0..slice.len()).collect();
        }
        slice
            .iter()
            .enumerate()
            .filter(|(_, a)| a.name.to_lowercase().contains(&q))
            .map(|(i, _)| i)
            .collect()
    }

    pub fn is_showing_tracks(&self) -> bool {
        match self.content_mode {
            ContentMode::Tracks | ContentMode::AlbumTracks { .. } => true,
            ContentMode::Recent => self.recent_tab == RecentTab::Tracks,
            ContentMode::TopMusic => self.top_tab == TopTab::Tracks,
            ContentMode::SearchResults => self
                .search_results
                .as_ref()
                .map(|s| s.tab == SearchTab::Tracks)
                .unwrap_or(true),
            ContentMode::Albums | ContentMode::ArtistAlbums { .. } | ContentMode::ReleaseRadar => {
                false
            }
        }
    }

    pub fn is_showing_albums(&self) -> bool {
        match self.content_mode {
            ContentMode::Albums | ContentMode::ArtistAlbums { .. } | ContentMode::ReleaseRadar => {
                true
            }
            ContentMode::Recent => self.recent_tab == RecentTab::Albums,
            ContentMode::SearchResults => self
                .search_results
                .as_ref()
                .map(|s| s.tab == SearchTab::Albums)
                .unwrap_or(false),
            _ => false,
        }
    }

    pub fn is_showing_artists(&self) -> bool {
        match self.content_mode {
            ContentMode::TopMusic => self.top_tab == TopTab::Artists,
            ContentMode::SearchResults => self
                .search_results
                .as_ref()
                .map(|s| s.tab == SearchTab::Artists)
                .unwrap_or(false),
            _ => false,
        }
    }

    pub fn selected_track(&self) -> Option<&SpotifyTrack> {
        if !self.is_showing_tracks() {
            return None;
        }
        let indices = self.filtered_track_indices();
        let pos = self.table_state.selected()?;
        let real_idx = *indices.get(pos)?;
        self.active_tracks_slice().get(real_idx)
    }

    pub fn selected_album(&self) -> Option<&SpotifyAlbum> {
        if !self.is_showing_albums() {
            return None;
        }
        let indices = self.filtered_album_indices();
        let pos = self.table_state.selected()?;
        let real_idx = *indices.get(pos)?;
        self.active_albums_slice().get(real_idx)
    }

    pub fn selected_artist(&self) -> Option<&SpotifyArtist> {
        if !self.is_showing_artists() {
            return None;
        }
        let indices = self.filtered_artist_indices();
        let pos = self.table_state.selected()?;
        let real_idx = *indices.get(pos)?;
        self.active_artists_slice().get(real_idx)
    }

    pub fn highlighted_sidebar_playlist(&self) -> Option<&PlaylistSummary> {
        let idx = self.sidebar_state.selected()?;
        match self.sidebar_entries.get(idx)? {
            SidebarEntry::Playlist(pi) => self.playlists.get(*pi),
            _ => None,
        }
    }

    pub fn active_playlist(&self) -> Option<&PlaylistSummary> {
        match self.active_sidebar {
            SidebarEntry::Playlist(pi) => self.playlists.get(pi),
            _ => None,
        }
    }

    pub fn writable_playlists(&self) -> Vec<&PlaylistSummary> {
        let uid = self.user.as_ref().map(|u| u.id.as_str()).unwrap_or("");
        self.playlists
            .iter()
            .filter(|p| uid.is_empty() || p.is_writable_by(uid))
            .collect()
    }

    pub fn apply_view_tab(&mut self, action: ViewTabAction) {
        match action {
            ViewTabAction::Search(tab) => self.set_search_tab(tab),
            ViewTabAction::Recent(tab) => {
                if self.recent_tab != tab {
                    self.recent_tab = tab;
                    self.filter_query.clear();
                    let len = self.visible_content_len();
                    self.table_state.select(if len > 0 { Some(0) } else { None });
                    self.sync_cover_for_selection();
                }
            }
            ViewTabAction::Top(tab) => {
                if self.top_tab != tab {
                    self.top_tab = tab;
                    self.filter_query.clear();
                    let len = self.visible_content_len();
                    self.table_state.select(if len > 0 { Some(0) } else { None });
                    self.sync_cover_for_selection();
                }
            }
            ViewTabAction::TopPeriod(range) => {
                if self.top_range != range {
                    self.top_range = range;
                    self.filter_query.clear();
                    self.set_status(tf!("Cargando Top ({})…", "Loading Top ({})…", range.label()), false);
                    self.spawn_load_top(range);
                }
            }
        }
    }

    pub fn set_search_tab(&mut self, tab: SearchTab) {
        if let Some(ref mut sr) = self.search_results {
            if sr.tab != tab {
                sr.tab = tab;
                self.filter_query.clear();
                let len = self.visible_content_len();
                self.table_state.select(if len > 0 { Some(0) } else { None });
                self.sync_cover_for_selection();
                self.publish_os_now_playing();
            }
        }
    }

    pub fn inspector_info(&self) -> InspectorInfo {
        if self.focus == Focus::Sidebar {
            if let Some(sel) = self.sidebar_state.selected() {
                if let Some(entry) = self.sidebar_entries.get(sel) {
                    match entry {
                        SidebarEntry::NowPlaying => {
                            return self.now_playing_inspector();
                        }
                        SidebarEntry::Recent => {
                            let img = self
                                .recent_tracks
                                .first()
                                .and_then(|t| t.best_image_url())
                                .map(str::to_string);
                            return InspectorInfo {
                                kind: t!("EXPLORAR", "EXPLORE").into(),
                                title: t!("Recientes", "Recent").into(),
                                subtitle: t!("Tu historial reciente", "Your recent history").into(),
                                album_or_extra: t!("Canciones y álbumes escuchados", "Songs and albums you played").into(),
                                meta_lines: vec![
                                    t!("Pestañas [1] Canciones · [2] Álbumes", "Tabs [1] Songs · [2] Albums").into(),
                                    t!("Pulsa Enter para abrir", "Press Enter to open").into(),
                                ],
                                image_url: img,
                            };
                        }
                        SidebarEntry::TopMusic => {
                            let img = self
                                .top_artists
                                .first()
                                .and_then(|a| a.best_image_url())
                                .or_else(|| self.top_tracks.first().and_then(|t| t.best_image_url()))
                                .map(str::to_string);
                            return InspectorInfo {
                                kind: t!("EXPLORAR", "EXPLORE").into(),
                                title: t!("Top música", "Top music").into(),
                                subtitle: tf!("Periodo: {}", "Period: {}", self.top_range.label()),
                                album_or_extra: t!("Tus canciones y grupos más escuchados", "Your most played songs and artists").into(),
                                meta_lines: vec![
                                    t!("[1] Canciones · [2] Grupos", "[1] Songs · [2] Artists").into(),
                                    t!("[3] 4 sem. · [4] 6 meses · [5] Siempre", "[3] 4 weeks · [4] 6 months · [5] All time").into(),
                                ],
                                image_url: img,
                            };
                        }
                        SidebarEntry::ReleaseRadar => {
                            let img = self
                                .radar_albums
                                .first()
                                .and_then(|a| a.best_image_url())
                                .map(str::to_string);
                            return InspectorInfo {
                                kind: t!("RADAR PROPIO", "YOUR RADAR").into(),
                                title: t!("Radar de novedades", "New releases").into(),
                                subtitle: t!("Últimos lanzamientos de tus grupos", "Latest releases from your artists").into(),
                                album_or_extra: t!("Ordenados del más reciente al más antiguo", "Newest first").into(),
                                meta_lines: vec![
                                    t!("Pulsa Enter sobre un disco/single", "Press Enter on an album/single").into(),
                                    t!("para ver y reproducir sus temas", "to see and play its tracks").into(),
                                ],
                                image_url: img,
                            };
                        }
                        SidebarEntry::LikedSongs => {
                            let img = if matches!(self.active_sidebar, SidebarEntry::LikedSongs) {
                                self.tracks
                                    .first()
                                    .and_then(|t| t.best_image_url())
                                    .map(str::to_string)
                            } else {
                                None
                            };
                            return InspectorInfo {
                                kind: t!("BIBLIOTECA", "LIBRARY").into(),
                                title: t!("Canciones que te gustan", "Liked Songs").into(),
                                subtitle: self
                                    .user
                                    .as_ref()
                                    .map(|u| u.name().to_string())
                                    .unwrap_or_else(|| t!("Tu cuenta", "Your account").into()),
                                album_or_extra: t!("Colección personal \u{f02d1}", "Personal collection \u{f02d1}").into(),
                                meta_lines: vec![
                                    t!("Pulsa Enter para abrir", "Press Enter to open").into(),
                                    t!("Usa / para filtrar canciones", "Use / to filter songs").into(),
                                ],
                                image_url: img,
                            };
                        }
                        SidebarEntry::SavedAlbums => {
                            let img = self
                                .albums
                                .first()
                                .and_then(|a| a.best_image_url())
                                .map(str::to_string);
                            return InspectorInfo {
                                kind: t!("BIBLIOTECA", "LIBRARY").into(),
                                title: t!("Álbumes guardados", "Saved albums").into(),
                                subtitle: tf!("{} álbumes", "{} albums", self.albums.len()),
                                album_or_extra: t!("Discografía guardada", "Saved albums").into(),
                                meta_lines: vec![
                                    t!("Pulsa Enter para ver discos", "Press Enter to see the albums").into(),
                                    t!("Abre cualquier disco para ver sus temas", "Open any album to see its tracks").into(),
                                ],
                                image_url: img,
                            };
                        }
                        SidebarEntry::Search => {
                            return InspectorInfo {
                                kind: t!("CATÁLOGO SPOTIFY", "SPOTIFY CATALOG").into(),
                                title: t!("Buscar en Spotify", "Search Spotify").into(),
                                subtitle: t!("Canciones · Álbumes · Grupos", "Songs · Albums · Artists").into(),
                                album_or_extra: t!("Pulsa s o Enter para buscar", "Press s or Enter to search").into(),
                                meta_lines: vec![
                                    t!("Pestañas [1] [2] [3] para cambiar tipo", "Tabs [1] [2] [3] to switch type").into(),
                                    t!("Pulsa [a] para añadir a tus listas", "Press [a] to add to your playlists").into(),
                                ],
                                image_url: None,
                            };
                        }
                        SidebarEntry::Playlist(pi) => {
                            if let Some(pl) = self.playlists.get(*pi) {
                                let vis = match pl.public {
                                    Some(true) => t!("Pública", "Public"),
                                    Some(false) => t!("Privada", "Private"),
                                    None => "Playlist",
                                };
                                let mut meta = vec![
                                    tf!("Propietario: {}", "Owner: {}", pl.owner.name()),
                                    tf!("Canciones: {}  ·  {}", "Songs: {}  ·  {}", pl.total_tracks(), vis),
                                ];
                                let desc = pl.clean_description();
                                if !desc.is_empty() {
                                    meta.push(desc);
                                }
                                return InspectorInfo {
                                    kind: "PLAYLIST".into(),
                                    title: pl.name.clone(),
                                    subtitle: pl.owner.name().to_string(),
                                    album_or_extra: tf!("{} canciones · {}", "{} songs · {}",
                                        pl.total_tracks(),
                                        vis
                                    ),
                                    meta_lines: meta,
                                    image_url: pl.best_image_url().map(str::to_string),
                                };
                            }
                        }
                    }
                }
            }
        }

        if self.is_showing_artists() {
            if let Some(artist) = self.selected_artist() {
                return InspectorInfo {
                    kind: t!("GRUPO / ARTISTA", "ARTIST").into(),
                    title: artist.name.clone(),
                    subtitle: t!("Artista en Spotify", "Artist on Spotify").into(),
                    album_or_extra: t!("Pulsa Enter para ver sus discos", "Press Enter to see their albums").into(),
                    meta_lines: vec![
                        t!("Enter: explorar discografía", "Enter: browse discography").into(),
                        t!("1/2/3: cambiar pestaña", "1/2/3: switch tab").into(),
                    ],
                    image_url: artist.best_image_url().map(str::to_string),
                };
            }
        } else if self.is_showing_albums() {
            if let Some(album) = self.selected_album() {
                let mut meta = vec![
                    tf!("Artista: {}", "Artist: {}", album.artists_str()),
                    tf!("Año: {}", "Year: {}",
                        album
                            .release_date
                            .as_deref()
                            .unwrap_or("—")
                    ),
                ];
                if let Some(total) = album.total_tracks {
                    meta.push(tf!("Pistas: {total}", "Tracks: {total}"));
                }
                meta.push(t!("Enter: abrir canciones · [a]: guardar", "Enter: open songs · [a]: save").into());
                return InspectorInfo {
                    kind: t!("ÁLBUM", "ALBUM").into(),
                    title: album.name.clone(),
                    subtitle: album.artists_str(),
                    album_or_extra: tf!("Año {}", "Year {}", album.release_year()),
                    meta_lines: meta,
                    image_url: album.best_image_url().map(str::to_string),
                };
            }
        } else if let Some(track) = self.selected_track() {
            let mut meta = vec![
                tf!("Autor: {}", "Artist: {}", track.artists_str()),
                tf!("Disco: {}", "Album: {}", track.album_name()),
                tf!("Año: {}", "Year: {}", track.release_date().unwrap_or("—")),
                tf!("Duración: {}", "Length: {}", track.duration_str()),
            ];
            if self.is_liked(&track.uri) {
                meta.push(t!("Favoritos: \u{f02d1} En Canciones que te gustan", "Favorites: \u{f02d1} In Liked Songs").into());
            }
            if track.explicit {
                meta.push(t!("Etiqueta: Explícita [E]", "Label: Explicit [E]").into());
            }
            return InspectorInfo {
                kind: t!("CANCIÓN", "SONG").into(),
                title: track.name.clone(),
                subtitle: track.artists_str(),
                album_or_extra: format!("{} ({})", track.album_name(), track.release_year()),
                meta_lines: meta,
                image_url: track.best_image_url().map(str::to_string),
            };
        }

        InspectorInfo {
            kind: "SURCO".into(),
            title: t!("Sin selección", "Nothing selected").into(),
            subtitle: t!("Navega con ↑/↓ o ratón", "Browse with ↑/↓ or the mouse").into(),
            album_or_extra: String::new(),
            meta_lines: vec![t!("Pulsa ? para ver todos los atajos", "Press ? to see all shortcuts").into()],
            image_url: None,
        }
    }

    pub fn sync_cover_for_selection(&mut self) {
        let desired = self.inspector_info().image_url;
        if desired == self.current_cover_url {
            return;
        }
        self.current_cover_url = desired.clone();

        match desired {
            None => {
                self.current_cover_proto = None;
            }
            Some(url) => {
                if let Some(img) = self.cover_cache.get(&url) {
                    self.current_cover_proto = Some(self.picker.new_resize_protocol(img.clone()));
                } else {
                    self.current_cover_proto = None;
                    if !self.cover_inflight.contains(&url) {
                        self.cover_inflight.insert(url.clone());
                        let client = self.client.clone();
                        let tx = self.tx.clone();
                        tokio::spawn(async move {
                            let res = match client.fetch_cover_bytes(&url).await {
                                Ok(bytes) => tokio::task::spawn_blocking(move || {
                                    image::load_from_memory(&bytes)
                                        .map_err(|e| tf!("Error decodificando imagen: {e}", "Could not decode image: {e}"))
                                })
                                .await
                                .unwrap_or_else(|e| Err(e.to_string())),
                                Err(e) => Err(e.to_string()),
                            };
                            let _ = tx.send(AppEvent::CoverLoaded { url, image: res });
                        });
                    }
                }
            }
        }
    }

    pub fn activate_sidebar_selection(&mut self) {
        let Some(sel) = self.sidebar_state.selected() else {
            return;
        };
        let Some(entry) = self.sidebar_entries.get(sel).cloned() else {
            return;
        };
        self.history.clear();
        self.active_sidebar = entry.clone();
        self.filter_query.clear();
        self.table_state.select(Some(0));

        match entry {
            SidebarEntry::NowPlaying => {
                self.spawn_load_now_playing();
                if let Some(track) = self.now_playing_track().cloned() {
                    self.content_mode = ContentMode::Tracks;
                    self.tracks = vec![track];
                    self.table_state.select(Some(0));
                    self.set_status(
                        t!("Mostrando la canción en reproducción ([f] Favoritos · [A] Añadir a lista).", "Showing the song that is playing ([f] Favorite · [A] Add to playlist)."),
                        false,
                    );
                } else {
                    self.content_mode = ContentMode::Tracks;
                    self.tracks.clear();
                    self.table_state.select(None);
                    self.set_status(t!("No hay ninguna canción sonando ahora en Spotify.", "Nothing is playing on Spotify right now."), false);
                }
            }
            SidebarEntry::Recent => {
                self.content_mode = ContentMode::Recent;
                self.set_status(t!("Cargando historial reciente…", "Loading recent history…"), false);
                self.spawn_load_recent();
                self.focus = Focus::Content;
            }
            SidebarEntry::TopMusic => {
                self.content_mode = ContentMode::TopMusic;
                let range = self.top_range;
                self.set_status(tf!("Cargando tu Top música ({})…", "Loading your top music ({})…", range.label()), false);
                self.spawn_load_top(range);
                self.focus = Focus::Content;
            }
            SidebarEntry::ReleaseRadar => {
                self.content_mode = ContentMode::ReleaseRadar;
                if self.radar_albums.is_empty() {
                    self.set_status(t!("Construyendo tu Radar de novedades con tus grupos top…", "Finding new releases from your top artists…"), false);
                    self.spawn_load_radar();
                } else {
                    self.table_state.select(Some(0));
                    self.set_status(
                        tf!("{} lanzamientos en tu Radar (pulsa r para actualizar).", "{} new releases (press r to refresh).",
                            self.radar_albums.len()
                        ),
                        false,
                    );
                }
                self.focus = Focus::Content;
            }
            SidebarEntry::LikedSongs => {
                self.content_mode = ContentMode::Tracks;
                self.tracks.clear();
                self.set_status(t!("Cargando Canciones que te gustan…", "Loading Liked Songs…"), false);
                self.spawn_load_liked();
                self.focus = Focus::Content;
            }
            SidebarEntry::SavedAlbums => {
                self.content_mode = ContentMode::Albums;
                self.albums.clear();
                self.set_status(t!("Cargando Álbumes guardados…", "Loading saved albums…"), false);
                self.spawn_load_saved_albums();
                self.focus = Focus::Content;
            }
            SidebarEntry::Search => {
                if self.search_results.is_some() {
                    self.content_mode = ContentMode::SearchResults;
                    self.focus = Focus::Content;
                    let len = self.visible_content_len();
                    self.table_state.select(if len > 0 { Some(0) } else { None });
                } else {
                    self.modal = Some(Modal::SearchInput(String::new()));
                }
            }
            SidebarEntry::Playlist(pi) => {
                if let Some(pl) = self.playlists.get(pi).cloned() {
                    self.content_mode = ContentMode::Tracks;
                    self.tracks.clear();
                    self.set_status(tf!("Cargando «{}»…", "Loading “{}”…", pl.name), false);
                    self.spawn_load_playlist_tracks(pl.id);
                    self.focus = Focus::Content;
                }
            }
        }
        self.sync_cover_for_selection();
    }

    pub fn reload_current_view(&mut self) {
        match &self.content_mode {
            ContentMode::AlbumTracks { album, .. } => {
                let a = album.clone();
                self.spawn_load_album_tracks(a);
            }
            ContentMode::ArtistAlbums { artist, .. } => {
                let ar = artist.clone();
                self.spawn_load_artist_albums(ar);
            }
            ContentMode::SearchResults => {
                if let Some(sr) = &self.search_results {
                    let q = sr.query.clone();
                    self.spawn_search(q);
                }
            }
            ContentMode::Recent => self.spawn_load_recent(),
            ContentMode::TopMusic => {
                let r = self.top_range;
                self.spawn_load_top(r);
            }
            ContentMode::ReleaseRadar => self.spawn_load_radar(),
            ContentMode::Albums => self.spawn_load_saved_albums(),
            ContentMode::Tracks => match self.active_sidebar {
                SidebarEntry::LikedSongs => self.spawn_load_liked(),
                SidebarEntry::Playlist(pi) => {
                    if let Some(pl) = self.playlists.get(pi).cloned() {
                        self.spawn_load_playlist_tracks(pl.id);
                    }
                }
                _ => {}
            },
        }
    }

    pub fn trigger_action(&mut self, action: ToolbarAction) {
        match action {
            ToolbarAction::Help => self.modal = Some(Modal::Help),
            ToolbarAction::Queue | ToolbarAction::Lyrics => {
                self.modal = Some(if action == ToolbarAction::Queue {
                    Modal::Queue
                } else {
                    Modal::Lyrics
                });
                self.refresh_panel();
            }
            ToolbarAction::Filter => {
                self.focus = Focus::Filter;
            }
            ToolbarAction::NewPlaylist => {
                self.modal = Some(Modal::CreateOrEditPlaylist(PlaylistFormState {
                    editing_id: None,
                    name: String::new(),
                    description: String::new(),
                    public: false,
                    active_field: 0,
                }));
            }
            ToolbarAction::EditPlaylist => {
                let target = if self.focus == Focus::Sidebar {
                    self.highlighted_sidebar_playlist().cloned()
                } else {
                    self.active_playlist().cloned()
                };
                if let Some(pl) = target {
                    self.modal = Some(Modal::CreateOrEditPlaylist(PlaylistFormState {
                        editing_id: Some(pl.id.clone()),
                        name: pl.name.clone(),
                        description: pl.clean_description(),
                        public: pl.public.unwrap_or(false),
                        active_field: 0,
                    }));
                } else {
                    self.set_status(t!("Selecciona una playlist para editarla.", "Select a playlist to edit it."), true);
                }
            }
            ToolbarAction::AddToPlaylist => {
                if self.is_showing_artists() {
                    self.set_status(t!("Pulsa Enter sobre el grupo para ver sus álbumes y canciones.", "Press Enter on the artist to see their albums and songs."), false);
                } else if self.is_showing_albums() {
                    if let Some(album) = self.selected_album().cloned() {
                        if let Some(uri) = album.uri.clone() {
                            let client = self.client.clone();
                            let tx = self.tx.clone();
                            let name = album.name.clone();
                            self.loading_count += 1;
                            self.set_status(tf!("Guardando álbum «{name}» en tu biblioteca…", "Saving album “{name}” to your library…"), false);
                            tokio::spawn(async move {
                                match client.save_to_library(&[uri]).await {
                                    Ok(()) => {
                                        let _ = tx.send(AppEvent::MutationDone {
                                            message: tf!("✓ Álbum «{name}» guardado en Álbumes guardados (pulsa Enter para abrir sus pistas).", "✓ Album “{name}” saved to Saved albums (press Enter to open its tracks)."),
                                            refresh_playlists: false,
                                            refresh_current: false,
                                        });
                                    }
                                    Err(e) => {
                                        let _ = tx.send(AppEvent::Error(e.to_string()));
                                    }
                                }
                            });
                        }
                    } else {
                        self.set_status(t!("No hay álbum seleccionado.", "No album selected."), true);
                    }
                } else if let Some(track) = self.selected_track().cloned() {
                    if track.uri.is_empty() {
                        self.set_status(t!("Esta pista local no se puede añadir vía API.", "This local track can't be added through the API."), true);
                        return;
                    }
                    self.modal = Some(Modal::AddToPlaylist(AddToPlaylistState {
                        track_uris: vec![track.uri.clone()],
                        label: format!("{} — {}", track.name, track.artists_str()),
                        filter: String::new(),
                        selected: 0,
                    }));
                } else {
                    self.set_status(t!("Selecciona primero una canción.", "Select a song first."), true);
                }
            }
            ToolbarAction::Delete => {
                if self.focus == Focus::Sidebar {
                    if let Some(pl) = self.highlighted_sidebar_playlist().cloned() {
                        self.modal = Some(Modal::ConfirmDelete(DeleteTarget::Playlist {
                            id: pl.id,
                            name: pl.name,
                        }));
                    } else {
                        self.set_status(t!("Solo puedes borrar/quitar playlists de tu biblioteca.", "You can only delete/remove playlists from your library."), true);
                    }
                    return;
                }
                match &self.content_mode {
                    ContentMode::Albums => {
                        if let Some(album) = self.selected_album().cloned() {
                            if let Some(uri) = album.uri {
                                self.modal = Some(Modal::ConfirmDelete(DeleteTarget::SavedAlbum {
                                    uri,
                                    name: album.name,
                                }));
                            }
                        }
                    }
                    ContentMode::Tracks => match self.active_sidebar {
                        SidebarEntry::LikedSongs => {
                            if let Some(track) = self.selected_track().cloned() {
                                self.modal = Some(Modal::ConfirmDelete(DeleteTarget::LikedTrack {
                                    uri: track.uri,
                                    title: track.name,
                                }));
                            }
                        }
                        SidebarEntry::Playlist(pi) => {
                            if let (Some(pl), Some(track)) = (
                                self.playlists.get(pi).cloned(),
                                self.selected_track().cloned(),
                            ) {
                                self.modal =
                                    Some(Modal::ConfirmDelete(DeleteTarget::PlaylistTrack {
                                        playlist_id: pl.id,
                                        playlist_name: pl.name,
                                        uri: track.uri,
                                        title: track.name,
                                    }));
                            }
                        }
                        _ => {}
                    },
                    ContentMode::AlbumTracks { .. }
                    | ContentMode::ArtistAlbums { .. }
                    | ContentMode::Recent
                    | ContentMode::TopMusic
                    | ContentMode::ReleaseRadar
                    | ContentMode::SearchResults => {
                        self.set_status(
                            t!("En esta vista no se borra; abre una playlist o Me gusta.", "Nothing can be removed in this view; open a playlist or Liked Songs."),
                            true,
                        );
                    }
                }
            }
            ToolbarAction::Search => {
                let initial = self
                    .search_results
                    .as_ref()
                    .map(|s| s.query.clone())
                    .unwrap_or_default();
                self.modal = Some(Modal::SearchInput(initial));
            }
            ToolbarAction::Refresh => {
                self.liked_status.clear();
                self.set_status(t!("Recargando biblioteca…", "Reloading library…"), false);
                self.spawn_load_playlists();
                self.reload_current_view();
                self.spawn_load_now_playing();
            }
            ToolbarAction::NowPlayingFavorite => {
                let Some(track) = self.now_playing_track().cloned() else {
                    self.set_status(t!("No hay ninguna canción sonando ahora.", "Nothing is playing right now."), true);
                    return;
                };
                if track.uri.is_empty() {
                    self.set_status(t!("La pista actual es local y no se puede guardar vía API.", "The current track is local and can't be saved through the API."), true);
                    return;
                }
                let currently_liked = self.is_liked(&track.uri);
                // Optimistic UI update so the heart fills/empties instantly
                self.liked_status
                    .insert(track.uri.clone(), !currently_liked);

                let client = self.client.clone();
                let tx = self.tx.clone();
                let title = track.name.clone();
                let artist = track.artists_str();
                let uri = track.uri.clone();
                let refresh_liked = matches!(self.active_sidebar, SidebarEntry::LikedSongs);
                self.loading_count += 1;
                if currently_liked {
                    self.set_status(tf!("Quitando «{title}» de Favoritos…", "Removing “{title}” from favorites…"), false);
                    tokio::spawn(async move {
                        match client.remove_from_library(&[uri.clone()]).await {
                            Ok(()) => {
                                let _ = tx.send(AppEvent::LikedStatusLoaded(vec![(uri, false)]));
                                let _ = tx.send(AppEvent::MutationDone {
                                    message: tf!("\u{f02d5} «{title} — {artist}» quitada de Favoritos.", "\u{f02d5} “{title} — {artist}” removed from favorites."),
                                    refresh_playlists: false,
                                    refresh_current: refresh_liked,
                                });
                            }
                            Err(e) => {
                                let _ = tx.send(AppEvent::LikedStatusLoaded(vec![(uri, true)]));
                                let _ = tx.send(AppEvent::Error(e.to_string()));
                            }
                        }
                    });
                } else {
                    self.set_status(tf!("Añadiendo «{title}» a Favoritos…", "Adding “{title}” to favorites…"), false);
                    tokio::spawn(async move {
                        match client.save_to_library(&[uri.clone()]).await {
                            Ok(()) => {
                                let _ = tx.send(AppEvent::LikedStatusLoaded(vec![(uri, true)]));
                                let _ = tx.send(AppEvent::MutationDone {
                                    message: tf!("\u{f02d1} «{title} — {artist}» añadida a Favoritos.", "\u{f02d1} “{title} — {artist}” added to favorites."),
                                    refresh_playlists: false,
                                    refresh_current: refresh_liked,
                                });
                            }
                            Err(e) => {
                                let _ = tx.send(AppEvent::LikedStatusLoaded(vec![(uri, false)]));
                                let _ = tx.send(AppEvent::Error(e.to_string()));
                            }
                        }
                    });
                }
            }
            ToolbarAction::NowPlayingAddToPlaylist => {
                let Some(track) = self.now_playing_track().cloned() else {
                    self.set_status(t!("No hay ninguna canción sonando ahora.", "Nothing is playing right now."), true);
                    return;
                };
                if track.uri.is_empty() {
                    self.set_status(t!("La pista actual es local y no se puede añadir vía API.", "The current track is local and can't be added through the API."), true);
                    return;
                }
                self.modal = Some(Modal::AddToPlaylist(AddToPlaylistState {
                    track_uris: vec![track.uri.clone()],
                    label: format!("\u{f0386} {} — {}", track.name, track.artists_str()),
                    filter: String::new(),
                    selected: 0,
                }));
            }
            ToolbarAction::PlaybackToggle => {
                let is_playing = self
                    .now_playing
                    .as_ref()
                    .map(|c| c.is_playing)
                    .unwrap_or(false);
                let client = self.client.clone();
                let tx = self.tx.clone();
                let pref = self.preferred_device_id.clone();
                let has_soloist = matches!(
                    self.soloist_state,
                    SoloistState::ManagedRunning | SoloistState::ExternalRunning
                );
                self.loading_count += 1;
                tokio::spawn(async move {
                    let did = client.resolve_device_id(pref.as_deref()).await;
                    let res = if is_playing {
                        client
                            .playback_pause(did.as_deref())
                            .await
                            .map(|_| t!("\u{f03e4} Reproducción pausada", "\u{f03e4} Playback paused").to_string())
                    } else {
                        match client.playback_play(did.as_deref(), None, None, None).await {
                            Ok(()) => Ok(t!("\u{f040a} Reproducción reanudada", "\u{f040a} Playback resumed").to_string()),
                            Err(_) if has_soloist => {
                                tokio::task::spawn_blocking(|| {
                                    let _ = soloist::ctl_activate();
                                    soloist::ctl_play(None)
                                })
                                .await
                                .unwrap_or_else(|e| Err(anyhow::anyhow!(e)))
                                .map(|_| t!("\u{f040a} Reproducción reanudada en Soloist", "\u{f040a} Playback resumed on Soloist").to_string())
                            }
                            Err(e) => Err(e),
                        }
                    };
                    match res {
                        Ok(msg) => {
                            let _ = tx.send(AppEvent::MutationDone {
                                message: msg,
                                refresh_playlists: false,
                                refresh_current: false,
                            });
                            tokio::time::sleep(Duration::from_millis(350)).await;
                            if let Ok(cp) = client.get_currently_playing().await {
                                let _ = tx.send(AppEvent::NowPlayingLoaded(cp));
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(AppEvent::Error(e.to_string()));
                        }
                    }
                });
            }
            ToolbarAction::PlaybackNext => {
                let client = self.client.clone();
                let tx = self.tx.clone();
                let pref = self.preferred_device_id.clone();
                self.loading_count += 1;
                tokio::spawn(async move {
                    let did = client.resolve_device_id(pref.as_deref()).await;
                    match client.playback_next(did.as_deref()).await {
                        Ok(()) => {
                            let _ = tx.send(AppEvent::MutationDone {
                                message: t!("⏭ Siguiente canción", "⏭ Next song").to_string(),
                                refresh_playlists: false,
                                refresh_current: false,
                            });
                            tokio::time::sleep(Duration::from_millis(450)).await;
                            if let Ok(cp) = client.get_currently_playing().await {
                                let _ = tx.send(AppEvent::NowPlayingLoaded(cp));
                            }
                        }
                        Err(_) => {
                            // Queue was empty / restricted (403): step forward in Surco's list!
                            let _ = tx.send(AppEvent::FallbackStepTrack(1));
                        }
                    }
                });
            }
            ToolbarAction::PlaybackPrev => {
                let client = self.client.clone();
                let tx = self.tx.clone();
                let pref = self.preferred_device_id.clone();
                self.loading_count += 1;
                tokio::spawn(async move {
                    let did = client.resolve_device_id(pref.as_deref()).await;
                    match client.playback_previous(did.as_deref()).await {
                        Ok(()) => {
                            let _ = tx.send(AppEvent::MutationDone {
                                message: t!("⏮ Canción anterior", "⏮ Previous song").to_string(),
                                refresh_playlists: false,
                                refresh_current: false,
                            });
                            tokio::time::sleep(Duration::from_millis(450)).await;
                            if let Ok(cp) = client.get_currently_playing().await {
                                let _ = tx.send(AppEvent::NowPlayingLoaded(cp));
                            }
                        }
                        Err(_) => {
                            let _ = tx.send(AppEvent::FallbackStepTrack(-1));
                        }
                    }
                });
            }
            ToolbarAction::ShuffleToggle => {
                let next = !self.shuffle_enabled;
                self.shuffle_enabled = next;
                // Give Spotify time to apply it before reading the new order.
                self.queue_due = Instant::now() + Duration::from_secs(2);
                let client = self.client.clone();
                let tx = self.tx.clone();
                let pref = self.preferred_device_id.clone();
                let has_soloist = matches!(
                    self.soloist_state,
                    SoloistState::ManagedRunning | SoloistState::ExternalRunning
                );
                let msg = if next {
                    t!("\u{f049d} Aleatorio activado", "\u{f049d} Shuffle on")
                } else {
                    t!("\u{f049d} Aleatorio desactivado", "\u{f049d} Shuffle off")
                };
                self.set_status(msg, false);
                tokio::spawn(async move {
                    let did = client.resolve_device_id(pref.as_deref()).await;
                    let res = client.set_shuffle(next, did.as_deref()).await;
                    if res.is_err() && has_soloist {
                        let _ = tokio::task::spawn_blocking(move || soloist::ctl_shuffle(next)).await;
                    } else if let Err(e) = res {
                        let _ = tx.send(AppEvent::Error(e.to_string()));
                    }
                });
            }
            ToolbarAction::RepeatCycle => {
                let next = match self.repeat_mode.as_str() {
                    "off" => "context",
                    "context" => "track",
                    _ => "off",
                };
                self.repeat_mode = next.to_string();
                // Give Spotify time to apply it before reading the new order.
                self.queue_due = Instant::now() + Duration::from_secs(2);
                let client = self.client.clone();
                let tx = self.tx.clone();
                let pref = self.preferred_device_id.clone();
                let has_soloist = matches!(
                    self.soloist_state,
                    SoloistState::ManagedRunning | SoloistState::ExternalRunning
                );
                let msg = match next {
                    "context" => t!("\u{f0456} Repetir lista / álbum", "\u{f0456} Repeat playlist / album"),
                    "track" => t!("\u{f0458} Repetir canción actual", "\u{f0458} Repeat current song"),
                    _ => t!("\u{f0456} Repetición desactivada", "\u{f0456} Repeat off"),
                };
                self.set_status(msg, false);
                let next_owned = next.to_string();
                tokio::spawn(async move {
                    let did = client.resolve_device_id(pref.as_deref()).await;
                    let res = client.set_repeat(&next_owned, did.as_deref()).await;
                    if res.is_err() && has_soloist {
                        let s = next_owned.clone();
                        let _ = tokio::task::spawn_blocking(move || soloist::ctl_repeat(&s)).await;
                    } else if let Err(e) = res {
                        let _ = tx.send(AppEvent::Error(e.to_string()));
                    }
                });
            }
            ToolbarAction::Devices => {
                self.loading_count += 1;
                self.set_status(t!("Buscando dispositivos Spotify Connect…", "Looking for Spotify Connect devices…"), false);
                let client = self.client.clone();
                let tx = self.tx.clone();
                tokio::spawn(async move {
                    let res = client.list_devices().await.map_err(|e| e.to_string());
                    let _ = tx.send(AppEvent::DevicesLoaded(res));
                });
            }
            ToolbarAction::VolumeDown => self.adjust_volume(-5),
            ToolbarAction::VolumeUp => self.adjust_volume(5),
        }
    }

    pub fn handle_event(&mut self, ev: AppEvent) {
        match ev {
            AppEvent::QueueLoaded(id, result) => {
                if id == self.queue_request {
                    self.queue = Some(result);
                }
            }
            AppEvent::QueueJumped(result) => {
                self.queue_jumping = false;
                self.loading_count = self.loading_count.saturating_sub(1);
                self.queue_due = Instant::now();
                match result {
                    Ok(cp) => {
                        self.set_status("", false);
                        if cp.is_some() {
                            self.handle_event(AppEvent::NowPlayingLoaded(cp));
                        }
                    }
                    Err(e) => self.set_status(tf!("No se pudo reproducir: {e}", "Could not play: {e}"), true),
                }
            }
            AppEvent::SeekError(msg) => self.set_status(msg, true),
            AppEvent::ProfileLoaded(res) => {
                self.loading_count = self.loading_count.saturating_sub(1);
                match res {
                    Ok(user) => {
                        self.set_status(tf!("Conectado como {}", "Connected as {}", user.name()), false);
                        self.user = Some(user);
                    }
                    Err(e) => self.set_status(e, true),
                }
            }
            AppEvent::PlaylistsLoaded(res) => {
                self.loading_count = self.loading_count.saturating_sub(1);
                match res {
                    Ok(list) => {
                        let count = list.len();
                        self.playlists = list;
                        self.rebuild_sidebar();
                        self.set_status(tf!("{count} playlists cargadas.", "{count} playlists loaded."), false);
                        self.sync_cover_for_selection();
                    }
                    Err(e) => self.set_status(e, true),
                }
            }
            AppEvent::TracksLoaded { source_key, result } => {
                self.loading_count = self.loading_count.saturating_sub(1);
                if source_key != self.current_source_key() {
                    return;
                }
                match result {
                    Ok(tracks) => {
                        let n = tracks.len();
                        if source_key == "liked" {
                            for t in &tracks {
                                if !t.uri.is_empty() {
                                    self.liked_status.insert(t.uri.clone(), true);
                                }
                            }
                        } else {
                            let uris: Vec<String> = tracks.iter().map(|t| t.uri.clone()).collect();
                            self.spawn_check_liked(uris, false);
                        }
                        self.tracks = tracks;
                        self.table_state.select(if n > 0 { Some(0) } else { None });
                        let _ = self.select_now_playing_in_table();
                        self.set_status(tf!("{n} canciones cargadas.", "{n} songs loaded."), false);
                        self.sync_cover_for_selection();
                    }
                    Err(e) => self.set_status(e, true),
                }
            }
            AppEvent::AlbumsLoaded { source_key, result } => {
                self.loading_count = self.loading_count.saturating_sub(1);
                if source_key != self.current_source_key() {
                    return;
                }
                match result {
                    Ok(albums) => {
                        let n = albums.len();
                        if source_key == "saved_albums" {
                            self.albums = albums;
                        } else {
                            self.artist_albums = albums;
                        }
                        self.table_state.select(if n > 0 { Some(0) } else { None });
                        self.set_status(tf!("{n} álbumes cargados.", "{n} albums loaded."), false);
                        self.sync_cover_for_selection();
                    }
                    Err(e) => self.set_status(e, true),
                }
            }
            AppEvent::SearchLoaded { query, result } => {
                self.loading_count = self.loading_count.saturating_sub(1);
                match result {
                    Ok(bundle) => {
                        let nt = bundle.tracks.len();
                        let na = bundle.albums.len();
                        let ng = bundle.artists.len();
                        let track_uris: Vec<String> =
                            bundle.tracks.iter().map(|t| t.uri.clone()).collect();
                        self.spawn_check_liked(track_uris, false);
                        self.search_results = Some(SearchResultsState {
                            query: query.clone(),
                            tab: SearchTab::Tracks,
                            tracks: bundle.tracks,
                            albums: bundle.albums,
                            artists: bundle.artists,
                        });
                        self.history.clear();
                        self.active_sidebar = SidebarEntry::Search;
                        self.content_mode = ContentMode::SearchResults;
                        self.filter_query.clear();
                        self.table_state.select(if nt > 0 { Some(0) } else { None });
                        self.focus = Focus::Content;
                        self.set_status(
                            tf!("«{query}»: {nt} canciones · {na} álbumes · {ng} grupos (pulsa 1/2/3)", "“{query}”: {nt} songs · {na} albums · {ng} artists (press 1/2/3)"),
                            false,
                        );
                        self.sync_cover_for_selection();
                    }
                    Err(e) => self.set_status(e, true),
                }
            }
            AppEvent::RecentLoaded(res) => {
                self.loading_count = self.loading_count.saturating_sub(1);
                match res {
                    Ok((tracks, albums)) => {
                        let nt = tracks.len();
                        let na = albums.len();
                        let uris: Vec<String> = tracks.iter().map(|t| t.uri.clone()).collect();
                        self.spawn_check_liked(uris, false);
                        self.recent_tracks = tracks;
                        self.recent_albums = albums;
                        if matches!(self.content_mode, ContentMode::Recent) {
                            let len = self.visible_content_len();
                            self.table_state.select(if len > 0 { Some(0) } else { None });
                            let _ = self.select_now_playing_in_table();
                            self.set_status(
                                tf!("Recientes: {nt} canciones · {na} álbumes (pulsa 1/2)", "Recent: {nt} songs · {na} albums (press 1/2)"),
                                false,
                            );
                            self.sync_cover_for_selection();
                        }
                    }
                    Err(e) => self.set_status(e, true),
                }
            }
            AppEvent::TopLoaded { range, result } => {
                self.loading_count = self.loading_count.saturating_sub(1);
                if range != self.top_range {
                    return;
                }
                match result {
                    Ok((tracks, artists)) => {
                        let nt = tracks.len();
                        let na = artists.len();
                        let uris: Vec<String> = tracks.iter().map(|t| t.uri.clone()).collect();
                        self.spawn_check_liked(uris, false);
                        self.top_tracks = tracks;
                        self.top_artists = artists;
                        if matches!(self.content_mode, ContentMode::TopMusic) {
                            let len = self.visible_content_len();
                            self.table_state.select(if len > 0 { Some(0) } else { None });
                            let _ = self.select_now_playing_in_table();
                            self.set_status(
                                tf!("Top ({}): {nt} canciones · {na} grupos", "Top ({}): {nt} songs · {na} artists", range.label()),
                                false,
                            );
                            self.sync_cover_for_selection();
                        }
                    }
                    Err(e) => self.set_status(e, true),
                }
            }
            AppEvent::RadarLoaded(res) => {
                self.loading_count = self.loading_count.saturating_sub(1);
                match res {
                    Ok(albums) => {
                        let n = albums.len();
                        self.radar_albums = albums;
                        if matches!(self.content_mode, ContentMode::ReleaseRadar) {
                            self.table_state.select(if n > 0 { Some(0) } else { None });
                            self.set_status(
                                tf!("Radar de novedades: {n} lanzamientos recientes de tus grupos.", "New releases: {n} recent releases from your artists."),
                                false,
                            );
                            self.sync_cover_for_selection();
                        }
                    }
                    Err(e) => self.set_status(e, true),
                }
            }
            AppEvent::NowPlayingLoaded(cp) => {
                let prev_uri = self.now_playing_track().map(|t| t.uri.clone());
                let new_uri = cp
                    .as_ref()
                    .and_then(|c| c.item.as_ref())
                    .map(|t| t.uri.clone());

                if let Some(ref c) = cp {
                    if let Some(vol) = c.device.as_ref().and_then(|d| d.volume_percent) {
                        self.current_volume = vol;
                    }
                    if let Some(sh) = c.shuffle_state {
                        self.shuffle_enabled = sh;
                    }
                    if let Some(ref rep) = c.repeat_state {
                        self.repeat_mode = rep.clone();
                    }
                }
                if let Some(ref track_uri) = new_uri {
                    self.spawn_check_liked(vec![track_uri.clone()], false);
                }
                self.bar_correction_ms = cp.as_ref()
                    .filter(|c| c.is_playing && prev_uri == new_uri)
                    .filter(|_| self.now_playing.as_ref().is_some_and(|c| c.is_playing))
                    .and_then(|c| c.progress_ms)
                    .map(|ms| self.bar_position_ms(self.now_playing_progress_ms()) - ms as f64)
                    .filter(|delta| delta.abs() < 750.0)
                    .unwrap_or_default();
                self.now_playing = cp;
                if prev_uri != new_uri {
                    self.player_tick = self.spinner_tick;
                    self.queue_scroll = 0;
                    self.queue_due = Instant::now();
                    self.refresh_panel();
                }
                self.now_playing_fetched_at = Instant::now();
                if matches!(self.active_sidebar, SidebarEntry::NowPlaying)
                    && matches!(self.content_mode, ContentMode::Tracks)
                {
                    if let Some(track) = self.now_playing_track().cloned() {
                        self.tracks = vec![track];
                        self.table_state.select(Some(0));
                    } else {
                        self.tracks.clear();
                        self.table_state.select(None);
                    }
                } else if new_uri.is_some()
                    && new_uri != prev_uri
                    && self.modal.is_none()
                    && self.focus != Focus::Filter
                {
                    let _ = self.select_now_playing_in_table();
                }
                self.sync_cover_for_selection();
                self.publish_os_now_playing();
            }
            AppEvent::LikedStatusLoaded(pairs) => {
                for (uri, saved) in pairs {
                    self.liked_status.insert(uri, saved);
                }
            }
            AppEvent::DevicesLoaded(res) => {
                self.loading_count = self.loading_count.saturating_sub(1);
                match res {
                    Ok(devices) => {
                        let active_idx = devices.iter().position(|d| d.is_active).unwrap_or(0);
                        self.modal = Some(Modal::Devices(DevicesModalState {
                            devices,
                            selected: active_idx,
                        }));
                    }
                    Err(e) => self.set_status(e, true),
                }
            }
            AppEvent::CoverLoaded { url, image } => {
                self.cover_inflight.remove(&url);
                if let Ok(img) = image {
                    if self.cover_cache.len() > 140 {
                        self.cover_cache.clear();
                    }
                    self.cover_cache.insert(url.clone(), img.clone());
                    if self.current_cover_url.as_deref() == Some(url.as_str()) {
                        self.current_cover_proto = Some(self.picker.new_resize_protocol(img));
                    }
                }
            }
            AppEvent::MutationDone {
                message,
                refresh_playlists,
                refresh_current,
            } => {
                self.loading_count = self.loading_count.saturating_sub(1);
                self.set_status(message, false);
                if refresh_playlists {
                    self.spawn_load_playlists();
                }
                if refresh_current {
                    self.reload_current_view();
                }
            }
            AppEvent::FallbackStepTrack(delta) => {
                self.loading_count = self.loading_count.saturating_sub(1);
                if self.is_showing_tracks() {
                    let len = self.filtered_track_indices().len();
                    if len > 0 {
                        // Find current playing track in the list if possible, else use table cursor
                        let cur_pos = self
                            .now_playing_track()
                            .and_then(|np| {
                                let indices = self.filtered_track_indices();
                                let slice = self.active_tracks_slice();
                                indices
                                    .iter()
                                    .position(|&idx| slice.get(idx).map(|t| t.uri == np.uri).unwrap_or(false))
                            })
                            .or_else(|| self.table_state.selected())
                            .unwrap_or(0) as isize;
                        let next_pos = (cur_pos + delta).rem_euclid(len as isize) as usize;
                        self.focus = Focus::Content;
                        self.table_state.select(Some(next_pos));
                        self.sync_cover_for_selection();
                        self.handle_enter();
                        return;
                    }
                }
                self.set_status(t!("No hay más canciones en la cola actual.", "There are no more songs in the current queue."), true);
            }
            AppEvent::MediaKey(action) => {
                self.handle_media_key(action);
            }
            AppEvent::Error(e) => {
                self.loading_count = self.loading_count.saturating_sub(1);
                self.set_status(e, true);
            }
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.should_quit = true;
            return;
        }

        if self.modal.is_some() {
            self.handle_modal_key(key);
            return;
        }

        if self.focus == Focus::Filter {
            match key.code {
                KeyCode::Esc => {
                    self.filter_query.clear();
                    self.table_state.select(Some(0));
                    self.focus = Focus::Content;
                    self.sync_cover_for_selection();
                }
                KeyCode::Enter | KeyCode::Down => {
                    self.focus = Focus::Content;
                    self.sync_cover_for_selection();
                }
                KeyCode::Backspace => {
                    self.filter_query.pop();
                    self.table_state.select(Some(0));
                    self.sync_cover_for_selection();
                }
                KeyCode::Char(c) => {
                    self.filter_query.push(c);
                    self.table_state.select(Some(0));
                    self.sync_cover_for_selection();
                }
                _ => {}
            }
            return;
        }

        // Quick tab / period switching in SearchResults, Recent, and TopMusic
        match self.content_mode {
            ContentMode::SearchResults => match key.code {
                KeyCode::Char('1') => {
                    self.focus = Focus::Content;
                    self.apply_view_tab(ViewTabAction::Search(SearchTab::Tracks));
                    return;
                }
                KeyCode::Char('2') => {
                    self.focus = Focus::Content;
                    self.apply_view_tab(ViewTabAction::Search(SearchTab::Albums));
                    return;
                }
                KeyCode::Char('3') => {
                    self.focus = Focus::Content;
                    self.apply_view_tab(ViewTabAction::Search(SearchTab::Artists));
                    return;
                }
                _ => {}
            },
            ContentMode::Recent => match key.code {
                KeyCode::Char('1') => {
                    self.focus = Focus::Content;
                    self.apply_view_tab(ViewTabAction::Recent(RecentTab::Tracks));
                    return;
                }
                KeyCode::Char('2') => {
                    self.focus = Focus::Content;
                    self.apply_view_tab(ViewTabAction::Recent(RecentTab::Albums));
                    return;
                }
                _ => {}
            },
            ContentMode::TopMusic => match key.code {
                KeyCode::Char('1') => {
                    self.focus = Focus::Content;
                    self.apply_view_tab(ViewTabAction::Top(TopTab::Tracks));
                    return;
                }
                KeyCode::Char('2') => {
                    self.focus = Focus::Content;
                    self.apply_view_tab(ViewTabAction::Top(TopTab::Artists));
                    return;
                }
                KeyCode::Char('3') => {
                    self.focus = Focus::Content;
                    self.apply_view_tab(ViewTabAction::TopPeriod(TopRange::Short));
                    return;
                }
                KeyCode::Char('4') => {
                    self.focus = Focus::Content;
                    self.apply_view_tab(ViewTabAction::TopPeriod(TopRange::Medium));
                    return;
                }
                KeyCode::Char('5') => {
                    self.focus = Focus::Content;
                    self.apply_view_tab(ViewTabAction::TopPeriod(TopRange::Long));
                    return;
                }
                _ => {}
            },
            _ => {}
        }

        match key.code {
            KeyCode::Char(c @ ('i' | 'o')) => {
                let playing = self.focus == Focus::Sidebar
                    && self
                        .sidebar_state
                        .selected()
                        .and_then(|i| self.sidebar_entries.get(i))
                        == Some(&SidebarEntry::NowPlaying);
                self.open_track_link(
                    if c == 'i' {
                        TrackLink::Artist
                    } else {
                        TrackLink::Album
                    },
                    playing,
                );
            }
            KeyCode::Char('c') => self.trigger_action(ToolbarAction::Queue),
            KeyCode::Char('L') => self.trigger_action(ToolbarAction::Lyrics),
            KeyCode::Char('q') => self.should_quit = true,
            KeyCode::Char('?') => self.trigger_action(ToolbarAction::Help),
            KeyCode::Char('T') => self.toggle_language(),
            KeyCode::Char('/') => self.focus = Focus::Filter,
            KeyCode::Char('n') => self.trigger_action(ToolbarAction::NewPlaylist),
            KeyCode::Char('e') => self.trigger_action(ToolbarAction::EditPlaylist),
            KeyCode::Char('a') => self.trigger_action(ToolbarAction::AddToPlaylist),
            KeyCode::Char('A') => self.trigger_action(ToolbarAction::NowPlayingAddToPlaylist),
            KeyCode::Char('f') => self.trigger_action(ToolbarAction::NowPlayingFavorite),
            KeyCode::Char('w') => {
                self.sidebar_state.select(Some(0));
                self.focus = Focus::Sidebar;
                self.activate_sidebar_selection();
            }
            KeyCode::Char('[') => self.trigger_action(ToolbarAction::PlaybackPrev),
            KeyCode::Char(']') => self.trigger_action(ToolbarAction::PlaybackNext),
            KeyCode::Char('z') => self.trigger_action(ToolbarAction::ShuffleToggle),
            KeyCode::Char('R') => self.trigger_action(ToolbarAction::RepeatCycle),
            KeyCode::Char('D') => self.trigger_action(ToolbarAction::Devices),
            KeyCode::Char('+') | KeyCode::Char('=') => self.trigger_action(ToolbarAction::VolumeUp),
            KeyCode::Char('-') => self.trigger_action(ToolbarAction::VolumeDown),
            KeyCode::Char('d') | KeyCode::Delete => self.trigger_action(ToolbarAction::Delete),
            KeyCode::Char('s') => self.trigger_action(ToolbarAction::Search),
            KeyCode::Char('r') => self.trigger_action(ToolbarAction::Refresh),
            KeyCode::Tab => {
                self.focus = match self.focus {
                    Focus::Sidebar => Focus::Content,
                    Focus::Content | Focus::Filter => Focus::Sidebar,
                };
                self.sync_cover_for_selection();
                self.publish_os_now_playing();
            }
            KeyCode::Left | KeyCode::Char('h') => {
                if self.focus == Focus::Content {
                    if matches!(self.content_mode, ContentMode::SearchResults) {
                        if let Some(sr) = &self.search_results {
                            match sr.tab {
                                SearchTab::Tracks => self.focus = Focus::Sidebar,
                                SearchTab::Albums => self.set_search_tab(SearchTab::Tracks),
                                SearchTab::Artists => self.set_search_tab(SearchTab::Albums),
                            }
                        }
                    } else if matches!(self.content_mode, ContentMode::Recent)
                        && self.recent_tab == RecentTab::Albums
                    {
                        self.apply_view_tab(ViewTabAction::Recent(RecentTab::Tracks));
                    } else if matches!(self.content_mode, ContentMode::TopMusic)
                        && self.top_tab == TopTab::Artists
                    {
                        self.apply_view_tab(ViewTabAction::Top(TopTab::Tracks));
                    } else if self.go_back_drilldown() {
                        // navigated back
                    } else {
                        self.focus = Focus::Sidebar;
                    }
                    self.sync_cover_for_selection();
                }
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if self.focus == Focus::Sidebar {
                    self.focus = Focus::Content;
                    self.sync_cover_for_selection();
                } else if matches!(self.content_mode, ContentMode::SearchResults) {
                    if let Some(sr) = &self.search_results {
                        match sr.tab {
                            SearchTab::Tracks => self.set_search_tab(SearchTab::Albums),
                            SearchTab::Albums => self.set_search_tab(SearchTab::Artists),
                            SearchTab::Artists => {}
                        }
                    }
                } else if matches!(self.content_mode, ContentMode::Recent)
                    && self.recent_tab == RecentTab::Tracks
                {
                    self.apply_view_tab(ViewTabAction::Recent(RecentTab::Albums));
                } else if matches!(self.content_mode, ContentMode::TopMusic)
                    && self.top_tab == TopTab::Tracks
                {
                    self.apply_view_tab(ViewTabAction::Top(TopTab::Artists));
                }
            }
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::PageUp => self.move_selection(-10),
            KeyCode::PageDown => self.move_selection(10),
            KeyCode::Home | KeyCode::Char('g') => self.select_first(),
            KeyCode::End | KeyCode::Char('G') => self.select_last(),
            KeyCode::Enter => self.handle_enter(),
            KeyCode::Esc => {
                if !self.filter_query.is_empty() {
                    self.filter_query.clear();
                    self.table_state.select(Some(0));
                    self.sync_cover_for_selection();
                } else if self.go_back_drilldown() {
                    self.sync_cover_for_selection();
                }
            }
            KeyCode::Char(' ') => self.trigger_action(ToolbarAction::PlaybackToggle),
            _ => {}
        }
    }

    fn enter_detail(&mut self, mode: ContentMode) {
        self.history.push(PreviousView {
            mode: std::mem::replace(&mut self.content_mode, mode),
            table: std::mem::take(&mut self.table_state),
            filter: std::mem::take(&mut self.filter_query),
            sort: self.sort.take(),
            tracks: std::mem::take(&mut self.tracks),
            artist_albums: std::mem::take(&mut self.artist_albums),
            focus: self.focus,
        });
        self.focus = Focus::Content;
        self.table_state.select(Some(0));
        self.reload_current_view();
        self.sync_cover_for_selection();
    }

    fn go_back_drilldown(&mut self) -> bool {
        let Some(view) = self.history.pop() else {
            return false;
        };
        self.content_mode = view.mode;
        self.table_state = view.table;
        self.filter_query = view.filter;
        self.sort = view.sort;
        self.tracks = view.tracks;
        self.artist_albums = view.artist_albums;
        self.focus = view.focus;
        if matches!(self.content_mode, ContentMode::Tracks)
            && self.active_sidebar == SidebarEntry::NowPlaying
        {
            self.tracks = self.now_playing_track().cloned().into_iter().collect();
        }
        self.set_status("", false);
        true
    }

    fn open_artist(&mut self, artist: SpotifyArtist) {
        if artist.id.as_deref().unwrap_or_default().is_empty() {
            self.set_status(t!("Este artista no tiene ID de Spotify.", "This artist has no Spotify ID."), true);
            return;
        }
        self.set_status(tf!("Cargando discografía de {}…", "Loading discography for {}…", artist.name), false);
        self.enter_detail(ContentMode::ArtistAlbums { artist });
    }

    fn open_album(&mut self, album: SpotifyAlbum) {
        if album.id.as_deref().unwrap_or_default().is_empty() {
            self.set_status(t!("Este álbum no tiene ID de Spotify.", "This album has no Spotify ID."), true);
            return;
        }
        if matches!(&self.content_mode, ContentMode::AlbumTracks { album: current } if current.id == album.id)
        {
            self.set_status(t!("Ya estás en este álbum.", "You are already in this album."), false);
            return;
        }
        self.set_status(tf!("Cargando «{}»…", "Loading “{}”…", album.name), false);
        self.enter_detail(ContentMode::AlbumTracks { album });
    }

    fn open_track_link(&mut self, link: TrackLink, playing: bool) {
        let track = if playing {
            self.now_playing_track()
        } else {
            self.selected_track()
        };
        let Some(track) = track else {
            self.set_status(t!("Selecciona una canción.", "Select a song."), true);
            return;
        };
        match link {
            TrackLink::Album => match track.album.clone() {
                Some(album) => self.open_album(album),
                None => self.set_status(t!("Esta canción no tiene álbum disponible.", "This song has no album available."), true),
            },
            TrackLink::Artist => match track.artists.as_slice() {
                [] => self.set_status(t!("Esta canción no tiene artista disponible.", "This song has no artist available."), true),
                [artist] => self.open_artist(artist.clone()),
                artists => self.modal = Some(Modal::Artists(artists.to_vec(), 0)),
            },
        }
    }

    fn handle_enter(&mut self) {
        if self.focus == Focus::Sidebar {
            self.activate_sidebar_selection();
            return;
        }
        if self.is_showing_artists() {
            if let Some(artist) = self.selected_artist().cloned() {
                self.open_artist(artist);
            }
            return;
        }
        if self.is_showing_albums() {
            if let Some(album) = self.selected_album().cloned() {
                self.open_album(album);
            }
            return;
        }

        if let Some(track) = self.selected_track().cloned() {
            if !track.uri.is_empty() {
                let context_uri: Option<String> = match &self.content_mode {
                    ContentMode::AlbumTracks { album, .. } => album.uri.clone(),
                    ContentMode::Tracks => self.active_playlist().map(|p| p.uri.clone()),
                    _ => None,
                }
                .filter(|u| !u.is_empty() && self.sort.is_none());

                // A sorted view needs explicit URIs to preserve the visible playback order.
                let queue_uris: Vec<String> = if context_uri.is_none() {
                    let indices = self.filtered_track_indices();
                    let slice = self.active_tracks_slice();
                    let start_pos = self.table_state.selected().unwrap_or(0);
                    let mut uris = Vec::with_capacity(50);
                    for &idx in indices.iter().skip(start_pos) {
                        if let Some(t) = slice.get(idx) {
                            if t.uri.starts_with("spotify:track:") {
                                uris.push(t.uri.clone());
                                if uris.len() >= 50 {
                                    break;
                                }
                            }
                        }
                    }
                    if uris.is_empty() {
                        uris.push(track.uri.clone());
                    }
                    uris
                } else {
                    vec![track.uri.clone()]
                };

                let client = self.client.clone();
                let tx = self.tx.clone();
                let name = track.name.clone();
                let uri = track.uri.clone();
                let pref = self.preferred_device_id.clone();
                let has_soloist = matches!(
                    self.soloist_state,
                    SoloistState::ManagedRunning | SoloistState::ExternalRunning
                );
                self.loading_count += 1;
                self.set_status(tf!("Iniciando «{name}»…", "Starting “{name}”…"), false);
                tokio::spawn(async move {
                    let mut did = client.resolve_device_id(pref.as_deref()).await;
                    if did.is_none() && has_soloist {
                        let _ = tokio::task::spawn_blocking(soloist::ctl_activate).await;
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        did = client.resolve_device_id(pref.as_deref()).await;
                    }

                    let play_res = if let Some(ref ctx) = context_uri {
                        client
                            .playback_play(did.as_deref(), Some(ctx.as_str()), Some(&uri), None)
                            .await
                    } else {
                        client
                            .playback_play(did.as_deref(), None, None, Some(&queue_uris))
                            .await
                    };

                    let final_res = match play_res {
                        Ok(()) => Ok(()),
                        Err(_) if has_soloist => {
                            let u = uri.clone();
                            tokio::task::spawn_blocking(move || {
                                let _ = soloist::ctl_activate();
                                soloist::ctl_play(Some(&u))
                            })
                            .await
                            .unwrap_or_else(|e| Err(anyhow::anyhow!(e)))
                        }
                        Err(e) => Err(e),
                    };

                    match final_res {
                        Ok(()) => {
                            let _ = tx.send(AppEvent::MutationDone {
                                message: String::new(),
                                refresh_playlists: false,
                                refresh_current: false,
                            });
                            tokio::time::sleep(Duration::from_millis(450)).await;
                            if let Ok(cp) = client.get_currently_playing().await {
                                let _ = tx.send(AppEvent::NowPlayingLoaded(cp));
                            }
                        }
                        Err(e) => {
                            let hint = if has_soloist {
                                t!("Si es tu primera vez con Soloist, ejecuta `surco soloist pair`", "If this is your first time with Soloist, run `surco soloist pair`")
                            } else {
                                t!("Ejecuta `surco soloist pair` o abre Spotify en algún dispositivo", "Run `surco soloist pair` or open Spotify on a device")
                            };
                            let _ = tx.send(AppEvent::Error(tf!("No se pudo reproducir ({hint}): {e}", "Could not play ({hint}): {e}"
                            )));
                        }
                    }
                });
            }
        }
    }

    fn publish_os_now_playing(&self) {
        let Some(ref tx) = self.media_update_tx else {
            return;
        };
        if let Some(cp) = &self.now_playing {
            if let Some(track) = &cp.item {
                let _ = tx.send(MediaUpdate::State {
                    title: Some(track.name.clone()),
                    artist: Some(track.artists_str()),
                    album: Some(track.album_name().to_string()),
                    cover_url: track.best_image_url().map(str::to_string),
                    duration_ms: Some(track.duration_ms),
                    progress_ms: Some(self.now_playing_progress_ms()),
                    is_playing: cp.is_playing,
                    shuffle: self.shuffle_enabled,
                });
                return;
            }
        }
        let _ = tx.send(MediaUpdate::State {
            title: None,
            artist: None,
            album: None,
            cover_url: None,
            duration_ms: None,
            progress_ms: None,
            is_playing: false,
            shuffle: self.shuffle_enabled,
        });
    }

    fn handle_media_key(&mut self, action: MediaKeyAction) {
        match action {
            MediaKeyAction::Toggle => self.trigger_action(ToolbarAction::PlaybackToggle),
            MediaKeyAction::Next => self.trigger_action(ToolbarAction::PlaybackNext),
            MediaKeyAction::Previous => self.trigger_action(ToolbarAction::PlaybackPrev),
            MediaKeyAction::Play => {
                let is_playing = self
                    .now_playing
                    .as_ref()
                    .map(|c| c.is_playing)
                    .unwrap_or(false);
                if !is_playing {
                    self.trigger_action(ToolbarAction::PlaybackToggle);
                }
            }
            MediaKeyAction::Pause | MediaKeyAction::Stop => {
                let is_playing = self
                    .now_playing
                    .as_ref()
                    .map(|c| c.is_playing)
                    .unwrap_or(false);
                if is_playing {
                    self.trigger_action(ToolbarAction::PlaybackToggle);
                }
            }
            MediaKeyAction::SetShuffle(enabled) => {
                if self.shuffle_enabled != enabled {
                    self.trigger_action(ToolbarAction::ShuffleToggle);
                }
            }
            MediaKeyAction::SeekTo(pos_ms) => {
                let client = self.client.clone();
                let tx = self.tx.clone();
                let pref = self.preferred_device_id.clone();
                tokio::spawn(async move {
                    let did = client.resolve_device_id(pref.as_deref()).await;
                    if let Err(e) = client.seek(pos_ms, did.as_deref()).await {
                        let _ = tx.send(AppEvent::SeekError(tf!("No se pudo cambiar la posición: {e}", "Could not change the position: {e}"
                        )));
                    } else {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        if let Ok(cp) = client.get_currently_playing().await {
                            let _ = tx.send(AppEvent::NowPlayingLoaded(cp));
                        }
                    }
                });
            }
        }
    }

    fn adjust_volume(&mut self, delta: i16) {
        let next = (self.current_volume as i16 + delta).clamp(0, 100) as u8;
        self.current_volume = next;
        let client = self.client.clone();
        let tx = self.tx.clone();
        let pref = self.preferred_device_id.clone();
        let has_soloist = matches!(
            self.soloist_state,
            SoloistState::ManagedRunning | SoloistState::ExternalRunning
        );
        self.set_status(tf!("🔊 Volumen: {next}%", "🔊 Volume: {next}%"), false);
        tokio::spawn(async move {
            let did = client.resolve_device_id(pref.as_deref()).await;
            let res = client.set_volume(next, did.as_deref()).await;
            if res.is_err() && has_soloist {
                let _ = tokio::task::spawn_blocking(move || soloist::ctl_volume(next)).await;
            } else if let Err(e) = res {
                let _ = tx.send(AppEvent::Error(e.to_string()));
            }
        });
    }

    /// Texts are looked up on every draw, so the whole screen changes at once.
    fn toggle_language(&mut self) {
        let next = match lang::current() {
            Lang::Es => Lang::En,
            Lang::En => Lang::Es,
        };
        // Still switch for this session if it can't be saved.
        let saved = save_language(next);
        lang::set(next);
        match saved {
            Ok(()) => self.set_status(t!("Idioma: español", "Language: English"), false),
            Err(e) => self.set_status(
                tf!("No se pudo guardar el idioma: {e}", "Could not save the language: {e}"),
                true,
            ),
        }
    }

    fn handle_modal_key(&mut self, key: KeyEvent) {
        let Some(modal) = self.modal.take() else {
            return;
        };

        match modal {
            Modal::Artists(artists, mut selected) => {
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => return,
                    KeyCode::Enter => return self.open_artist(artists[selected].clone()),
                    KeyCode::Up | KeyCode::Char('k') => selected = selected.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => {
                        selected = (selected + 1).min(artists.len() - 1)
                    }
                    _ => {}
                }
                self.modal = Some(Modal::Artists(artists, selected));
            }

            Modal::Queue | Modal::Lyrics => {
                let queue = matches!(modal, Modal::Queue);
                if matches!(key.code, KeyCode::Esc | KeyCode::Char('q'))
                    || key.code == KeyCode::Char(if queue { 'c' } else { 'L' })
                {
                    return;
                }
                self.modal = Some(modal);
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') if queue => self.move_queue(-1),
                    KeyCode::Down | KeyCode::Char('j') if queue => self.move_queue(1),
                    KeyCode::Enter if queue => self.play_queue_track(self.queue_cursor),
                    KeyCode::Char('r') => self.refresh_panel(),
                    KeyCode::Char('L') => self.trigger_action(ToolbarAction::Lyrics),
                    KeyCode::Char('c') => self.trigger_action(ToolbarAction::Queue),
                    KeyCode::Char(' ') => self.trigger_action(ToolbarAction::PlaybackToggle),
                    KeyCode::Char('[') => self.trigger_action(ToolbarAction::PlaybackPrev),
                    KeyCode::Char(']') => self.trigger_action(ToolbarAction::PlaybackNext),
                    _ => {}
                }
            }
            Modal::Help => {
                if key.code == KeyCode::Char('T') {
                    self.toggle_language();
                }
                if !matches!(
                    key.code,
                    KeyCode::Esc | KeyCode::Enter | KeyCode::Char('?') | KeyCode::Char('q')
                ) {
                    self.modal = Some(Modal::Help);
                }
            }
            Modal::Devices(mut st) => match key.code {
                KeyCode::Esc => {}
                KeyCode::Up | KeyCode::Char('k') => {
                    st.selected = st.selected.saturating_sub(1);
                    self.modal = Some(Modal::Devices(st));
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    let max_i = st.devices.len().saturating_sub(1);
                    st.selected = (st.selected + 1).min(max_i);
                    self.modal = Some(Modal::Devices(st));
                }
                KeyCode::Char('a') => {
                    // Activate local Soloist directly
                    let tx = self.tx.clone();
                    let client = self.client.clone();
                    self.loading_count += 1;
                    self.set_status(t!("Activando Soloist (Surco)…", "Activating Soloist (Surco)…"), false);
                    tokio::spawn(async move {
                        let r = tokio::task::spawn_blocking(soloist::ctl_activate)
                            .await
                            .unwrap_or_else(|e| Err(anyhow::anyhow!(e)));
                        match r {
                            Ok(()) => {
                                let _ = tx.send(AppEvent::MutationDone {
                                    message: t!("✓ Soloist (Surco) activado como salida de audio.", "✓ Soloist (Surco) is now the audio output.").into(),
                                    refresh_playlists: false,
                                    refresh_current: false,
                                });
                                tokio::time::sleep(Duration::from_millis(450)).await;
                                if let Ok(cp) = client.get_currently_playing().await {
                                    let _ = tx.send(AppEvent::NowPlayingLoaded(cp));
                                }
                            }
                            Err(e) => {
                                let _ = tx.send(AppEvent::Error(e.to_string()));
                            }
                        }
                    });
                }
                KeyCode::Enter => {
                    if let Some(dev) = st.devices.get(st.selected).cloned() {
                        if let Some(did) = dev.id.clone() {
                            self.preferred_device_id = Some(did.clone());
                            let client = self.client.clone();
                            let tx = self.tx.clone();
                            let name = dev.name.clone();
                            self.loading_count += 1;
                            self.set_status(tf!("Cambiando salida a «{name}»…", "Switching output to “{name}”…"), false);
                            tokio::spawn(async move {
                                match client.transfer_playback(&did, true).await {
                                    Ok(()) => {
                                        let _ = tx.send(AppEvent::MutationDone {
                                            message: tf!("🔊 Reproduciendo en «{name}».", "🔊 Playing on “{name}”."),
                                            refresh_playlists: false,
                                            refresh_current: false,
                                        });
                                        tokio::time::sleep(Duration::from_millis(400)).await;
                                        if let Ok(cp) = client.get_currently_playing().await {
                                            let _ = tx.send(AppEvent::NowPlayingLoaded(cp));
                                        }
                                    }
                                    Err(e) => {
                                        let _ = tx.send(AppEvent::Error(e.to_string()));
                                    }
                                }
                            });
                        }
                    }
                }
                _ => {
                    self.modal = Some(Modal::Devices(st));
                }
            },
            Modal::SearchInput(mut query) => match key.code {
                KeyCode::Esc => {}
                KeyCode::Enter => {
                    let trimmed = query.trim().to_string();
                    if !trimmed.is_empty() {
                        self.set_status(
                            tf!("Buscando canciones, álbumes y grupos para «{trimmed}»…", "Searching songs, albums and artists for “{trimmed}”…"),
                            false,
                        );
                        self.spawn_search(trimmed);
                    }
                }
                KeyCode::Backspace => {
                    query.pop();
                    self.modal = Some(Modal::SearchInput(query));
                }
                KeyCode::Char(c) => {
                    query.push(c);
                    self.modal = Some(Modal::SearchInput(query));
                }
                _ => {
                    self.modal = Some(Modal::SearchInput(query));
                }
            },
            Modal::CreateOrEditPlaylist(mut form) => match key.code {
                KeyCode::Esc => {}
                KeyCode::Tab | KeyCode::Down => {
                    form.active_field = (form.active_field + 1) % 3;
                    self.modal = Some(Modal::CreateOrEditPlaylist(form));
                }
                KeyCode::BackTab | KeyCode::Up => {
                    form.active_field = (form.active_field + 2) % 3;
                    self.modal = Some(Modal::CreateOrEditPlaylist(form));
                }
                KeyCode::Char(' ') if form.active_field == 2 => {
                    form.public = !form.public;
                    self.modal = Some(Modal::CreateOrEditPlaylist(form));
                }
                KeyCode::Enter => {
                    let name = form.name.trim().to_string();
                    if name.is_empty() {
                        self.set_status(t!("El nombre de la playlist no puede estar vacío.", "The playlist name can't be empty."), true);
                        self.modal = Some(Modal::CreateOrEditPlaylist(form));
                        return;
                    }
                    let desc = form.description.trim().to_string();
                    let public = form.public;
                    let client = self.client.clone();
                    let tx = self.tx.clone();
                    self.loading_count += 1;

                    if let Some(edit_id) = form.editing_id {
                        self.set_status(tf!("Actualizando «{name}»…", "Updating “{name}”…"), false);
                        tokio::spawn(async move {
                            match client
                                .update_playlist(&edit_id, Some(&name), Some(&desc), Some(public))
                                .await
                            {
                                Ok(()) => {
                                    let _ = tx.send(AppEvent::MutationDone {
                                        message: tf!("✓ Playlist «{name}» actualizada.", "✓ Playlist “{name}” updated."),
                                        refresh_playlists: true,
                                        refresh_current: false,
                                    });
                                }
                                Err(e) => {
                                    let _ = tx.send(AppEvent::Error(e.to_string()));
                                }
                            }
                        });
                    } else {
                        self.set_status(tf!("Creando «{name}»…", "Creating “{name}”…"), false);
                        tokio::spawn(async move {
                            match client.create_playlist(&name, &desc, public).await {
                                Ok(pl) => {
                                    let _ = tx.send(AppEvent::MutationDone {
                                        message: tf!("✓ Playlist «{}» creada.", "✓ Playlist “{}” created.", pl.name),
                                        refresh_playlists: true,
                                        refresh_current: false,
                                    });
                                }
                                Err(e) => {
                                    let _ = tx.send(AppEvent::Error(e.to_string()));
                                }
                            }
                        });
                    }
                }
                KeyCode::Backspace => {
                    match form.active_field {
                        0 => {
                            form.name.pop();
                        }
                        1 => {
                            form.description.pop();
                        }
                        _ => {}
                    }
                    self.modal = Some(Modal::CreateOrEditPlaylist(form));
                }
                KeyCode::Char(c) => {
                    match form.active_field {
                        0 => form.name.push(c),
                        1 => form.description.push(c),
                        2 if c == 'x' || c == 'X' => form.public = !form.public,
                        _ => {}
                    }
                    self.modal = Some(Modal::CreateOrEditPlaylist(form));
                }
                _ => {
                    self.modal = Some(Modal::CreateOrEditPlaylist(form));
                }
            },
            Modal::AddToPlaylist(mut state) => {
                let q = state.filter.trim().to_lowercase();
                let targets: Vec<(Option<String>, String)> = {
                    let mut v = vec![(None, t!("\u{f02d1} Canciones que te gustan (Me gusta)", "\u{f02d1} Liked Songs").to_string())];
                    for pl in self.writable_playlists() {
                        if q.is_empty() || pl.name.to_lowercase().contains(&q) {
                            v.push((Some(pl.id.clone()), pl.name.clone()));
                        }
                    }
                    v
                };
                let max_idx = targets.len().saturating_sub(1);
                state.selected = state.selected.min(max_idx);

                match key.code {
                    KeyCode::Esc => {}
                    KeyCode::Up => {
                        state.selected = state.selected.saturating_sub(1);
                        self.modal = Some(Modal::AddToPlaylist(state));
                    }
                    KeyCode::Down => {
                        state.selected = (state.selected + 1).min(max_idx);
                        self.modal = Some(Modal::AddToPlaylist(state));
                    }
                    KeyCode::Backspace => {
                        state.filter.pop();
                        state.selected = 0;
                        self.modal = Some(Modal::AddToPlaylist(state));
                    }
                    KeyCode::Char(c) => {
                        state.filter.push(c);
                        state.selected = 0;
                        self.modal = Some(Modal::AddToPlaylist(state));
                    }
                    KeyCode::Enter => {
                        if let Some((pl_id_opt, pl_name)) = targets.get(state.selected).cloned() {
                            let client = self.client.clone();
                            let tx = self.tx.clone();
                            let uris = state.track_uris.clone();
                            let label = state.label.clone();
                            self.loading_count += 1;
                            self.set_status(tf!("Añadiendo a «{pl_name}»…", "Adding to “{pl_name}”…"), false);

                            tokio::spawn(async move {
                                let is_liked_target = pl_id_opt.is_none();
                                let res = match pl_id_opt {
                                    None => client.save_to_library(&uris).await,
                                    Some(pid) => client.add_tracks_to_playlist(&pid, &uris).await,
                                };
                                match res {
                                    Ok(()) => {
                                        if is_liked_target {
                                            let pairs = uris.into_iter().map(|u| (u, true)).collect();
                                            let _ = tx.send(AppEvent::LikedStatusLoaded(pairs));
                                        }
                                        let _ = tx.send(AppEvent::MutationDone {
                                            message: tf!("✓ Añadido «{label}» a «{pl_name}»", "✓ Added “{label}” to “{pl_name}”"),
                                            refresh_playlists: true,
                                            refresh_current: false,
                                        });
                                    }
                                    Err(e) => {
                                        let _ = tx.send(AppEvent::Error(e.to_string()));
                                    }
                                }
                            });
                        }
                    }
                    _ => {
                        self.modal = Some(Modal::AddToPlaylist(state));
                    }
                }
            }
            Modal::ConfirmDelete(target) => match key.code {
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => {
                    self.set_status(t!("Borrado cancelado.", "Removal cancelled."), false);
                }
                KeyCode::Enter
                | KeyCode::Char('s')
                | KeyCode::Char('S')
                | KeyCode::Char('y')
                | KeyCode::Char('Y') => {
                    let client = self.client.clone();
                    let tx = self.tx.clone();
                    self.loading_count += 1;
                    match target {
                        DeleteTarget::Playlist { id, name } => {
                            self.set_status(tf!("Eliminando playlist «{name}»…", "Removing playlist “{name}”…"), false);
                            tokio::spawn(async move {
                                match client.delete_playlist(&id).await {
                                    Ok(()) => {
                                        let _ = tx.send(AppEvent::MutationDone {
                                            message: tf!("✓ Playlist «{name}» eliminada de tu biblioteca.", "✓ Playlist “{name}” removed from your library."
                                            ),
                                            refresh_playlists: true,
                                            refresh_current: false,
                                        });
                                    }
                                    Err(e) => {
                                        let _ = tx.send(AppEvent::Error(e.to_string()));
                                    }
                                }
                            });
                        }
                        DeleteTarget::PlaylistTrack {
                            playlist_id,
                            playlist_name,
                            uri,
                            title,
                        } => {
                            self.set_status(tf!("Quitando «{title}»…", "Removing “{title}”…"), false);
                            tokio::spawn(async move {
                                match client
                                    .remove_tracks_from_playlist(&playlist_id, &[uri])
                                    .await
                                {
                                    Ok(()) => {
                                        let _ = tx.send(AppEvent::MutationDone {
                                            message: tf!("✓ Quitada «{title}» de «{playlist_name}».", "✓ Removed “{title}” from “{playlist_name}”."
                                            ),
                                            refresh_playlists: true,
                                            refresh_current: true,
                                        });
                                    }
                                    Err(e) => {
                                        let _ = tx.send(AppEvent::Error(e.to_string()));
                                    }
                                }
                            });
                        }
                        DeleteTarget::LikedTrack { uri, title } => {
                            self.set_status(tf!("Quitando «{title}» de Me gusta…", "Removing “{title}” from Liked Songs…"), false);
                            tokio::spawn(async move {
                                match client.remove_from_library(&[uri.clone()]).await {
                                    Ok(()) => {
                                        let _ = tx.send(AppEvent::LikedStatusLoaded(vec![(uri, false)]));
                                        let _ = tx.send(AppEvent::MutationDone {
                                            message: tf!("✓ Quitada «{title}» de Me gusta.", "✓ Removed “{title}” from Liked Songs."),
                                            refresh_playlists: false,
                                            refresh_current: true,
                                        });
                                    }
                                    Err(e) => {
                                        let _ = tx.send(AppEvent::Error(e.to_string()));
                                    }
                                }
                            });
                        }
                        DeleteTarget::SavedAlbum { uri, name } => {
                            self.set_status(tf!("Quitando álbum «{name}»…", "Removing album “{name}”…"), false);
                            tokio::spawn(async move {
                                match client.remove_from_library(&[uri]).await {
                                    Ok(()) => {
                                        let _ = tx.send(AppEvent::MutationDone {
                                            message: tf!("✓ Álbum «{name}» quitado de tu biblioteca.", "✓ Album “{name}” removed from your library."
                                            ),
                                            refresh_playlists: false,
                                            refresh_current: true,
                                        });
                                    }
                                    Err(e) => {
                                        let _ = tx.send(AppEvent::Error(e.to_string()));
                                    }
                                }
                            });
                        }
                    }
                }
                _ => {
                    self.modal = Some(Modal::ConfirmDelete(target));
                }
            },
        }
    }

    fn seek_position(&self, col: u16, row: u16) -> Option<u64> {
        let bar = self.areas.progress;
        if !rect_contains(bar, col, row) {
            return None;
        }
        let duration = self.now_playing_track()?.duration_ms;
        let fraction = (col - bar.x) as f64 / bar.width.saturating_sub(1).max(1) as f64;
        Some(((duration as f64 * fraction).round() as u64).min(duration.saturating_sub(1)))
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent) {
        let col = mouse.column;
        let row = mouse.row;
        match self.modal {
            Some(Modal::Artists(ref artists, _)) => {
                if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                    if let Some(&(_, i)) = self
                        .areas
                        .artist_choices
                        .iter()
                        .find(|(r, _)| rect_contains(*r, col, row))
                    {
                        let artist = artists[i].clone();
                        self.modal = None;
                        self.open_artist(artist);
                    }
                }
                return;
            }

            Some(Modal::Queue | Modal::Lyrics) => match mouse.kind {
                MouseEventKind::ScrollDown if matches!(self.modal, Some(Modal::Queue)) => {
                    return self.move_queue(1);
                }
                MouseEventKind::ScrollUp if matches!(self.modal, Some(Modal::Queue)) => {
                    return self.move_queue(-1);
                }
                MouseEventKind::Down(MouseButton::Left) => {
                    if let Some(i) = self.queue_row_at(col, row) {
                        self.queue_cursor = i;
                        return self.play_queue_track(i);
                    }
                    if !rect_contains(self.areas.player, col, row) {
                        if let Some(&(_, action)) = self
                            .areas
                            .buttons
                            .iter()
                            .find(|(rect, _)| rect_contains(*rect, col, row))
                        {
                            let toggle = matches!(
                                (&self.modal, action),
                                (Some(Modal::Queue), ToolbarAction::Queue)
                                    | (Some(Modal::Lyrics), ToolbarAction::Lyrics)
                            );
                            self.modal = None;
                            if !toggle {
                                self.trigger_action(action);
                            }
                        }
                        return;
                    }
                }
                _ => return,
            },
            Some(_) => return,
            None => {}
        }

        if rect_contains(self.areas.queue, col, row) {
            match mouse.kind {
                // Drawing clamps the offset to the last page.
                MouseEventKind::ScrollDown => self.queue_scroll += 1,
                MouseEventKind::ScrollUp => self.queue_scroll = self.queue_scroll.saturating_sub(1),
                MouseEventKind::Down(MouseButton::Left) => match self.queue_row_at(col, row) {
                    Some(i) => self.play_queue_track(i),
                    None => self.trigger_action(ToolbarAction::Queue),
                },
                _ => {}
            }
            return;
        }

        match mouse.kind {
            MouseEventKind::ScrollDown => {
                if rect_contains(self.areas.sidebar, col, row) {
                    self.focus = Focus::Sidebar;
                } else if rect_contains(self.areas.content, col, row) {
                    self.focus = Focus::Content;
                }
                self.move_selection(2);
            }
            MouseEventKind::ScrollUp => {
                if rect_contains(self.areas.sidebar, col, row) {
                    self.focus = Focus::Sidebar;
                } else if rect_contains(self.areas.content, col, row) {
                    self.focus = Focus::Content;
                }
                self.move_selection(-2);
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(&(_, link, playing)) = self.areas.links.iter()
                    .find(|(r, _, _)| rect_contains(*r, col, row))
                {
                    self.modal = None;
                    self.open_track_link(link, playing);
                    return;
                }
                if let Some(ms) = self.seek_position(col, row) {
                    self.handle_media_key(MediaKeyAction::SeekTo(ms));
                    return;
                }
                if let Some(&(_, column)) = self
                    .areas
                    .headers
                    .iter()
                    .find(|(rect, _)| rect_contains(*rect, col, row))
                {
                    self.sort_tracks(column);
                    return;
                }
                for (rect, action) in self.areas.buttons.clone() {
                    if rect_contains(rect, col, row) {
                        self.trigger_action(action);
                        return;
                    }
                }
                for (rect, tab_action) in self.areas.view_tabs.clone() {
                    if rect_contains(rect, col, row) {
                        self.focus = Focus::Content;
                        self.apply_view_tab(tab_action);
                        return;
                    }
                }
                if rect_contains(self.areas.filter, col, row) {
                    self.focus = Focus::Filter;
                    return;
                }
                if rect_contains(self.areas.sidebar, col, row) {
                    self.focus = Focus::Sidebar;
                    let inner_y = row.saturating_sub(self.areas.sidebar.y + 1) as usize;
                    let offset = self.sidebar_state.offset();
                    let clicked = offset + inner_y;
                    if clicked < self.sidebar_entries.len() {
                        self.sidebar_state.select(Some(clicked));
                        self.activate_sidebar_selection();
                    }
                    return;
                }
                if rect_contains(self.areas.content, col, row) {
                    let was_content = self.focus == Focus::Content;
                    self.focus = Focus::Content;
                    if row >= self.areas.content.y + 2 {
                        let inner_y = (row - (self.areas.content.y + 2)) as usize;
                        let offset = self.table_state.offset();
                        let clicked = offset + inner_y;
                        let len = self.visible_content_len();
                        if clicked < len {
                            let already_selected =
                                was_content && self.table_state.selected() == Some(clicked);
                            self.table_state.select(Some(clicked));
                            if let Some(&(_, column)) = self
                                .areas
                                .headers
                                .iter()
                                .find(|(r, _)| col >= r.x && col < r.right())
                            {
                                let link = match column {
                                    TrackColumn::Artist => Some(TrackLink::Artist),
                                    TrackColumn::Album => Some(TrackLink::Album),
                                    _ => None,
                                };
                                if let Some(link) = link {
                                    self.open_track_link(link, false);
                                    return;
                                }
                            }
                            self.sync_cover_for_selection();
                            if already_selected {
                                self.handle_enter();
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub fn visible_content_len(&self) -> usize {
        if self.is_showing_artists() {
            self.filtered_artist_indices().len()
        } else if self.is_showing_albums() {
            self.filtered_album_indices().len()
        } else {
            self.filtered_track_indices().len()
        }
    }

    fn move_selection(&mut self, delta: isize) {
        match self.focus {
            Focus::Sidebar => {
                let len = self.sidebar_entries.len();
                if len == 0 {
                    return;
                }
                let cur = self.sidebar_state.selected().unwrap_or(0) as isize;
                let next = (cur + delta).clamp(0, (len - 1) as isize) as usize;
                self.sidebar_state.select(Some(next));
            }
            Focus::Content | Focus::Filter => {
                let len = self.visible_content_len();
                if len == 0 {
                    self.table_state.select(None);
                    return;
                }
                let cur = self.table_state.selected().unwrap_or(0) as isize;
                let next = (cur + delta).clamp(0, (len - 1) as isize) as usize;
                self.table_state.select(Some(next));
            }
        }
        self.sync_cover_for_selection();
    }

    fn select_first(&mut self) {
        match self.focus {
            Focus::Sidebar => {
                if !self.sidebar_entries.is_empty() {
                    self.sidebar_state.select(Some(0));
                }
            }
            Focus::Content | Focus::Filter => {
                if self.visible_content_len() > 0 {
                    self.table_state.select(Some(0));
                }
            }
        }
        self.sync_cover_for_selection();
    }

    fn select_last(&mut self) {
        match self.focus {
            Focus::Sidebar => {
                if !self.sidebar_entries.is_empty() {
                    self.sidebar_state
                        .select(Some(self.sidebar_entries.len() - 1));
                }
            }
            Focus::Content | Focus::Filter => {
                let len = self.visible_content_len();
                if len > 0 {
                    self.table_state.select(Some(len - 1));
                }
            }
        }
        self.sync_cover_for_selection();
    }
}

fn rect_contains(rect: Rect, col: u16, row: u16) -> bool {
    col >= rect.x
        && col < rect.x.saturating_add(rect.width)
        && row >= rect.y
        && row < rect.y.saturating_add(rect.height)
}

pub async fn run_tui_with_media(
    mut client: SpotifyClient,
    media_update_tx: Option<std::sync::mpsc::Sender<MediaUpdate>>,
    media_action_rx: Option<mpsc::UnboundedReceiver<MediaKeyAction>>,
) -> Result<()> {
    if !client.auth().has_token() {
        eprintln!("{}", tf!("No hay sesión activa de Spotify. Iniciando login OAuth…", "You are not logged in to Spotify. Starting OAuth login…"));
        client.login().await?;
    }

    // Start Soloist headless Spotify Connect engine (auto-stops when TUI exits!)
    let _soloist_guard = SoloistGuard::start_if_ready();
    let soloist_state = _soloist_guard.state.clone();

    // Detect Kitty/Sixel/iTerm2 graphics protocol before raw mode; fallback to crisp Unicode halfblocks.
    let picker = Picker::from_query_stdio().unwrap_or_else(|_| Picker::from_fontsize((8, 16)));

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    // CSI 22/23 t save and restore the title where the terminal supports it.
    execute!(stdout, Print("\x1b[22;2t"), EnterAlternateScreen, EnableMouseCapture)?;

    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let (tx, mut rx) = mpsc::unbounded_channel();

    // Bridge OS hardware media key events into AppEvent
    if let Some(mut mrx) = media_action_rx {
        let tx_clone = tx.clone();
        tokio::spawn(async move {
            while let Some(act) = mrx.recv().await {
                if tx_clone.send(AppEvent::MediaKey(act)).is_err() {
                    break;
                }
            }
        });
    }

    let mut app = App::new(client, tx, picker, soloist_state, media_update_tx.clone());
    app.load_initial();

    let mut title = String::new();
    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(120));

    let res: Result<()> = loop {
        terminal.draw(|f| ui::draw(f, &mut app))?;

        let new_title = app.terminal_title();
        if new_title != title {
            execute!(terminal.backend_mut(), SetTitle(&new_title))?;
            title = new_title;
        }

        if app.should_quit {
            break Ok(());
        }

        tokio::select! {
            maybe_ev = events.next() => {
                if let Some(Ok(ev)) = maybe_ev {
                    match ev {
                        Event::Key(k) => app.handle_key(k),
                        Event::Mouse(m) => app.handle_mouse(m),
                        Event::Resize(_, _) => {}
                        _ => {}
                    }
                }
            }
            Some(app_ev) = rx.recv() => {
                app.handle_event(app_ev);
            }
            _ = tick.tick() => {
                app.spinner_tick = app.spinner_tick.wrapping_add(1);
                // Auto-refresh "Now Playing" every ~5 seconds (42 * 120ms)
                if app.spinner_tick % 42 == 0 {
                    app.spawn_load_now_playing();
                }
                if app.docked_queue_needs_refresh() {
                    app.spawn_load_queue();
                }
            }
        }
    };

    if let Some(ref mtx) = media_update_tx {
        let _ = mtx.send(MediaUpdate::Shutdown);
    }

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture,
        SetTitle(""),
        Print("\x1b[23;2t")
    )?;
    terminal.show_cursor()?;

    res
}
