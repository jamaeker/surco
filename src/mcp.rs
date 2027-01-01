use crate::spotify::SpotifyClient;
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub async fn run_mcp_server(client: SpotifyClient) -> Result<()> {
    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut lines = BufReader::new(stdin).lines();

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                });
                write_json(&mut stdout, &err).await?;
                continue;
            }
        };

        let id = req.get("id").cloned();
        let method = req
            .get("method")
            .and_then(|m| m.as_str())
            .unwrap_or_default();
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        // Notifications (no id) do not expect a response
        if id.is_none() {
            continue;
        }
        let id = id.unwrap();

        let response = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": "surco-spotify",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            }),
            "ping" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {}
            }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "tools": tool_definitions()
                }
            }),
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(|n| n.as_str())
                    .unwrap_or_default();
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));

                match dispatch_tool(&client, name, &args).await {
                    Ok(value) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{
                                "type": "text",
                                "text": serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
                            }],
                            "isError": false
                        }
                    }),
                    Err(e) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{
                                "type": "text",
                                "text": format!("Error: {e}")
                            }],
                            "isError": true
                        }
                    }),
                }
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32601,
                    "message": format!("Method not found: {method}")
                }
            }),
        };

        write_json(&mut stdout, &response).await?;
    }

    Ok(())
}

async fn write_json(stdout: &mut tokio::io::Stdout, val: &Value) -> Result<()> {
    let mut s = serde_json::to_string(val)?;
    s.push('\n');
    stdout.write_all(s.as_bytes()).await?;
    stdout.flush().await?;
    Ok(())
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args.get(key)
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| anyhow!("{}", tf!("Falta el parámetro obligatorio '{key}'", "Missing required parameter '{key}'")))
}

fn str_vec_arg(args: &Value, key: &str) -> Result<Vec<String>> {
    let arr = args
        .get(key)
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow!("{}", tf!("Falta el array obligatorio '{key}'", "Missing required array '{key}'")))?;
    let out: Vec<String> = arr
        .iter()
        .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .collect();
    if out.is_empty() {
        return Err(anyhow!("{}", tf!("El array '{key}' no puede estar vacío", "Array '{key}' can't be empty")));
    }
    Ok(out)
}

