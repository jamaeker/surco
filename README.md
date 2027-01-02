# Surco

**English** · [Castellano](README.es.md)

CLI, **interactive TUI with cover art** and **MCP server** in Rust for managing your Spotify library (compatible with the 2026 Spotify Web API endpoints).

![Surco in a terminal: library, playback queue, song list, cover art and player](docs/screenshot.png)

<sub>Demo screenshot with made-up songs, artists and cover art.</sub>

- Browse your library, playlists, discographies and new releases, with cover art in the terminal.
- Control playback, the queue, volume and devices with the keyboard or mouse.
- Follow synced lyrics from your own `.lrc` files.
- Manage playlists from the command line or from an AI assistant over MCP.

## Quick start

With [Rust](https://rustup.rs) and a Spotify Premium account:

```bash
git clone https://github.com/jamaeker/surco.git
cd surco
cargo install --path . --locked
surco setup   # walks you through creating and saving your Client ID
surco         # opens the interface
```

Each step is explained below. If something goes wrong, see [Troubleshooting](#troubleshooting).

> Unofficial personal project, not affiliated with Spotify. The interface is available in English and Spanish.

## Requirements

- A **Spotify Premium** account and your own app in the [developer dashboard](https://developer.spotify.com/dashboard). Surco does not include any keys.
- **Rust 1.89** or later ([rustup.rs](https://rustup.rs)).
- macOS or Linux. System media keys only work on macOS.
- A terminal with a [Nerd Font](https://www.nerdfonts.com/) for the icons. Ghostty, Kitty and iTerm2 show cover art at full quality.

## Set up your Spotify Client ID

1. Go to the [developer dashboard](https://developer.spotify.com/dashboard) and click **Create app**.
2. Enter any name and description.
3. Under **Redirect URIs**, add exactly `http://127.0.0.1:8888/callback` (`localhost` does not work).
4. If asked to choose an API, tick **Web API**. Accept the terms and save.
5. Copy the **Client ID** and run:

```bash
surco setup
```

The wizard asks for the Client ID, saves it and opens your browser so you can authorize your account. **You don't need the Client secret**: Surco uses OAuth with PKCE.

You can also pass the Client ID with the `SPOTIFY_CLIENT_ID` variable or the `--client-id` option, which take priority over the saved one. To log in again, run `surco login`.

Personal Spotify apps allow up to five authorized users and are for non-commercial use. That is why everyone should use their own.

### Language

Surco follows your system language: Spanish if your system is in Spanish, English otherwise. To change it, press `T` inside the app or run:

```bash
surco language en   # or es
```

Your choice is saved. For a single run, use `--lang en` or the `SURCO_LANG` variable.

### Where your data is stored

| | macOS | Linux |
|---|---|---|
| Client ID and session | `~/Library/Application Support/surco/` | `~/.config/surco/` |
| Cached covers | `~/Library/Caches/surco/covers/` | `~/.cache/surco/covers/` |

Only your user can read `config.json` and `token.json`. Don't share `token.json`: it gives access to your account. To log out, delete it and remove access at [spotify.com/account/apps](https://www.spotify.com/account/apps/).

### Optional: play without opening Spotify

Surco controls whichever Spotify device you have open. If you install [Spotify Soloist](https://developer.spotify.com/personal/documentation/soloist), it can play on its own. Generate your own key in the developer dashboard and run:

```bash
surco soloist setup   # asks for the key
surco soloist pair    # pairs the device, only once
```

## Interactive TUI

```bash
surco
# or explicitly:
surco tui
```

The first time, pick a section in the library on the left, move with the arrow keys and press `Enter` on a song to play it. You need an open Spotify device (phone, desktop or web) or [Soloist](#optional-play-without-opening-spotify). Press `D` to choose where it plays and `?` for help.

### Keyboard shortcuts

Almost everything also works with the mouse: buttons, tabs, headers, artist and album names, the queue and the progress bar.

| Navigation | |
|---|---|
| `↑` `↓` or `j` `k` | Move the selection |
| `Tab` `←` `→` | Switch between library and content |
| `Enter` | Open a playlist, album or artist, or play the song |
| `Esc` | Go back to the previous view or clear the filter |
| `i` / `o` | Open the song's artist / album |
| `w` | Go to “Now playing” |
| `/` | Filter by song, artist, album or year |
| `s` | Search all of Spotify |
| `1` `2` `3`… | Switch tabs in Search, Recent and Top music |

| Playback | |
|---|---|
| `Space` | Pause or resume |
| `[` / `]` | Previous / next song |
| `+` / `-` | Volume up / down |
| `z` / `R` | Shuffle / repeat |
| `D` | Choose device |
| `c` / `L` | Show the queue / lyrics |
| `f` / `A` | Add the current song to favorites / to a playlist |

| Library | |
|---|---|
| `a` | Add the selected song to a playlist or to *Liked Songs* |
| `n` / `e` | Create / edit a playlist |
| `d` | Delete a playlist or remove a song or album (asks for confirmation) |
| `r` | Reload |
| `T` | Switch the language between English and Spanish |
| `?` / `q` | Help / quit |

### Player and actions

- Click the progress bar to jump to another position. The played part changes from green to amber and then red. The time on the right is not clickable.
- In the song table, click a header to sort. A second click reverses the order and a third restores it. You can also click the `#` header. When you play from a sorted view, Surco sends up to 50 Spotify tracks starting from the selection.
- Long text scrolls in the selected row and in the player.
- The terminal tab title shows the current song.
- Press `c` to see the Spotify queue. Use the arrow keys or the wheel to browse it, and `Enter` or a click to play a song. The queue updates when the track changes. In large windows (145 columns or more, and tall enough) it also stays visible below the library: the wheel scrolls it, clicking a song plays it and clicking the title opens the full view.
- Press `L` for synced lyrics. Save your LRC files as UTF-8 in the `lyrics` folder of Surco's configuration (on macOS, `~/Library/Application Support/surco/lyrics/`; on Linux, `~/.config/surco/lyrics/`). Name them `Spotify_ID.lrc` or `Artist - Title.lrc`. If the file is missing, the panel shows the expected path. Several timestamps per line and the `[offset:...]` setting in milliseconds are supported.
- In both panels, `r` refreshes and `Esc` closes. The progress bar, the space bar and the `[` and `]` keys keep working.

## CLI commands

```bash
surco playlists
surco tracks <playlist_id>
surco liked --limit 100
surco search "Daft Punk"
surco create-playlist "Focus" --description "For coding"
surco add <playlist_id> spotify:track:...
surco remove <playlist_id> spotify:track:...
surco delete-playlist <playlist_id>
```

Run `surco --help` to see them all.

## MCP server (`surco mcp`)

The same binary exposes an MCP server over `stdio` with 17 tools (`list_playlists`, `get_playlist_tracks`, `create_playlist`, `update_playlist`, `delete_playlist`, `add_tracks_to_playlist`, `remove_tracks_from_playlist`, `reorder_playlist_tracks`, `list_liked_tracks`, `list_saved_albums`, `get_album_tracks`, `save_to_library`, `remove_from_library`, `search_spotify`, `get_currently_playing`, `playback_control`, `get_me`).

Set it up once with `surco setup` and add it to your MCP client:

```json
{
  "mcpServers": {
    "surco": { "command": "surco", "args": ["mcp"] }
  }
}
```

If the client can't find the command, use the full path (`~/.cargo/bin/surco`, with your home folder spelled out).

## Troubleshooting

| Problem | What to do |
|---|---|
| Spotify shows `INVALID_CLIENT` or a *redirect URI* error | Check that the Client ID is correct and that your app includes exactly `http://127.0.0.1:8888/callback`. |
| “Could not open local port 127.0.0.1:8888” | Another program is using port 8888. Close it and run `surco login`. |
| Error 403 when using an account other than yours | Add that account to your app's authorized users in the developer dashboard. |
| “Could not play” or there is no sound | Open Spotify on a device and choose it with `D`. |
| “Could not refresh the token” | Log in again with `surco login`. |
| Squares appear instead of icons | Choose a [Nerd Font](https://www.nerdfonts.com/) in your terminal. |
| The cover art looks pixelated | Your terminal doesn't support images. Try Ghostty, Kitty or iTerm2. |
| The “Up next” panel doesn't appear | Make the window at least 145 columns wide, or press `c`. |
| `surco: command not found` | Add `~/.cargo/bin` to your `PATH`. |

To update, run `git pull` and `cargo install --path . --locked` in the project folder.

## Development

```bash
cargo test --locked
cargo run
```

When reporting a bug, don't include `token.json` or your Client ID.

## License

[MIT](LICENSE)
