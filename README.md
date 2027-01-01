# Surco

CLI, **TUI interactivo con portadas** y **servidor MCP** en Rust para gestionar tu biblioteca de Spotify (compatible con los endpoints de la Web API de Spotify 2026).

> Proyecto personal no oficial, sin relación con Spotify. La interfaz está en español.

## Requisitos

- Una cuenta de **Spotify Premium** y tu propia app en el [panel de desarrolladores](https://developer.spotify.com/dashboard). Surco no incluye ninguna clave.
- **Rust 1.89** o posterior ([rustup.rs](https://rustup.rs)).
- macOS o Linux. Las teclas multimedia del sistema solo funcionan en macOS.
- Una terminal con una fuente [Nerd Font](https://www.nerdfonts.com/) para los iconos. Con Ghostty, Kitty o iTerm2 las portadas se ven a máxima calidad.

## Instalación

```bash
git clone https://github.com/jamaeker/surco.git
cd surco
cargo install --path . --locked
```

## Configura tu Client ID de Spotify

1. Entra en el [panel de desarrolladores](https://developer.spotify.com/dashboard) y pulsa **Create app**.
2. Pon el nombre y la descripción que quieras.
3. En **Redirect URIs** añade exactamente `http://127.0.0.1:8888/callback` (con `localhost` no funciona).
4. Si te pide elegir una API, marca **Web API**. Acepta los términos y guarda.
5. Copia el **Client ID** y ejecuta:

```bash
surco setup
```

El asistente te pide el Client ID, lo guarda y abre el navegador para que autorices tu cuenta. **No necesitas el Client secret**: Surco usa OAuth con PKCE.

También puedes indicar el Client ID con la variable `SPOTIFY_CLIENT_ID` o la opción `--client-id`, que tienen prioridad sobre el guardado. Para volver a iniciar sesión, usa `surco login`.

Las apps personales de Spotify admiten hasta cinco usuarios autorizados y son para uso no comercial. Por eso cada persona debe usar la suya.

### Dónde se guardan tus datos

| | macOS | Linux |
|---|---|---|
| Client ID y sesión | `~/Library/Application Support/surco/` | `~/.config/surco/` |
| Portadas en caché | `~/Library/Caches/surco/covers/` | `~/.cache/surco/covers/` |

`config.json` y `token.json` solo los puede leer tu usuario. No compartas `token.json`: da acceso a tu cuenta. Para cerrar la sesión, bórralo y retira el acceso en [spotify.com/account/apps](https://www.spotify.com/account/apps/).

### Opcional: reproducir sin abrir Spotify

Surco controla el dispositivo de Spotify que tengas abierto. Si instalas [Spotify Soloist](https://developer.spotify.com/personal/documentation/soloist), puede reproducir por sí mismo. Genera tu propia clave en el panel de desarrolladores y ejecuta:

```bash
surco soloist setup   # te pide la clave
surco soloist pair    # empareja el dispositivo una sola vez
```

## TUI interactivo

```bash
surco
# o explícitamente:
surco tui
```

### Funciones del TUI
- **Navegación de biblioteca**: *Canciones que te gustan*, *Álbumes guardados*, *Buscar en Spotify* y todas tus *Playlists*.
- **Panel derecho en vivo**: muestra la **portada real del disco/playlist** (Kitty, Ghostty, iTerm2, Sixel o halfblocks Unicode), junto con título, autor/artista, álbum, fecha y duración según por dónde navegues.
- **Filtro en vivo (`/`)**: filtra canciones o álbumes por nombre, artista o disco.
- **Botones clicables (ratón) y atajos de teclado**:
  - `↑/↓` o `j/k`: navegar
  - `Tab` / `←` / `→`: cambiar entre Biblioteca y Contenido
  - `Enter`: abrir playlist/álbum o reproducir la canción en tu dispositivo activo
  - Pulsa `i` para abrir la discografía del artista u `o` para ver el álbum de la canción seleccionada. También puedes hacer clic en el artista o el álbum en la tabla, la ficha o el reproductor. Si hay varios artistas, elige uno con el ratón o con las flechas y `Enter`.
  - Usa `Esc` para volver un nivel y recuperar el filtro, el orden y la selección.
  - `/`: filtrar en vivo (`Esc` limpia)
  - `n`: crear nueva playlist
  - `e`: editar playlist (nombre, descripción, pública/privada)
  - `a`: añadir canción seleccionada a cualquier playlist o a *Me gusta*
  - `d` / `Delete`: borrar playlist de tu biblioteca o quitar canción/álbum (con confirmación)
  - `s`: buscar en todo Spotify
  - `Espacio`: pausar/reanudar reproducción
  - `r`: recargar · `?`: ayuda · `q`: salir

### Reproductor y acciones

- Haz clic en la barra de progreso para saltar a otra posición. El tramo reproducido cambia de verde a ámbar y luego a rojo. El tiempo a la derecha queda fuera de la zona de clic.
- En la tabla de canciones, haz clic en una cabecera para ordenar. Otro clic invierte el orden y el tercero lo restablece. También puedes pulsar la cabecera `#`. Al reproducir desde una vista ordenada, Surco envía hasta 50 pistas de Spotify a partir de la selección.
- Los textos largos se desplazan en la fila seleccionada y en el reproductor.
- Pulsa `c` para consultar la cola de Spotify. Usa las flechas o la rueda para recorrerla y `Enter` o un clic para reproducir una canción. La cola se actualiza al cambiar de pista. En ventanas grandes (145 columnas o más y altura suficiente) también aparece fija debajo de la biblioteca: la rueda la desplaza, un clic en una canción la reproduce y un clic en el título abre la vista completa.
- Pulsa `L` para ver letras sincronizadas. Guarda tus archivos LRC en UTF-8 en la carpeta `lyrics` de la configuración de Surco (en macOS, `~/Library/Application Support/surco/lyrics/`; en Linux, `~/.config/surco/lyrics/`). Usa el nombre `ID_de_Spotify.lrc` o `Artista - Título.lrc`. Si falta el archivo, el panel muestra la ruta esperada. Se admiten varias marcas de tiempo por línea y el ajuste `[offset:...]` en milisegundos.
- En ambos paneles, `r` actualiza y `Esc` cierra. Puedes seguir usando la barra de progreso, el espacio y las teclas `[` y `]`.

## Subcomandos CLI

```bash
surco playlists
surco tracks <playlist_id>
surco liked --limit 100
surco search "Daft Punk"
surco create-playlist "Focus" --description "Para programar"
surco add <playlist_id> spotify:track:...
surco remove <playlist_id> spotify:track:...
surco delete-playlist <playlist_id>
```

## Servidor MCP (`surco mcp`)

El mismo binario expone un servidor MCP por `stdio` con 17 herramientas (`list_playlists`, `get_playlist_tracks`, `create_playlist`, `update_playlist`, `delete_playlist`, `add_tracks_to_playlist`, `remove_tracks_from_playlist`, `reorder_playlist_tracks`, `list_liked_tracks`, `list_saved_albums`, `get_album_tracks`, `save_to_library`, `remove_from_library`, `search_spotify`, `get_currently_playing`, `playback_control`, `get_me`).

Configúralo una vez con `surco setup` y añádelo a tu cliente MCP:

```json
{
  "mcpServers": {
    "surco": { "command": "surco", "args": ["mcp"] }
  }
}
```

Si el cliente no encuentra el comando, usa la ruta completa (`~/.cargo/bin/surco` con tu carpeta de usuario).

## Desarrollo

```bash
cargo test --locked
cargo run
```

Al informar de un error, no incluyas `token.json` ni tu Client ID.

## Licencia

[MIT](LICENSE)