async fn dispatch_tool(client: &SpotifyClient, name: &str, args: &Value) -> Result<Value> {
    match name {
        "get_me" => Ok(serde_json::to_value(client.get_me().await?)?),
        "list_playlists" => {
            let playlists = client.list_playlists().await?;
            let compact: Vec<Value> = playlists
                .into_iter()
                .map(|p| {
                    json!({
                        "id": p.id,
                        "name": p.name,
                        "description": p.clean_description(),
                        "public": p.public,
                        "collaborative": p.collaborative,
                        "total_tracks": p.total_tracks(),
                        "owner": p.owner.name(),
                        "uri": p.uri,
                        "image": p.best_image_url(),
                    })
                })
                .collect();
            Ok(json!({ "count": compact.len(), "playlists": compact }))
        }
        "get_playlist_tracks" => {
            let pid = str_arg(args, "playlist_id")?;
            let tracks = client.get_playlist_tracks(pid).await?;
            let compact: Vec<Value> = tracks
                .into_iter()
                .enumerate()
                .map(|(i, t)| {
                    json!({
                        "position": i,
                        "name": t.name,
                        "artists": t.artists_str(),
                        "album": t.album_name(),
                        "duration": t.duration_str(),
                        "uri": t.uri,
                        "id": t.id,
                    })
                })
                .collect();
            Ok(json!({ "count": compact.len(), "tracks": compact }))
        }
        "create_playlist" => {
            let name = str_arg(args, "name")?;
            let desc = args
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let public = args
                .get("public")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let pl = client.create_playlist(name, desc, public).await?;
            Ok(json!({
                "id": pl.id,
                "name": pl.name,
                "uri": pl.uri,
                "public": pl.public,
            }))
        }
        "update_playlist" => {
            let pid = str_arg(args, "playlist_id")?;
            let name = args.get("name").and_then(|v| v.as_str());
            let desc = args.get("description").and_then(|v| v.as_str());
            let public = args.get("public").and_then(|v| v.as_bool());
            client.update_playlist(pid, name, desc, public).await?;
            Ok(json!({ "ok": true, "playlist_id": pid }))
        }
        "delete_playlist" => {
            let pid = str_arg(args, "playlist_id")?;
            client.delete_playlist(pid).await?;
            Ok(json!({ "ok": true, "removed_playlist_id": pid }))
        }
        "add_tracks_to_playlist" => {
            let pid = str_arg(args, "playlist_id")?;
            let uris = str_vec_arg(args, "uris")?;
            client.add_tracks_to_playlist(pid, &uris).await?;
            Ok(json!({ "ok": true, "added": uris.len(), "playlist_id": pid }))
        }
        "remove_tracks_from_playlist" => {
            let pid = str_arg(args, "playlist_id")?;
            let uris = str_vec_arg(args, "uris")?;
            client.remove_tracks_from_playlist(pid, &uris).await?;
            Ok(json!({ "ok": true, "removed": uris.len(), "playlist_id": pid }))
        }
        "reorder_playlist_tracks" => {
            let pid = str_arg(args, "playlist_id")?;
            let range_start = args
                .get("range_start")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("{}", tf!("Falta 'range_start'", "Missing 'range_start'")))? as usize;
            let insert_before = args
                .get("insert_before")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("{}", tf!("Falta 'insert_before'", "Missing 'insert_before'")))? as usize;
            let range_length = args
                .get("range_length")
                .and_then(|v| v.as_u64())
                .unwrap_or(1) as usize;
            client
                .reorder_playlist_tracks(pid, range_start, insert_before, range_length)
                .await?;
            Ok(json!({ "ok": true }))
        }
        "list_liked_tracks" => {
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(50)
                .min(500) as usize;
            let tracks = client.list_liked_tracks(limit).await?;
            let compact: Vec<Value> = tracks
                .into_iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "artists": t.artists_str(),
                        "album": t.album_name(),
                        "duration": t.duration_str(),
                        "uri": t.uri,
                    })
                })
                .collect();
            Ok(json!({ "count": compact.len(), "tracks": compact }))
        }
        "list_saved_albums" => {
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(50)
                .min(200) as usize;
            let albums = client.list_saved_albums(limit).await?;
            let compact: Vec<Value> = albums
                .into_iter()
                .map(|a| {
                    json!({
                        "id": a.id,
                        "name": a.name,
                        "artists": a.artists_str(),
                        "release_date": a.release_date,
                        "total_tracks": a.total_tracks,
                        "uri": a.uri,
                    })
                })
                .collect();
            Ok(json!({ "count": compact.len(), "albums": compact }))
        }
        "get_album_tracks" => {
            let aid = str_arg(args, "album_id")?;
            let tracks = client.get_album_tracks_by_id(aid).await?;
            let compact: Vec<Value> = tracks
                .into_iter()
                .map(|t| {
                    json!({
                        "track_number": t.track_number,
                        "name": t.name,
                        "artists": t.artists_str(),
                        "duration": t.duration_str(),
                        "uri": t.uri,
                    })
                })
                .collect();
            Ok(json!({ "count": compact.len(), "tracks": compact }))
        }
        "save_to_library" => {
            let uris = str_vec_arg(args, "uris")?;
            client.save_to_library(&uris).await?;
            Ok(json!({ "ok": true, "saved": uris.len() }))
        }
        "remove_from_library" => {
            let uris = str_vec_arg(args, "uris")?;
            client.remove_from_library(&uris).await?;
            Ok(json!({ "ok": true, "removed": uris.len() }))
        }
        "search_spotify" => {
            let q = str_arg(args, "query")?;
            let types = args
                .get("types")
                .and_then(|v| v.as_str())
                .unwrap_or("track,album,artist");
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(10) as u32;
            let sr = client.search(q, types, limit, 0).await?;
            let tracks: Vec<Value> = sr
                .tracks
                .map(|p| {
                    p.items
                        .into_iter()
                        .map(|t| {
                            json!({
                                "name": t.name,
                                "artists": t.artists_str(),
                                "album": t.album_name(),
                                "duration": t.duration_str(),
                                "uri": t.uri,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let albums: Vec<Value> = sr
                .albums
                .map(|p| {
                    p.items
                        .into_iter()
                        .map(|a| {
                            json!({
                                "id": a.id,
                                "name": a.name,
                                "artists": a.artists_str(),
                                "release_date": a.release_date,
                                "uri": a.uri,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let artists: Vec<Value> = sr
                .artists
                .map(|p| {
                    p.items
                        .into_iter()
                        .map(|a| json!({ "id": a.id, "name": a.name, "uri": a.uri }))
                        .collect()
                })
                .unwrap_or_default();
            Ok(json!({ "tracks": tracks, "albums": albums, "artists": artists }))
        }
        "get_currently_playing" => {
            let cp = client.get_currently_playing().await?;
            Ok(serde_json::to_value(cp)?)
        }
        "playback_control" => {
            let action = str_arg(args, "action")?;
            let did = client.resolve_device_id(None).await;
            match action {
                "play" => {
                    let ctx = args.get("context_uri").and_then(|v| v.as_str());
                    let uris: Option<Vec<String>> = args
                        .get("uris")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|x| x.as_str().map(str::to_string))
                                .collect()
                        });
                    client
                        .playback_play(did.as_deref(), ctx, None, uris.as_deref())
                        .await?;
                }
                "pause" => client.playback_pause(did.as_deref()).await?,
                "next" => client.playback_next(did.as_deref()).await?,
                "previous" => client.playback_previous(did.as_deref()).await?,
                other => return Err(anyhow!("{}", tf!("Acción no soportada: {other}", "Unsupported action: {other}"))),
            }
            Ok(json!({ "ok": true, "action": action }))
        }
        _ => Err(anyhow!("{}", tf!("Tool desconocida: {name}", "Unknown tool: {name}"))),
    }
}

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "get_me",
            "description": t!("Obtiene el perfil del usuario actual de Spotify.", "Gets the current Spotify user's profile."),
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "list_playlists",
            "description": t!("Lista todas las playlists de la biblioteca del usuario en Spotify.", "Lists all playlists in the user's Spotify library."),
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "get_playlist_tracks",
            "description": t!("Lista las canciones de una playlist por su playlist_id.", "Lists the songs in a playlist by playlist_id."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "playlist_id": { "type": "string", "description": t!("ID de la playlist de Spotify", "Spotify playlist ID") }
                },
                "required": ["playlist_id"]
            }
        }),
        json!({
            "name": "create_playlist",
            "description": t!("Crea una nueva playlist en la cuenta del usuario.", "Creates a playlist in the user's account."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": t!("Nombre de la playlist", "Playlist name") },
                    "description": { "type": "string", "description": t!("Descripción opcional", "Optional description") },
                    "public": { "type": "boolean", "description": t!("true = pública, false = privada (por defecto false)", "true = public, false = private (default false)") }
                },
                "required": ["name"]
            }
        }),
        json!({
            "name": "update_playlist",
            "description": t!("Modifica el nombre, descripción o visibilidad de una playlist.", "Changes a playlist's name, description or visibility."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "playlist_id": { "type": "string" },
                    "name": { "type": "string" },
                    "description": { "type": "string" },
                    "public": { "type": "boolean" }
                },
                "required": ["playlist_id"]
            }
        }),
        json!({
            "name": "delete_playlist",
            "description": t!("Elimina/deja de seguir una playlist de la biblioteca del usuario (DELETE /me/library).", "Deletes/unfollows a playlist in the user's library (DELETE /me/library)."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "playlist_id": { "type": "string", "description": t!("ID o URI de la playlist", "Playlist ID or URI") }
                },
                "required": ["playlist_id"]
            }
        }),
        json!({
            "name": "add_tracks_to_playlist",
            "description": t!("Añade una o más canciones (por Spotify URI, p.ej. spotify:track:...) a una playlist.", "Adds one or more songs (by Spotify URI, e.g. spotify:track:...) to a playlist."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "playlist_id": { "type": "string" },
                    "uris": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["playlist_id", "uris"]
            }
        }),
        json!({
            "name": "remove_tracks_from_playlist",
            "description": t!("Quita una o más canciones (por Spotify URI) de una playlist.", "Removes one or more songs (by Spotify URI) from a playlist."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "playlist_id": { "type": "string" },
                    "uris": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["playlist_id", "uris"]
            }
        }),
        json!({
            "name": "reorder_playlist_tracks",
            "description": t!("Reordena pistas dentro de una playlist.", "Reorders tracks within a playlist."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "playlist_id": { "type": "string" },
                    "range_start": { "type": "integer" },
                    "insert_before": { "type": "integer" },
                    "range_length": { "type": "integer", "default": 1 }
                },
                "required": ["playlist_id", "range_start", "insert_before"]
            }
        }),
        json!({
            "name": "list_liked_tracks",
            "description": t!("Lista las canciones guardadas en 'Canciones que te gustan'.", "Lists the songs saved in 'Liked Songs'."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "description": t!("Máximo de canciones (por defecto 50, máx 500)", "Maximum number of songs (default 50, max 500)") }
                }
            }
        }),
        json!({
            "name": "list_saved_albums",
            "description": t!("Lista los álbumes guardados en la biblioteca del usuario.", "Lists the albums saved in the user's library."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "limit": { "type": "integer", "description": t!("Máximo de álbumes (por defecto 50)", "Maximum number of albums (default 50)") }
                }
            }
        }),
        json!({
            "name": "get_album_tracks",
            "description": t!("Lista las pistas de un álbum concreto por su album_id.", "Lists the tracks of an album by album_id."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "album_id": { "type": "string" }
                },
                "required": ["album_id"]
            }
        }),
        json!({
            "name": "save_to_library",
            "description": t!("Guarda canciones, álbumes o playlists en la biblioteca del usuario (URIs spotify:track:..., spotify:album:..., spotify:playlist:...).", "Saves songs, albums or playlists to the user's library (URIs spotify:track:..., spotify:album:..., spotify:playlist:...)."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "uris": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["uris"]
            }
        }),
        json!({
            "name": "remove_from_library",
            "description": t!("Quita canciones, álbumes o playlists de la biblioteca del usuario por URI.", "Removes songs, albums or playlists from the user's library by URI."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "uris": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["uris"]
            }
        }),
        json!({
            "name": "search_spotify",
            "description": t!("Busca canciones, álbumes o artistas en el catálogo de Spotify.", "Searches songs, albums or artists in the Spotify catalog."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "types": { "type": "string", "description": t!("Coma-separados: track,album,artist (por defecto track,album,artist)", "Comma-separated: track,album,artist (default track,album,artist)") },
                    "limit": { "type": "integer", "description": t!("Resultados por tipo (1-10, por defecto 10)", "Results per type (1-10, default 10)") }
                },
                "required": ["query"]
            }
        }),
        json!({
            "name": "get_currently_playing",
            "description": t!("Devuelve la canción que se está reproduciendo actualmente en Spotify.", "Returns the song currently playing on Spotify."),
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "playback_control",
            "description": t!("Controla la reproducción en el dispositivo activo de Spotify (play, pause, next, previous).", "Controls playback on the active Spotify device (play, pause, next, previous)."),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["play", "pause", "next", "previous"] },
                    "context_uri": { "type": "string", "description": t!("URI opcional de álbum/playlist para play", "Optional album/playlist URI for play") },
                    "uris": { "type": "array", "items": { "type": "string" }, "description": t!("URIs opcionales de pistas para play", "Optional track URIs for play") }
                },
                "required": ["action"]
            }
        }),
    ]
}
