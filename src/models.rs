use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UserProfile {
    pub id: String,
    pub display_name: Option<String>,
    pub product: Option<String>,
    pub country: Option<String>,
    #[serde(default)]
    pub images: Vec<SpotifyImage>,
}

impl UserProfile {
    pub fn name(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.id)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SpotifyImage {
    pub url: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SpotifyArtist {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub uri: Option<String>,
    #[serde(default)]
    pub images: Vec<SpotifyImage>,
}

impl SpotifyArtist {
    pub fn best_image_url(&self) -> Option<&str> {
        best_image(&self.images)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SpotifyAlbum {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub uri: Option<String>,
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub total_tracks: Option<u32>,
    #[serde(default)]
    pub album_type: Option<String>,
    #[serde(default)]
    pub artists: Vec<SpotifyArtist>,
    #[serde(default)]
    pub images: Vec<SpotifyImage>,
}

impl SpotifyAlbum {
    pub fn artists_str(&self) -> String {
        if self.artists.is_empty() {
            t!("Artista desconocido", "Unknown artist").to_string()
        } else {
            self.artists
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        }
    }

    pub fn best_image_url(&self) -> Option<&str> {
        best_image(&self.images)
    }

    pub fn release_year(&self) -> String {
        self.release_date
            .as_deref()
            .map(|d| d.chars().take(4).collect::<String>())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "—".to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SpotifyTrack {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub uri: String,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub explicit: bool,
    #[serde(default)]
    pub track_number: Option<u32>,
    #[serde(default)]
    pub artists: Vec<SpotifyArtist>,
    #[serde(default)]
    pub album: Option<SpotifyAlbum>,
    #[serde(default)]
    pub is_local: Option<bool>,
}

impl SpotifyTrack {
    pub fn artists_str(&self) -> String {
        if self.artists.is_empty() {
            t!("Artista desconocido", "Unknown artist").to_string()
        } else {
            self.artists
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        }
    }

    pub fn album_name(&self) -> &str {
        self.album
            .as_ref()
            .map(|a| a.name.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(t!("Sin álbum", "No album"))
    }

    pub fn release_date(&self) -> Option<&str> {
        self.album
            .as_ref()
            .and_then(|a| a.release_date.as_deref())
            .filter(|s| !s.is_empty())
    }

    pub fn release_year(&self) -> String {
        self.release_date()
            .map(|d| d.chars().take(4).collect::<String>())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "—".to_string())
    }

    pub fn best_image_url(&self) -> Option<&str> {
        self.album.as_ref().and_then(|a| best_image(&a.images))
    }

    pub fn duration_str(&self) -> String {
        format_duration(self.duration_ms)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PlaylistOwner {
    #[serde(default)]
    pub id: String,
    pub display_name: Option<String>,
}

impl PlaylistOwner {
    pub fn name(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.id)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PlaylistCountRef {
    #[serde(default)]
    pub total: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PlaylistSummary {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub public: Option<bool>,
    #[serde(default)]
    pub collaborative: Option<bool>,
    #[serde(default)]
    pub uri: String,
    #[serde(default)]
    pub owner: PlaylistOwner,
    #[serde(default)]
    pub images: Option<Vec<SpotifyImage>>,
    #[serde(default)]
    pub tracks: Option<PlaylistCountRef>,
    #[serde(default)]
    pub items: Option<PlaylistCountRef>,
    #[serde(default)]
    pub snapshot_id: Option<String>,
}

impl PlaylistSummary {
    pub fn total_tracks(&self) -> u32 {
        self.items
            .as_ref()
            .or(self.tracks.as_ref())
            .map(|r| r.total)
            .unwrap_or(0)
    }

    pub fn best_image_url(&self) -> Option<&str> {
        self.images.as_deref().and_then(best_image)
    }

    pub fn is_writable_by(&self, user_id: &str) -> bool {
        self.owner.id == user_id || self.collaborative.unwrap_or(false)
    }

    pub fn clean_description(&self) -> String {
        let raw = self.description.as_deref().unwrap_or("").trim();
        raw.replace("&amp;", "&")
            .replace("&quot;", "\"")
            .replace("&#x27;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Paging<T> {
    #[serde(default = "Vec::new")]
    pub items: Vec<T>,
    #[serde(default)]
    pub total: u32,
    #[serde(default)]
    pub limit: u32,
    #[serde(default)]
    pub offset: u32,
    pub next: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PlaylistItemEntry {
    pub added_at: Option<String>,
    #[serde(default)]
    pub is_local: bool,
    #[serde(alias = "item")]
    pub track: Option<SpotifyTrack>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SavedTrackEntry {
    pub added_at: Option<String>,
    pub track: SpotifyTrack,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SavedAlbumEntry {
    pub added_at: Option<String>,
    pub album: SpotifyAlbum,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PlayHistoryEntry {
    pub played_at: Option<String>,
    pub track: SpotifyTrack,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RecentlyPlayedResponse {
    #[serde(default = "Vec::new")]
    pub items: Vec<PlayHistoryEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchResponse {
    pub tracks: Option<Paging<SpotifyTrack>>,
    pub albums: Option<Paging<SpotifyAlbum>>,
    pub artists: Option<Paging<SpotifyArtist>>,
    pub playlists: Option<Paging<Option<PlaylistSummary>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SpotifyDevice {
    pub id: Option<String>,
    #[serde(default)]
    pub is_active: bool,
    #[serde(default)]
    pub is_private_session: bool,
    #[serde(default)]
    pub is_restricted: bool,
    #[serde(default)]
    pub name: String,
    #[serde(rename = "type", default)]
    pub device_type: String,
    pub volume_percent: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DevicesResponse {
    #[serde(default)]
    pub devices: Vec<SpotifyDevice>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CurrentlyPlaying {
    #[serde(default)]
    pub is_playing: bool,
    pub progress_ms: Option<u64>,
    pub item: Option<SpotifyTrack>,
    #[serde(default)]
    pub device: Option<SpotifyDevice>,
    #[serde(default)]
    pub shuffle_state: Option<bool>,
    #[serde(default)]
    pub repeat_state: Option<String>,
}

pub fn best_image(images: &[SpotifyImage]) -> Option<&str> {
    if images.is_empty() {
        return None;
    }
    // Prefer high-res (~640px) image for sharp Retina rendering in Kitty/Ghostty/iTerm2
    images
        .iter()
        .max_by_key(|img| img.width.unwrap_or(0))
        .or_else(|| images.first())
        .map(|i| i.url.as_str())
}

pub fn format_duration(ms: u64) -> String {
    let total_secs = ms / 1000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins}:{secs:02}")
}
